#[path = "json_history.rs"]
mod history;
use crate::json::{self, Diagnostic, Location, Operation, Tree};
use crate::ui::{self, Kind, Ui};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Controls::{
    CCM_SETUNICODEFORMAT, EM_GETSEL, EM_LINEINDEX, EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL,
    HTREEITEM, ICC_TREEVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, NMHDR,
    NMTREEVIEWW, SetWindowTheme, TVE_EXPAND, TVGN_CARET, TVGN_CHILD, TVGN_PARENT, TVGN_PREVIOUS,
    TVI_FIRST, TVI_LAST, TVI_ROOT, TVIF_CHILDREN, TVIF_PARAM, TVIF_TEXT, TVINSERTSTRUCTW,
    TVINSERTSTRUCTW_0, TVITEMW, TVM_DELETEITEM, TVM_EXPAND, TVM_GETNEXTITEM, TVM_INSERTITEMW,
    TVM_SELECTITEM, TVM_SETEXTENDEDSTYLE, TVM_SETITEMHEIGHT, TVN_ITEMEXPANDINGW,
    TVS_EX_DOUBLEBUFFER, TVS_HASBUTTONS, TVS_HASLINES, TVS_LINESATROOT, TVS_SHOWSELALWAYS,
    WC_TREEVIEWW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CB_SETCURSEL, CBN_SELCHANGE, CreateWindowExW, EN_CHANGE, KillTimer, PostMessageW,
    SendMessageW, SetTimer, WM_APP, WM_GETFONT, WM_SETFONT, WM_TIMER, WS_CHILD, WS_TABSTOP,
};

const FORMAT: u16 = 100;
const COMPACT: u16 = 101;
const ESCAPE: u16 = 102;
const UNESCAPE: u16 = 103;
const PASTE: u16 = 104;
const CLEAR: u16 = 105;
const TOGGLE_TREE: u16 = 106;
const COPY: u16 = 107;
const INPUT: u16 = 108;
const TREE: u16 = 109;
const HISTORY: u16 = 110;
const AUTO_TIMER: usize = 1;
const JOB_DONE: u32 = WM_APP + 30;
const MORE_CHILDREN: u32 = WM_APP + 31;
const CHILD_BATCH: usize = 256;
const ACTION_HEIGHT: i32 = 34;
const ACTION_GAP: i32 = 8;

#[derive(Clone, Copy)]
enum Job {
    Text(Operation),
    Auto {
        tree: bool,
        selection: [u32; 2],
        rich: bool,
        previous: Option<u64>,
    },
    Restore,
    Tree {
        from_result: bool,
    },
}

enum ResultData {
    Text(String),
    Tree(Tree),
}

impl ResultData {
    fn text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::Tree(tree) => tree.source(),
        }
    }
}

enum Source {
    Editor(String),
    History(history::Entry),
}

struct Completed {
    data: ResultData,
    restored: Option<String>,
    history: Option<std::io::Result<Vec<history::Entry>>>,
    edit: Option<EditorChange>,
}

struct EditorChange {
    original_hash: u64,
    mapped: [u32; 2],
}

// Match JSON characters across indentation changes. Native RichEdit offsets count
// a paragraph break as one UTF-16 unit, while EDIT counts CRLF as two.
fn content_offsets(text: &str, rich: bool) -> impl Iterator<Item = (u32, bool)> + '_ {
    let mut quoted = false;
    let mut escaped = false;
    let mut prev_cr = false;
    let mut offset = 0u32;
    text.chars().filter_map(move |ch| {
        let crlf_tail = ch == '\n' && prev_cr;
        prev_cr = ch == '\r';
        if crlf_tail {
            return None;
        }
        let real = quoted || !(ch.is_ascii_whitespace() || (offset == 0 && ch == '\u{feff}'));
        if ch == '"' && !escaped {
            quoted = !quoted;
        }
        escaped = quoted && ch == '\\' && !escaped;
        offset += if !rich && matches!(ch, '\r' | '\n') {
            2
        } else {
            ch.len_utf16() as u32
        };
        Some((offset, real))
    })
}

