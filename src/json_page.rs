#[path = "json_history.rs"]
mod history;
use crate::json::{self, Diagnostic, Location, Operation, Tree};
use crate::json_search::{self, Action, SearchBar, selection};
use crate::json_tree::{MORE_CHILDREN, TreeView};
use crate::ui::{self, Kind, Ui};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Controls::{EM_LINEINDEX, EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CB_SETCURSEL, CBN_SELCHANGE, EN_CHANGE, KillTimer, PostMessageW, SendMessageW,
    SetTimer, WM_APP, WM_TIMER,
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
const HISTORY: u16 = 110;
const TEXT_VIEW: u16 = 117;
const AUTO_TIMER: usize = 1;
const JOB_DONE: u32 = WM_APP + 30;
const ACTION_HEIGHT: i32 = 28;
const ACTION_GAP: i32 = 6;
const GUTTER_WIDTH: i32 = ui::LINE_GUTTER_WIDTH;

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchScope {
    Input,
    Result,
}

pub struct JsonPage {
    ui: Ui,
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
    input_lines: HWND,
    result_label: HWND,
    toggle_tree: HWND,
    text_view: HWND,
    copy: HWND,
    text: HWND,
    result_lines: HWND,
    tree: TreeView,
    search: SearchBar,
    search_scope: SearchScope,
    input_revision: u64,
    result_revision: u64,
    result: Option<ResultData>,
    tree_visible: bool,
    text_loaded: bool,
    pending: Option<PendingJob>,
}

impl JsonPage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let operations = [
            ui.make(Kind::Primary, "格式化", FORMAT),
            ui.make(Kind::Button, "压缩", COMPACT),
            ui.make(Kind::Button, "转义", ESCAPE),
            ui.make(Kind::Button, "取消转义", UNESCAPE),
        ];
        let history = ui.make(Kind::Combo, "", HISTORY);
        let input_label = ui.make(Kind::Section, "输入", 0);
        let paste = ui.make(Kind::Button, "粘贴", PASTE);
        let clear = ui.make(Kind::Button, "清空", CLEAR);
        let input = ui.make_searchable_editor(Kind::Editor, INPUT);
        let input_lines = ui.make_line_numbers(input);
        let result_label = ui.make(Kind::Section, "结果", 0);
        let toggle_tree = ui.make(Kind::Button, "树视图", TOGGLE_TREE);
        let text_view = ui.make(Kind::Button, "文本", TEXT_VIEW);
        let copy = ui.make(Kind::Button, "复制", COPY);
        let text = ui.make_searchable_editor(Kind::Output, 0);
        let result_lines = ui.make_line_numbers(text);
        let tree = TreeView::new(ui, text);
        let search = SearchBar::new(ui, Some(["输入", "结果"]));
        let mut page = Self {
            ui,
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
            input_lines,
            result_label,
            toggle_tree,
            text_view,
            copy,
            text,
            result_lines,
            tree,
            search,
            search_scope: SearchScope::Input,
            input_revision: 0,
            result_revision: 0,
            result: None,
            tree_visible: false,
            text_loaded: true,
            pending: None,
        };
        let entries = history::directory()
            .and_then(|p| history::list(&p).ok())
            .unwrap_or_default();
        page.set_entries(entries);
        page.show_tree(false);
        page.update_buttons();
        page
    }

    pub fn layout(&self, width: i32, height: i32) {
        let inset = ui::WORKSPACE_INSET;
        let pane_gap = 10;
        let content_width = (width - 2 * inset).max(0);
        let ui = &self.ui;
        ui.place(self.history, width - inset - 126, ui::TOOLBAR_TOP, 126, 340);
        let mut button_x = ui::TOOLBAR_START;
        for (button, button_width) in self.operations.into_iter().zip([62, 46, 46, 74]) {
            ui.place(
                button,
                button_x,
                ui::TOOLBAR_TOP,
                button_width,
                ACTION_HEIGHT,
            );
            button_x += button_width + ACTION_GAP;
        }
        ui.place(
            self.search.button,
            button_x,
            ui::TOOLBAR_TOP,
            50,
            ACTION_HEIGHT,
        );

        let mut pane_top = 45;
        if self.search.open {
            self.search.layout(*ui, inset, width - inset, pane_top);
            pane_top += json_search::HEIGHT + json_search::GAP;
        }
        let pane_bottom = (height - 9).max(pane_top);
        let editor_offset = ACTION_HEIGHT + 4;
        let side_by_side = content_width >= 650;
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

        ui.place(self.input_label, inset, pane_top + 4, 50, 21);
        self.place_pane_actions(
            inset + input_width,
            pane_top,
            [(self.paste, 54), (self.clear, 54)],
        );
        ui.place(
            self.input_lines,
            inset,
            pane_top + editor_offset,
            GUTTER_WIDTH,
            input_bottom - pane_top - editor_offset,
        );
        ui.place(
            self.input,
            inset + GUTTER_WIDTH,
            pane_top + editor_offset,
            input_width - GUTTER_WIDTH,
            input_bottom - pane_top - editor_offset,
        );
        ui.place(self.result_label, result_x, result_top + 4, 50, 21);
        self.place_pane_actions(
            result_x + result_width,
            result_top,
            [
                (self.text_view, 45),
                (self.toggle_tree, 70),
                (self.copy, 54),
            ],
        );
        let result_editor_top = result_top + editor_offset;
        let result_height = pane_bottom - result_editor_top;
        ui.place(
            self.result_lines,
            result_x,
            result_editor_top,
            GUTTER_WIDTH,
            result_height,
        );
        ui.place(
            self.text,
            result_x + GUTTER_WIDTH,
            result_editor_top,
            result_width - GUTTER_WIDTH,
            result_height,
        );
        self.tree
            .layout(result_x, result_editor_top, result_width, result_height);
    }

    fn place_pane_actions<const N: usize>(&self, right: i32, y: i32, actions: [(HWND, i32); N]) {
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
        if let Some(action) = SearchBar::command(id, notification) {
            self.search_action(action, unsafe { GetFocus() });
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
            TOGGLE_TREE if !self.tree_visible => return self.toggle_view(),
            TEXT_VIEW if self.tree_visible => {
                self.load_text();
                self.show_tree(false);
                self.ui.status("文本视图");
                return;
            }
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
        match &self.result {
            Some(ResultData::Tree(tree)) => self.tree.notify(lparam, tree),
            _ => 0,
        }
    }

    pub fn message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            json_search::SHORTCUT => {
                let focused = lparam as HWND;
                let action = self.search.shortcut(wparam as u16, focused)?;
                self.search_action(action, focused);
                return Some(1);
            }
            WM_TIMER if wparam == AUTO_TIMER => {
                self.stop_timer();
                self.auto_due = true;
                self.run_auto();
            }
            WM_TIMER if wparam == json_search::REFRESH_TIMER => {
                if let Some(select) = self.search.cancel_refresh() {
                    let editor = if select {
                        self.search_editor(self.search_scope)
                    } else if self.search_scope == SearchScope::Result {
                        self.load_text();
                        self.text
                    } else {
                        self.input
                    };
                    self.search.refresh(editor, select);
                }
            }
            JOB_DONE => self.finish_job(),
            MORE_CHILDREN if wparam == self.tree.hwnd as WPARAM => {
                if let Some(ResultData::Tree(tree)) = &self.result {
                    self.tree.load_more(tree);
                }
            }
            _ => return None,
        }
        Some(0)
    }

    fn search_action(&mut self, action: Action, focused: HWND) {
        match action {
            Action::Open => {
                let scope = if focused == self.text || focused == self.tree.hwnd {
                    SearchScope::Result
                } else if focused == self.input {
                    SearchScope::Input
                } else {
                    self.search_scope
                };
                self.open_search(scope);
            }
            Action::Scope(scope) => self.open_search(if scope == 0 {
                SearchScope::Input
            } else {
                SearchScope::Result
            }),
            Action::QueryChanged => self.search.schedule_refresh(true),
            Action::Close => {
                self.search.show(false);
                self.layout_current();
                let control = match self.search_scope {
                    SearchScope::Input => self.input,
                    SearchScope::Result if self.tree_visible => self.tree.hwnd,
                    SearchScope::Result => self.text,
                };
                unsafe { SetFocus(control) };
            }
            Action::Find { backwards } => {
                let editor = self.search_editor(self.search_scope);
                self.search.find(editor, backwards);
            }
        }
    }

    fn layout_current(&self) {
        let (width, height) = self.ui.client_size();
        self.layout(width, height);
    }

    fn open_search(&mut self, scope: SearchScope) {
        let was_open = self.search.open;
        self.search_scope = scope;
        self.search.show(true);
        self.search
            .select_scope(usize::from(scope == SearchScope::Result));
        if !was_open {
            self.layout_current();
        }
        self.search_editor(scope);
        self.search.focus();
        self.search.schedule_refresh(true);
    }

    fn search_editor(&mut self, scope: SearchScope) -> HWND {
        match scope {
            SearchScope::Input => self.input,
            SearchScope::Result => {
                if self.tree_visible {
                    self.load_text();
                    self.show_tree(false);
                }
                self.text
            }
        }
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
        self.search.document_changed(self.input);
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
        self.search.document_changed(self.input);
        self.reset_output();
        unsafe { SetFocus(self.input) };
        self.ui.status("已清空输入和结果。");
    }

    fn reset_output(&mut self) {
        self.error_location = None;
        self.result = None;
        self.text_loaded = true;
        ui::set_text(self.text, "");
        self.search.document_changed(self.text);
        self.tree.clear();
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
        if self.tree.hwnd.is_null() {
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
            self.search.document_changed(self.input);
        }
        if let Some(original) = completed.restored {
            self.input_revision = self.input_revision.wrapping_add(1);
            ui::set_code_text(self.input, &original);
            self.search.document_changed(self.input);
        }
        self.error_location = None;
        self.tree.clear();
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
                    self.search.document_changed(self.text);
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
        self.search.document_changed(self.text);
    }

    fn show_tree(&mut self, visible: bool) {
        self.tree_visible = visible;
        ui::show(self.text, !visible);
        ui::show(self.result_lines, !visible);
        ui::show(self.tree.hwnd, visible);
        ui::set_text(self.toggle_tree, "树视图");
        ui::set_selected(self.toggle_tree, visible);
        ui::set_selected(self.text_view, !visible);
    }

    fn update_buttons(&self) {
        let ready = self.pending.is_none();
        for button in self.operations.into_iter().chain([
            self.paste,
            self.clear,
            self.toggle_tree,
            self.text_view,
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
        if !self.tree.render(tree) {
            self.load_text();
            self.show_tree(false);
            self.ui.status_error("无法显示树视图。");
            return;
        }
        let count = tree.node_count();
        self.show_tree(true);
        self.tree_status(count);
    }

    fn tree_status(&self, count: usize) {
        self.ui.status(&format!("树视图 · {count} 个节点"));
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