fn mapped_selection(input: &str, pretty: &str, selection: [u32; 2], rich: bool) -> [u32; 2] {
    let mut original = content_offsets(input, rich).peekable();
    let mut formatted = content_offsets(pretty, rich).filter(|&(_, real)| real);
    let mut position = 0;
    selection.map(|end| {
        while let Some((_, real)) = original.next_if(|&(offset, _)| offset <= end) {
            if real && let Some((offset, _)) = formatted.next() {
                position = offset;
            }
        }
        position
    })
}

fn editor_change(
    input: &str,
    pretty: &str,
    selection: [u32; 2],
    rich: bool,
    previous: Option<u64>,
) -> Option<EditorChange> {
    // Line endings are the only difference for an already-indented native buffer.
    let mut native = input.bytes().peekable();
    let normalized = std::iter::from_fn(|| {
        let byte = native.next()?;
        if byte == b'\r' {
            native.next_if_eq(&b'\n');
            Some(b'\n')
        } else {
            Some(byte)
        }
    });
    if normalized.eq(pretty.bytes())
        || pretty.len() > ui::EDIT_LIMIT / 2
            && pretty.encode_utf16().count() + pretty.bytes().filter(|&b| b == b'\n').count()
                > ui::EDIT_LIMIT
    {
        return None;
    }
    let mut hasher = DefaultHasher::new();
    input.hash(&mut hasher);
    let original_hash = hasher.finish();
    // Ctrl+Z can restore the user's original text as one undo step.
    if previous == Some(original_hash) {
        return None;
    }
    Some(EditorChange {
        original_hash,
        mapped: mapped_selection(input, pretty, selection, rich),
    })
}

fn selection(input: HWND) -> [u32; 2] {
    let mut start = 0u32;
    let mut end = 0u32;
    unsafe {
        SendMessageW(
            input,
            EM_GETSEL,
            (&raw mut start) as usize,
            (&raw mut end) as isize,
        );
    }
    [start, end]
}

// Parsing and disk I/O share the one in-flight worker. A burst of edits queues
// only the most recent revision, without starting more threads.
fn process(job: Job, source: Source) -> Result<Completed, Diagnostic> {
    let input = match source {
        Source::Editor(text) => text,
        Source::History(entry) => entry
            .load()
            .map_err(|_| Diagnostic::plain("无法读取这条历史记录。"))?,
    };
    let archive = |text: &str| {
        Some(
            history::directory()
                .ok_or_else(|| std::io::Error::other("本地数据目录不可用"))
                .and_then(|dir| history::remember(&dir, text)),
        )
    };
    let mut records = None;
    let mut restored = None;
    let mut edit = None;
    let data = match job {
        Job::Text(op) => {
            let text = json::transform(&input, op)?;
            if matches!(op, Operation::Format | Operation::Compact) {
                records = archive(&input);
            }
            ResultData::Text(text)
        }
        Job::Restore => {
            let text = json::transform(&input, Operation::Format)?;
            restored = Some(input);
            ResultData::Text(text)
        }
        Job::Auto {
            tree,
            selection,
            rich,
            previous,
        } => {
            let formatted = json::transform(&input, Operation::Format)?;
            edit = editor_change(&input, &formatted, selection, rich, previous);
            records = archive(&input);
            if tree {
                ResultData::Tree(Tree::parse(formatted)?)
            } else {
                ResultData::Text(formatted)
            }
        }
        Job::Tree { from_result } => {
            let tree = Tree::parse(input)?;
            if !from_result {
                records = archive(tree.source());
            }
            ResultData::Tree(tree)
        }
    };
    Ok(Completed {
        data,
        restored,
        history: records,
        edit,
    })
}

struct PendingJob {
    revision: u64,
    job: Job,
    result: Receiver<Result<Completed, Diagnostic>>,
}

pub struct JsonPage {
    ui: Ui,
    title: HWND,
    operations: [HWND; 4],
    history: HWND,
    entries: Vec<history::Entry>,
    error_location: Option<Location>,
    auto_due: bool,
    previous_auto_input: Option<u64>,
    input_label: HWND,
    paste: HWND,
    clear: HWND,
    input: HWND,
    result_label: HWND,
    toggle_tree: HWND,
    copy: HWND,
    text: HWND,
    tree: HWND,
    input_revision: u64,
    result_revision: u64,
    result: Option<ResultData>,
    tree_visible: bool,
    text_loaded: bool,
    pending: Option<PendingJob>,
    more: Option<(HTREEITEM, usize)>,
}

impl JsonPage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let title = ui.make(Kind::Title, "JSON 格式美化", 0);
        let operations = [
            ui.make(Kind::Primary, "格式化", FORMAT),
            ui.make(Kind::Button, "压缩", COMPACT),
            ui.make(Kind::Button, "转义", ESCAPE),
            ui.make(Kind::Button, "取消转义", UNESCAPE),
        ];
        let history = ui.make(Kind::Combo, "", HISTORY);
        let input_label = ui.make(Kind::Section, "输入文本", 0);
        let paste = ui.make(Kind::Button, "粘贴", PASTE);
        let clear = ui.make(Kind::Button, "清空", CLEAR);
        let input = ui.make(Kind::Editor, "", INPUT);
        let result_label = ui.make(Kind::Section, "处理结果", 0);
        let toggle_tree = ui.make(Kind::Button, "树视图", TOGGLE_TREE);
        let copy = ui.make(Kind::Button, "复制", COPY);
        let text = ui.make(Kind::Output, "", 0);
        let tree = create_tree(&ui, result_label);
        let mut page = Self {
            ui,
            title,
            operations,
            history,
            entries: Vec::new(),
            error_location: None,
            auto_due: false,
            previous_auto_input: None,
            input_label,
            paste,
            clear,
            input,
            result_label,
            toggle_tree,
            copy,
            text,
            tree,
            input_revision: 0,
            result_revision: 0,
            result: None,
            tree_visible: false,
            text_loaded: true,
            pending: None,
            more: None,
        };
        let entries = history::directory()
            .and_then(|p| history::list(&p).ok())
            .unwrap_or_default();
        page.set_entries(entries);
        page.update_buttons();
        page
    }

    pub fn layout(&self, width: i32, height: i32) {
        let inset = 28;
        let pane_gap = 20;
        let content_width = (width - 2 * inset).max(0);
        let ui = &self.ui;
        ui.place(self.title, inset, 24, (content_width - 160).max(0), 38);
        ui.place(self.history, width - inset - 150, 26, 150, 340);
        let mut button_x = inset;
        for (button, button_width) in self.operations.into_iter().zip([92, 72, 72, 100]) {
            ui.place(button, button_x, 70, button_width, ACTION_HEIGHT);
            button_x += button_width + ACTION_GAP;
        }

        let pane_top = 122;
        let pane_bottom = (height - 18).max(pane_top);
        let editor_offset = ACTION_HEIGHT + 8;
        let side_by_side = content_width >= 520;
        let input_width = if side_by_side {
            (content_width - pane_gap) / 2
        } else {
            content_width
        };
        let input_bottom = if side_by_side {
            pane_bottom
        } else {
            pane_top + (pane_bottom - pane_top - pane_gap).max(0) / 2
        };
        let (result_x, result_top, result_width) = if side_by_side {
            (
                inset + input_width + pane_gap,
                pane_top,
                content_width - input_width - pane_gap,
            )
        } else {
            (inset, input_bottom + pane_gap, content_width)
        };

        ui.place(self.input_label, inset, pane_top + 6, 88, 24);
        self.place_pane_actions(
            inset + input_width,
            pane_top,
            [(self.paste, 66), (self.clear, 66)],
        );
        ui.place(
            self.input,
            inset,
            pane_top + editor_offset,
            input_width,
            input_bottom - pane_top - editor_offset,
        );
        ui.place(self.result_label, result_x, result_top + 6, 80, 24);
        self.place_pane_actions(
            result_x + result_width,
            result_top,
            [(self.toggle_tree, 88), (self.copy, 66)],
        );
        for editor in [self.text, self.tree] {
            ui.place(
                editor,
                result_x,
                result_top + editor_offset,
                result_width,
                pane_bottom - result_top - editor_offset,
            );
        }
        unsafe {
            SendMessageW(self.tree, TVM_SETITEMHEIGHT, ui.scale(25) as WPARAM, 0);
        }
    }

    fn place_pane_actions(&self, right: i32, y: i32, actions: [(HWND, i32); 2]) {
        let mut x = right;
        for (button, width) in actions.into_iter().rev() {
            x -= width;
            self.ui.place(button, x, y, width, ACTION_HEIGHT);
            x -= ACTION_GAP;
        }
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        if id == INPUT && notification == EN_CHANGE as u16 {
            self.input_changed();
            return;
        }
        if id == HISTORY && notification == CBN_SELCHANGE as u16 {
            let selection = ui::combo_selection(self.history);
            unsafe { SendMessageW(self.history, CB_SETCURSEL, 0, 0) };
            if self.pending.is_none()
                && selection > 0
                && let Some(entry) = self.entries.get(selection - 1)
            {
                self.start_job(Job::Restore, Source::History(entry.clone()));
            }
            return;
        }
        if notification != BN_CLICKED as u16 || self.pending.is_some() {
            return;
        }
        let operation = match id {
            FORMAT => Operation::Format,
            COMPACT => Operation::Compact,
            ESCAPE => Operation::Escape,
            UNESCAPE => Operation::Unescape,
            PASTE => return self.paste_input(),
            CLEAR => return self.clear(),
            TOGGLE_TREE if self.error_location.is_some() => return self.locate_error(),
            TOGGLE_TREE => return self.toggle_view(),
            COPY => return self.copy_result(),
            _ => return,
        };
        let input = ui::get_text(self.input);
        if input.is_empty() && !matches!(operation, Operation::Escape) {
            self.ui.status_error("请输入要处理的文本。");
            unsafe { SetFocus(self.input) };
            return;
        }
        self.start_job(Job::Text(operation), Source::Editor(input));
    }

    pub fn notify(&mut self, lparam: LPARAM) -> LRESULT {
        if lparam == 0 {
            return 0;
        }
        let header = unsafe { &*(lparam as *const NMHDR) };
        if header.hwndFrom != self.tree || header.code != TVN_ITEMEXPANDINGW {
            return 0;
        }
        let expansion = unsafe { *(lparam as *const NMTREEVIEWW) };
        if expansion.action != TVE_EXPAND {
            return 0;
        }
        let item = expansion.itemNew.hItem;
        let index = expansion.itemNew.lParam;
        if index < 0 {
            // Replace the placeholder only after the native control returns from its expansion.
            self.more = Some((item, (-index - 1) as usize));
            if unsafe { PostMessageW(self.ui.hwnd(), MORE_CHILDREN, 0, 0) } == 0 {
                self.more = None;
                self.ui.status_error("暂时无法加载后续条目，请再试一次。");
            }
            return 1;
        }
        if index > 0 && self.related_item(TVGN_CHILD, item) == 0 {
            self.load_children(item, (index - 1) as usize);
        }
        0
    }

    pub fn message(&mut self, msg: u32, wparam: WPARAM, _lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_TIMER if wparam == AUTO_TIMER => {
                self.stop_timer();
                self.auto_due = true;
                self.run_auto();
            }
            JOB_DONE => self.finish_job(),
            MORE_CHILDREN => self.load_more(),
            _ => return None,
        }
        Some(0)
    }

    fn set_entries(&mut self, mut entries: Vec<history::Entry>) {
        entries.truncate(history::LIMIT);
        let heading = format!("最近记录 · {}", entries.len());
        let mut labels: Vec<&str> = vec![&heading];
        labels.extend(entries.iter().map(|e| e.label.as_str()));
        ui::combo_items(self.history, &labels, 0);
        self.entries = entries;
    }

    fn input_changed(&mut self) {
        self.input_revision = self.input_revision.wrapping_add(1);
        if self.error_location.take().is_some() {
            ui::set_text(self.toggle_tree, "树视图");
        }
        self.auto_due = false;
        self.update_buttons();
        unsafe { SetTimer(self.ui.hwnd(), AUTO_TIMER, 400, None) };
    }

    fn stop_timer(&self) {
        unsafe { KillTimer(self.ui.hwnd(), AUTO_TIMER) };
    }

    fn run_auto(&mut self) {
        if !self.auto_due || self.pending.is_some() {
            return;
        }
        self.auto_due = false;
        let input = ui::get_text(self.input);
        if input.trim().is_empty() {
            self.reset_output();
            self.ui.status("等待输入 JSON。");
            return;
        }
        if crate::composing_text(self.input) {
            unsafe { SetTimer(self.ui.hwnd(), AUTO_TIMER, 400, None) };
            return;
        }
        let job = Job::Auto {
            tree: self.tree_visible,
            selection: selection(self.input),
            rich: ui::uses_rich_edit(),
            previous: self.previous_auto_input.take(),
        };
        self.start_job(job, Source::Editor(input));
    }

    fn locate_error(&self) {
        unsafe {
            SetFocus(self.input);
        }
        self.select_error();
    }

    fn select_error(&self) {
        let Some(pos) = self.error_location else {
            return;
        };
        unsafe {
            let line = SendMessageW(self.input, EM_LINEINDEX, pos.line - 1, 0);
            if line < 0 {
                return;
            }
            let start = line as usize + pos.utf16_column;
            SendMessageW(
                self.input,
                EM_SETSEL,
                start,
                (start + pos.utf16_length) as LPARAM,
            );
            SendMessageW(self.input, EM_SCROLLCARET, 0, 0);
        }
    }

    fn paste_input(&mut self) {
        let Some(text) = ui::paste_text(self.ui.hwnd()) else {
            self.ui.status_error("剪贴板中没有可粘贴的文本。");
            return;
        };
        if text.len() > ui::EDIT_LIMIT && text.encode_utf16().count() > ui::EDIT_LIMIT {
            self.ui.status_error("剪贴板文本超过输入框容量。");
            return;
        }
        ui::set_code_text(self.input, &text);
        self.input_changed();
        unsafe { SetFocus(self.input) };
        self.ui.status("已粘贴到输入框。");
    }

    fn clear(&mut self) {
        self.previous_auto_input = None;
        self.input_revision = self.input_revision.wrapping_add(1);
        self.stop_timer();
        self.auto_due = false;
        ui::set_text(self.input, "");
        self.reset_output();
        unsafe { SetFocus(self.input) };
        self.ui.status("已清空输入和结果。");
    }

    fn reset_output(&mut self) {
        self.error_location = None;
        self.result = None;
        self.text_loaded = true;
        ui::set_text(self.text, "");
        self.clear_tree();
        self.show_tree(false);
        self.update_buttons();
    }

    fn copy_result(&self) {
        let Some(result) = &self.result else { return };
        let result = result.text();
        if result.contains('\0') {
            self.ui
                .status_error("结果含空字符，无法通过 Windows 文本剪贴板完整复制。");
        } else if ui::copy_text(self.ui.hwnd(), result) {
            self.ui.status("已复制结果。");
        } else {
            self.ui.status_error("无法访问剪贴板，请再试一次。");
        }
    }

    fn toggle_view(&mut self) {
        if self.tree_visible {
            self.load_text();
            self.show_tree(false);
            self.ui.status("已切换到文本视图。");
            return;
        }
        if self.tree.is_null() {
            self.ui.status_error("无法创建 Windows 树视图。");
            return;
        }
        let current_result = self
            .result
            .as_ref()
            .filter(|_| self.result_revision == self.input_revision);
        let (input, from_result) = match current_result {
            Some(ResultData::Tree(tree)) => {
                let count = tree.node_count();
                self.show_tree(true);
                self.tree_status(count);
                return;
            }
            Some(ResultData::Text(text)) => (text.clone(), true),
            None => (ui::get_text(self.input), false),
        };
        if input.is_empty() {
            self.ui.status_error("请输入要查看的 JSON。");
            unsafe { SetFocus(self.input) };
            return;
        }
        self.start_job(Job::Tree { from_result }, Source::Editor(input));
    }

    fn start_job(&mut self, job: Job, source: Source) {
        self.stop_timer();
        self.auto_due = false;
        let (send, result) = mpsc::channel();
        let parent = self.ui.hwnd() as usize;
        let worker = thread::Builder::new().spawn(move || {
            let output = process(job, source);
            if send.send(output).is_ok() {
                unsafe { PostMessageW(parent as HWND, JOB_DONE, 0, 0) };
            }
        });
        if worker.is_err() {
            self.ui.status_error("无法启动处理任务，请再试一次。");
            return;
        }
        self.pending = Some(PendingJob {
            revision: self.input_revision,
            job,
            result,
        });
        self.update_buttons();
        self.ui.status(match job {
            Job::Restore => "正在恢复历史记录…",
            Job::Text(_) | Job::Auto { .. } => "正在处理文本…",
            Job::Tree { .. } => "正在解析 JSON…",
        });
    }

    fn finish_job(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let result = pending.result.try_recv();
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            self.pending = Some(pending);
            return;
        }
        self.update_buttons();
        let stale = pending.revision != self.input_revision;
        let mut history_failed = false;
        let completed = match result {
            Ok(Ok(mut output)) => {
                match output.history.take() {
                    Some(Ok(entries)) => self.set_entries(entries),
                    Some(Err(_)) => history_failed = true,
                    None => {}
                }
                output
            }
            _ if stale => return self.run_auto(),
            Ok(Err(error)) => {
                if !matches!(pending.job, Job::Tree { from_result: true } | Job::Restore) {
                    self.reset_output();
                    self.error_location = error.location;
                    if self.error_location.is_some() {
                        ui::set_text(self.toggle_tree, "定位错误");
                        if !crate::composing_text(self.input) {
                            self.select_error();
                        }
                    }
                    ui::set_code_text(
                        self.text,
                        &format!("{}\n\n{}", error.message, error.excerpt),
                    );
                }
                return self.ui.status_error(&error.message);
            }
            Err(_) => return self.ui.status_error("处理任务意外结束，请再试一次。"),
        };
        if stale {
            return self.run_auto();
        }
        if let Some(edit) = completed.edit
            && let Job::Auto {
                selection: before, ..
            } = pending.job
            && selection(self.input) == before
            && !crate::composing_text(self.input)
        {
            let wide = ui::windows_lines(completed.data.text());
            unsafe {
                SendMessageW(self.input, EM_SETSEL, 0, -1);
                SendMessageW(self.input, EM_REPLACESEL, 1, wide.as_ptr() as LPARAM);
                SendMessageW(
                    self.input,
                    EM_SETSEL,
                    edit.mapped[0] as WPARAM,
                    edit.mapped[1] as LPARAM,
                );
                SendMessageW(self.input, EM_SCROLLCARET, 0, 0);
            }
            self.previous_auto_input = Some(edit.original_hash);
        }
        if let Some(original) = completed.restored {
            self.input_revision = self.input_revision.wrapping_add(1);
            ui::set_code_text(self.input, &original);
        }
        self.error_location = None;
        self.clear_tree();
        self.result_revision = self.input_revision;
        self.result = Some(completed.data);
        match pending.job {
            Job::Auto { tree: false, .. } => {
                self.text_loaded = false;
                self.load_text();
                self.show_tree(false);
                self.ui.status("已自动美化 JSON。");
            }
            Job::Text(operation) => {
                self.text_loaded = false;
                self.load_text();
                self.show_tree(false);
                match operation {
                    Operation::Format => self.ui.status("已格式化 JSON。"),
                    Operation::Compact => self.ui.status("已压缩 JSON。"),
                    Operation::Escape => self.ui.status("已转义为 JSON 字符串。"),
                    Operation::Unescape => self.ui.status("已取消转义。"),
                }
            }
            Job::Restore => {
                self.text_loaded = false;
                self.load_text();
                self.show_tree(false);
                self.ui.status("已恢复历史记录。");
            }
            Job::Tree { .. } | Job::Auto { tree: true, .. } => {
                if !matches!(pending.job, Job::Tree { from_result: true }) {
                    // Tree owns source text. Display it only when the user returns to text view.
                    self.text_loaded = false;
                    ui::set_text(self.text, "");
                }
                self.render_tree();
            }
        }
        self.update_buttons();
        if history_failed {
            self.ui.status_error("处理成功，无法保存本地历史记录。");
        }
    }

    fn load_text(&mut self) {
        if self.text_loaded {
            return;
        }
        if let Some(result) = &self.result {
            let text = result.text();
            if text.contains('\0') {
                ui::set_code_text(self.text, &text.replace('\0', "␀"));
            } else {
                ui::set_code_text(self.text, text);
            }
        }
        self.text_loaded = true;
    }

    fn show_tree(&mut self, visible: bool) {
        self.tree_visible = visible;
        ui::show(self.text, !visible);
        ui::show(self.tree, visible);
        ui::set_text(
            self.toggle_tree,
            if visible { "文本视图" } else { "树视图" },
        );
    }

    fn clear_tree(&mut self) {
        self.more = None;
        unsafe { SendMessageW(self.tree, TVM_DELETEITEM, 0, TVI_ROOT) };
    }

    fn update_buttons(&self) {
        let ready = self.pending.is_none();
        for button in self.operations.into_iter().chain([
            self.paste,
            self.clear,
            self.toggle_tree,
            self.history,
        ]) {
            unsafe { EnableWindow(button, ready.into()) };
        }
        unsafe {
            EnableWindow(
                self.copy,
                (ready && self.result_revision == self.input_revision && self.result.is_some())
                    .into(),
            )
        };
    }

    fn render_tree(&mut self) {
        let Some(ResultData::Tree(tree)) = &self.result else {
            return;
        };
        let index = tree.root();
        let root = self.insert_node(tree, index, TVI_ROOT, TVI_LAST);
        if root == 0 {
            self.load_text();
            self.show_tree(false);
            self.ui.status_error("无法显示树视图。");
            return;
        }
        self.load_children(root, index);
        unsafe {
            SendMessageW(self.tree, TVM_EXPAND, TVE_EXPAND as WPARAM, root);
            SendMessageW(self.tree, TVM_SELECTITEM, TVGN_CARET as WPARAM, root);
        }
        let count = tree.node_count();
        self.show_tree(true);
        self.tree_status(count);
    }

    fn tree_status(&self, count: usize) {
        self.ui.status(&format!("树视图 · {count} 个节点"));
    }

    fn load_children(&self, parent: HTREEITEM, index: usize) {
        let Some(ResultData::Tree(tree)) = &self.result else {
            return;
        };
        if let Some(child) = tree.first_child(index) {
            self.insert_batch(tree, child, parent, TVI_LAST);
        }
    }

    fn load_more(&mut self) {
        let Some((placeholder, index)) = self.more.take() else {
            return;
        };
        let Some(ResultData::Tree(tree)) = &self.result else {
            return;
        };
        let parent = self.related_item(TVGN_PARENT, placeholder);
        if parent == 0 {
            return;
        }
        let previous = self.related_item(TVGN_PREVIOUS, placeholder);
        let after = if previous == 0 { TVI_FIRST } else { previous };
        let first = self.insert_batch(tree, index, parent, after);
        if first != 0 {
            unsafe {
                if self.related_item(TVGN_CARET, 0) == placeholder {
                    SendMessageW(self.tree, TVM_SELECTITEM, TVGN_CARET as WPARAM, first);
                }
                SendMessageW(self.tree, TVM_DELETEITEM, 0, placeholder);
            }
        }
    }

    fn insert_batch(
        &self,
        tree: &Tree,
        start: usize,
        parent: HTREEITEM,
        mut after: HTREEITEM,
    ) -> HTREEITEM {
        let mut first = 0;
        let mut next = Some(start);
        for _ in 0..CHILD_BATCH {
            let Some(index) = next else { break };
            let item = self.insert_node(tree, index, parent, after);
            if item == 0 {
                break;
            }
            if first == 0 {
                first = item;
            }
            after = item;
            next = tree.next_sibling(index);
        }
        if let Some(index) = next {
            self.insert_item(
                parent,
                after,
                "加载更多条目…",
                -((index + 1) as LPARAM),
                true,
            );
        }
        first
    }

    fn insert_node(
        &self,
        tree: &Tree,
        index: usize,
        parent: HTREEITEM,
        after: HTREEITEM,
    ) -> HTREEITEM {
        self.insert_item(
            parent,
            after,
            &tree.label(index),
            (index + 1) as LPARAM,
            tree.first_child(index).is_some(),
        )
    }

    fn insert_item(
        &self,
        parent: HTREEITEM,
        after: HTREEITEM,
        label: &str,
        index: LPARAM,
        children: bool,
    ) -> HTREEITEM {
        let mut label = ui::wide(label);
        let item = TVINSERTSTRUCTW {
            hParent: parent,
            hInsertAfter: after,
            Anonymous: TVINSERTSTRUCTW_0 {
                item: TVITEMW {
                    mask: TVIF_CHILDREN | TVIF_PARAM | TVIF_TEXT,
                    pszText: label.as_mut_ptr(),
                    cChildren: i32::from(children),
                    lParam: index,
                    ..Default::default()
                },
            },
        };
        unsafe { SendMessageW(self.tree, TVM_INSERTITEMW, 0, &item as *const _ as LPARAM) }
    }

    fn related_item(&self, relation: u32, item: HTREEITEM) -> HTREEITEM {
        unsafe { SendMessageW(self.tree, TVM_GETNEXTITEM, relation as WPARAM, item) }
    }
}

fn create_tree(ui: &Ui, font_source: HWND) -> HWND {
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_TREEVIEW_CLASSES,
        });
        let tree = CreateWindowExW(
            0,
            WC_TREEVIEWW,
            null(),
            WS_CHILD
                | WS_TABSTOP
                | TVS_HASBUTTONS
                | TVS_HASLINES
                | TVS_LINESATROOT
                | TVS_SHOWSELALWAYS,
            0,
            0,
            0,
            0,
            ui.hwnd(),
            TREE as usize as _,
            null_mut(),
            null(),
        );
        if tree.is_null() {
            return tree;
        }
        SendMessageW(tree, CCM_SETUNICODEFORMAT, 1, 0);
        SetWindowTheme(tree, ui::wide("Explorer").as_ptr(), null());
        let font = SendMessageW(font_source, WM_GETFONT, 0, 0);
        SendMessageW(tree, WM_SETFONT, font as WPARAM, 0);
        SendMessageW(
            tree,
            TVM_SETEXTENDEDSTYLE,
            TVS_EX_DOUBLEBUFFER as WPARAM,
            TVS_EX_DOUBLEBUFFER as LPARAM,
        );
        ui::style_tree(tree);
        tree
    }
}

#[cfg(test)]
mod editing_tests {
    use super::*;

    #[test]
    fn preserves_selection_inside_quoted_whitespace_and_utf16() {
        let raw = r#"{"a":"😀 b"}"#;
        let pretty = "{\n  \"a\": \"😀 b\"\n}";
        assert_eq!(mapped_selection(raw, pretty, [8, 9], true), [12, 13]);
        assert_eq!(mapped_selection(raw, pretty, [8, 9], false), [13, 14]);
        for newline in ["\n", "\r", "\r\n"] {
            assert!(
                editor_change(&pretty.replace('\n', newline), pretty, [0, 0], true, None).is_none()
            );
        }
        let edit = editor_change(raw, pretty, [0, 0], true, None).unwrap();
        assert!(editor_change(raw, pretty, [0, 0], true, Some(edit.original_hash)).is_none());
    }
}
