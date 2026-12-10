use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Controls::EM_SETPASSWORDCHAR;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CBN_SELCHANGE, EN_CHANGE, GetWindowTextLengthW, KillTimer, SendMessageW, SetTimer,
    WM_TIMER,
};

use crate::json::Tree;
use crate::json_search::{self, Action, SearchBar};
use crate::json_tree::{MORE_CHILDREN, TreeView};
use crate::ui::{self, Kind, Ui};
use crate::{codecs, json_highlight};

const PADDING: i32 = ui::WORKSPACE_INSET;
const BUTTON_HEIGHT: i32 = 28;
const ENCODE: u16 = 601;
const DECODE: u16 = 602;
const COPY: u16 = 603;
const FORMAT: u16 = 604;
const INPUT: u16 = 605;
const CONVERT_TIMER: usize = 602;

#[derive(Clone, Copy)]
pub enum TextCodec {
    Url,
    Base64,
}

pub struct TextCodecPage {
    ui: Ui,
    codec: TextCodec,
    format: HWND,
    encode: HWND,
    decode: HWND,
    encoding: bool,
    input_label: HWND,
    input: HWND,
    output_label: HWND,
    copy: HWND,
    output: HWND,
    result: String,
}

impl TextCodecPage {
    pub fn new(parent: HWND, codec: TextCodec) -> Self {
        let ui = Ui::new(parent);
        let formats = match codec {
            TextCodec::Url => ["URL 组件", "表单（空格转 +）"],
            TextCodec::Base64 => ["标准 Base64", "URL 安全 Base64"],
        };
        let page = Self {
            ui,
            codec,
            format: ui.make(Kind::Combo, "", FORMAT),
            encode: ui.make(Kind::Button, "编码", ENCODE),
            decode: ui.make(Kind::Button, "解码", DECODE),
            encoding: true,
            input_label: ui.make(Kind::Section, "原文", 0),
            input: ui.make(Kind::Editor, "", INPUT),
            output_label: ui.make(Kind::Section, "编码结果", 0),
            copy: ui.make(Kind::Button, "复制结果", COPY),
            output: ui.make(Kind::Output, "", 0),
            result: String::new(),
        };
        ui::combo_items(page.format, &formats, 0);
        ui::set_selected(page.encode, true);
        unsafe { EnableWindow(page.copy, 0) };
        page
    }

    pub fn layout(&self, width: i32, height: i32) {
        let right = width - PADDING;
        let area = right - PADDING;
        let place = |control, x, y, w, h| self.ui.place(control, x, y, w, h);
        place(
            self.encode,
            ui::TOOLBAR_START,
            ui::TOOLBAR_TOP,
            56,
            BUTTON_HEIGHT,
        );
        place(
            self.decode,
            ui::TOOLBAR_START + 62,
            ui::TOOLBAR_TOP,
            56,
            BUTTON_HEIGHT,
        );
        place(
            self.format,
            ui::TOOLBAR_START + 128,
            ui::TOOLBAR_TOP,
            148,
            136,
        );
        let bottom = height - 10;
        let input_top = 72;
        let available = (bottom - input_top - 42).max(0);
        let input_height = match self.codec {
            TextCodec::Url => (available / 5).clamp(60, 120).min(available),
            TextCodec::Base64 => available / 2,
        };
        let output_top = input_top + input_height + 42;
        place(self.input_label, PADDING, input_top - 23, area, 19);
        place(self.input, PADDING, input_top, area, input_height);
        place(self.output_label, PADDING, output_top - 23, area - 84, 19);
        place(self.copy, right - 74, output_top - 31, 74, BUTTON_HEIGHT);
        place(self.output, PADDING, output_top, area, bottom - output_top);
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        let code = u32::from(notification);
        if (id == INPUT && code == EN_CHANGE) || (id == FORMAT && code == CBN_SELCHANGE) {
            if !self.result.is_empty() {
                self.set_result(String::new());
                self.ui.status("就绪");
            }
            unsafe { SetTimer(self.ui.hwnd(), CONVERT_TIMER, 250, None) };
            return;
        }
        if code != BN_CLICKED {
            return;
        }
        match id {
            ENCODE | DECODE => {
                self.encoding = id == ENCODE;
                ui::set_selected(self.encode, self.encoding);
                ui::set_selected(self.decode, !self.encoding);
                ui::set_text(
                    self.input_label,
                    if self.encoding {
                        "原文"
                    } else {
                        "编码文本"
                    },
                );
                ui::set_text(
                    self.output_label,
                    if self.encoding {
                        "编码结果"
                    } else {
                        "解码结果"
                    },
                );
                unsafe { KillTimer(self.ui.hwnd(), CONVERT_TIMER) };
                self.convert();
            }
            COPY => {
                if ui::copy_text(self.ui.hwnd(), &self.result) {
                    self.ui.status("已复制到剪贴板。");
                } else {
                    self.ui.status_error("暂时无法访问剪贴板，请重试。");
                }
            }
            _ => {}
        }
    }

    pub fn message(&mut self, msg: u32, wparam: WPARAM) -> Option<LRESULT> {
        if msg != WM_TIMER || wparam != CONVERT_TIMER {
            return None;
        }
        unsafe { KillTimer(self.ui.hwnd(), CONVERT_TIMER) };
        if crate::composing_text(self.input) {
            unsafe { SetTimer(self.ui.hwnd(), CONVERT_TIMER, 250, None) };
        } else {
            self.convert();
        }
        Some(0)
    }

    fn convert(&mut self) {
        let input = ui::get_text(self.input);
        if input.is_empty() {
            self.set_result(String::new());
            self.ui.status("就绪");
            return;
        }
        let encode = self.encoding;
        let alternate = ui::combo_selection(self.format) == 1;
        let converted = match (self.codec, encode) {
            (TextCodec::Url, true) => Ok(codecs::encode_url(&input, alternate)),
            (TextCodec::Url, false) => codecs::decode_url(&input, alternate),
            (TextCodec::Base64, true) => Ok(codecs::encode_base64(&input, alternate)),
            (TextCodec::Base64, false) => codecs::decode_base64(&input, alternate),
        };
        match converted {
            Ok(result) if output_fits(&result) => {
                self.set_result(result);
                self.ui.status(if encode {
                    "已编码。"
                } else {
                    "已解码。"
                });
            }
            result => {
                self.set_result(String::new());
                self.ui
                    .status_error(result.err().unwrap_or("结果过长，请分段转换。"));
            }
        }
    }

    fn set_result(&mut self, result: String) {
        ui::set_code_text(self.output, &result);
        unsafe { EnableWindow(self.copy, i32::from(!result.is_empty())) };
        self.result = result;
    }
}

const DECODE_TAB: u16 = 611;
const ENCODE_TAB: u16 = 612;
const DECODE_TOKEN: u16 = 613;
const SIGN_TOKEN: u16 = 614;
const COPY_TOKEN: u16 = 615;
const TOKEN_INPUT: u16 = 616;
const PAYLOAD_INPUT: u16 = 617;
const SECRET_INPUT: u16 = 618;

const HEADER_PART: u16 = 619;
const PAYLOAD_PART: u16 = 620;
const JWT_TREE: u16 = 621;
const JWT_TEXT: u16 = 622;

struct JwtDocument {
    text: HWND,
    lines: HWND,
    tree: TreeView,
    source: String,
    parsed: Option<Tree>,
    tree_visible: bool,
}

impl JwtDocument {
    fn new(ui: Ui) -> Self {
        let text = ui.make_rich_output();
        Self {
            text,
            lines: ui.make_line_numbers(text),
            tree: TreeView::new(ui, text),
            source: String::new(),
            parsed: None,
            tree_visible: false,
        }
    }

    fn set(&mut self, source: String) {
        self.tree.clear();
        self.parsed = None;
        self.tree_visible = false;
        if !ui::uses_rich_edit()
            || !json_highlight::rtf(&source).is_some_and(|rtf| ui::set_rich_text(self.text, &rtf))
        {
            ui::set_code_text(self.text, &source);
        }
        self.source = source;
    }

    fn show(&self, active: bool) {
        ui::show(self.text, active && !self.tree_visible);
        ui::show(self.lines, active && !self.tree_visible);
        ui::show(self.tree.hwnd, active && self.tree_visible);
    }

    fn layout(&self, ui: Ui, y: i32, width: i32, height: i32) {
        let gutter = ui::LINE_GUTTER_WIDTH;
        ui.place(self.lines, PADDING, y, gutter, height);
        ui.place(self.text, PADDING + gutter, y, width - gutter, height);
        self.tree.layout(PADDING, y, width, height);
    }

    fn open_tree(&mut self) -> Result<(), String> {
        if self.parsed.is_none() {
            let tree = Tree::parse(self.source.clone()).map_err(|error| error.message)?;
            if !self.tree.render(&tree) {
                return Err("无法显示树视图。".into());
            }
            self.parsed = Some(tree);
        }
        self.tree_visible = true;
        Ok(())
    }

    fn focused_control(&self) -> HWND {
        if self.tree_visible {
            self.tree.hwnd
        } else {
            self.text
        }
    }
}

pub struct JwtPage {
    ui: Ui,
    decode_tab: HWND,
    encode_tab: HWND,
    token_label: HWND,
    decode: HWND,
    token: HWND,
    parts: [HWND; 2],
    documents: [JwtDocument; 2],
    part: usize,
    encode: bool,
    toggle_tree: HWND,
    text_view: HWND,
    search: SearchBar,
    decode_hint: HWND,
    payload_label: HWND,
    payload: HWND,
    secret_label: HWND,
    secret: HWND,
    sign: HWND,
    signed_label: HWND,
    copy: HWND,
    signed: HWND,
}

impl JwtPage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let mut page = Self {
            ui,
            decode_tab: ui.make(Kind::Button, "解码", DECODE_TAB),
            encode_tab: ui.make(Kind::Button, "编码", ENCODE_TAB),
            token_label: ui.make(Kind::Section, "JWT", 0),
            decode: ui.make(Kind::Primary, "解码 JWT", DECODE_TOKEN),
            token: ui.make(Kind::Editor, "", TOKEN_INPUT),
            parts: [
                ui.make(Kind::Button, "Header", HEADER_PART),
                ui.make(Kind::Button, "Payload", PAYLOAD_PART),
            ],
            documents: std::array::from_fn(|_| JwtDocument::new(ui)),
            part: 1,
            encode: false,
            toggle_tree: ui.make(Kind::Button, "树视图", JWT_TREE),
            text_view: ui.make(Kind::Button, "文本", JWT_TEXT),
            search: SearchBar::new(ui, None),
            decode_hint: ui.make(Kind::Hint, "解码仅展示内容，签名和有效期均未验证。", 0),
            payload_label: ui.make(Kind::Section, "Payload（JSON 对象）", 0),
            payload: ui.make(Kind::Editor, "{}", PAYLOAD_INPUT),
            secret_label: ui.make(Kind::Label, "HS256 密钥（至少 32 个 UTF-8 字节）", 0),
            secret: ui.make(Kind::Input, "", SECRET_INPUT),
            sign: ui.make(Kind::Primary, "生成 JWT", SIGN_TOKEN),
            signed_label: ui.make(Kind::Section, "签名后的 JWT", 0),
            copy: ui.make(Kind::Button, "复制 JWT", COPY_TOKEN),
            signed: ui.make(Kind::Output, "", 0),
        };
        unsafe {
            SendMessageW(page.secret, EM_SETPASSWORDCHAR, '●' as usize, 0);
            EnableWindow(page.copy, 0);
        }
        page.switch_tab(false);
        page
    }

    fn switch_tab(&mut self, encode: bool) {
        self.encode = encode;
        if encode {
            self.search.show(false);
        } else if self.documents[0].source.is_empty() {
            unsafe { SetTimer(self.ui.hwnd(), CONVERT_TIMER, 250, None) };
        }
        ui::set_selected(self.encode_tab, encode);
        ui::set_selected(self.decode_tab, !encode);
        for control in [
            self.token_label,
            self.decode,
            self.token,
            self.parts[0],
            self.parts[1],
            self.toggle_tree,
            self.text_view,
            self.search.button,
            self.decode_hint,
        ] {
            ui::show(control, !encode);
        }
        for control in [
            self.payload_label,
            self.payload,
            self.secret_label,
            self.secret,
            self.sign,
            self.signed_label,
            self.copy,
            self.signed,
        ] {
            ui::show(control, encode);
        }
        self.refresh_result();
    }

    fn refresh_result(&self) {
        for (part, (tab, document)) in self.parts.into_iter().zip(&self.documents).enumerate() {
            ui::set_selected(tab, part == self.part);
            document.show(!self.encode && part == self.part);
        }
        let active = &self.documents[self.part];
        ui::set_selected(self.toggle_tree, active.tree_visible);
        ui::set_selected(self.text_view, !active.tree_visible);
        unsafe { EnableWindow(self.toggle_tree, i32::from(!active.source.is_empty())) };
    }

    pub fn layout(&self, width: i32, height: i32) {
        let right = width - PADDING;
        let area = right - PADDING;
        let place = |control, x, y, w, h| self.ui.place(control, x, y, w, h);
        place(
            self.decode_tab,
            ui::TOOLBAR_START,
            ui::TOOLBAR_TOP,
            64,
            BUTTON_HEIGHT,
        );
        place(
            self.encode_tab,
            ui::TOOLBAR_START + 70,
            ui::TOOLBAR_TOP,
            64,
            BUTTON_HEIGHT,
        );

        let input_top = 70;
        let token_height = (height / 6).clamp(56, 100);
        let result_y = input_top + token_height + 9;
        place(self.token_label, PADDING, 48, 62, 19);
        place(
            self.decode,
            ui::TOOLBAR_START + 144,
            ui::TOOLBAR_TOP,
            84,
            BUTTON_HEIGHT,
        );
        place(self.token, PADDING, input_top, area, token_height);
        place(self.parts[0], PADDING, result_y, 74, BUTTON_HEIGHT);
        place(self.parts[1], PADDING + 80, result_y, 74, BUTTON_HEIGHT);
        place(self.text_view, right - 181, result_y, 48, BUTTON_HEIGHT);
        place(self.toggle_tree, right - 127, result_y, 69, BUTTON_HEIGHT);
        place(self.search.button, right - 52, result_y, 52, BUTTON_HEIGHT);
        let mut output_top = result_y + BUTTON_HEIGHT + 6;
        if self.search.open {
            self.search.layout(self.ui, PADDING, right, output_top);
            output_top += json_search::HEIGHT + json_search::GAP;
        }
        for document in &self.documents {
            document.layout(self.ui, output_top, area, height - output_top - 30);
        }
        place(self.decode_hint, PADDING, height - 24, area, 18);

        let secret_top = height - (height / 4).clamp(76, 144) - 86;
        place(self.payload_label, PADDING, 46, area, 20);
        place(
            self.payload,
            PADDING,
            input_top,
            area,
            secret_top - input_top - 8,
        );
        place(self.secret_label, PADDING, secret_top, area, 18);
        place(
            self.secret,
            PADDING,
            secret_top + 20,
            area - 90,
            BUTTON_HEIGHT,
        );
        place(self.sign, right - 84, secret_top + 20, 84, BUTTON_HEIGHT);
        place(self.signed_label, PADDING, secret_top + 63, area - 90, 19);
        place(self.copy, right - 84, secret_top + 54, 84, BUTTON_HEIGHT);
        let signed_top = secret_top + 86;
        place(
            self.signed,
            PADDING,
            signed_top,
            area,
            height - signed_top - 10,
        );
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        if !self.encode
            && let Some(action) = SearchBar::command(id, notification)
        {
            self.search_action(action);
            return;
        }
        match (id, u32::from(notification)) {
            (DECODE_TAB | ENCODE_TAB, BN_CLICKED) => {
                self.switch_tab(id == ENCODE_TAB);
                self.ui.status("就绪");
            }
            (HEADER_PART | PAYLOAD_PART, BN_CLICKED) => {
                self.part = usize::from(id == PAYLOAD_PART);
                self.refresh_result();
                self.search.schedule_refresh(true);
            }
            (JWT_TREE, BN_CLICKED) => match self.documents[self.part].open_tree() {
                Ok(()) => self.refresh_result(),
                Err(error) => self.ui.status_error(&error),
            },
            (JWT_TEXT, BN_CLICKED) => {
                self.documents[self.part].tree_visible = false;
                self.refresh_result();
            }
            (DECODE_TOKEN, BN_CLICKED) => {
                unsafe { KillTimer(self.ui.hwnd(), CONVERT_TIMER) };
                self.decode_token(true);
            }
            (SIGN_TOKEN, BN_CLICKED) => self.sign_token(),
            (COPY_TOKEN, BN_CLICKED) => ui::copy_result(self.ui, &ui::get_text(self.signed)),
            (TOKEN_INPUT, EN_CHANGE) => {
                if !self.documents[0].source.is_empty() {
                    self.set_decoded(String::new(), String::new());
                    self.ui.status("就绪");
                }
                unsafe { SetTimer(self.ui.hwnd(), CONVERT_TIMER, 250, None) };
            }
            (PAYLOAD_INPUT | SECRET_INPUT, EN_CHANGE)
                if unsafe { GetWindowTextLengthW(self.signed) } > 0 =>
            {
                self.set_signed("");
                self.ui.status("就绪");
            }
            _ => {}
        }
    }

    pub fn message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_TIMER if wparam == CONVERT_TIMER => {
                unsafe { KillTimer(self.ui.hwnd(), CONVERT_TIMER) };
                if !self.encode {
                    self.decode_token(false);
                }
                Some(0)
            }
            WM_TIMER if wparam == json_search::REFRESH_TIMER => {
                if let Some(select) = self.search.cancel_refresh() {
                    if select {
                        self.documents[self.part].tree_visible = false;
                        self.refresh_result();
                    }
                    self.search.refresh(self.documents[self.part].text, select);
                }
                Some(0)
            }
            json_search::SHORTCUT if !self.encode => {
                let action = self.search.shortcut(wparam as u16, lparam as HWND)?;
                self.search_action(action);
                Some(1)
            }
            MORE_CHILDREN => {
                for document in &mut self.documents {
                    if wparam == document.tree.hwnd as WPARAM
                        && let Some(tree) = &document.parsed
                    {
                        document.tree.load_more(tree);
                    }
                }
                Some(0)
            }
            _ => None,
        }
    }

    pub fn notify(&mut self, lparam: LPARAM) -> LRESULT {
        let document = &mut self.documents[self.part];
        match &document.parsed {
            Some(tree) => document.tree.notify(lparam, tree),
            None => 0,
        }
    }

    fn search_action(&mut self, action: Action) {
        match action {
            Action::Open => {
                self.documents[self.part].tree_visible = false;
                self.refresh_result();
                self.search.show(true);
                let (width, height) = self.ui.client_size();
                self.layout(width, height);
                self.search.focus();
                self.search.schedule_refresh(true);
            }
            Action::Close => {
                self.search.show(false);
                let (width, height) = self.ui.client_size();
                self.layout(width, height);
                unsafe { SetFocus(self.documents[self.part].focused_control()) };
            }
            Action::Find { backwards } => {
                let document = &mut self.documents[self.part];
                document.tree_visible = false;
                let text = document.text;
                self.refresh_result();
                self.search.find(text, backwards);
            }
            Action::QueryChanged => self.search.schedule_refresh(true),
            Action::Scope(_) => {}
        }
    }

    fn decode_token(&mut self, explicit: bool) {
        let token = ui::get_text(self.token);
        if !explicit && token.bytes().filter(|&byte| byte == b'.').take(3).count() != 2 {
            return;
        }
        match codecs::decode_jwt(&token) {
            Ok((header, payload)) if output_fits(&header) && output_fits(&payload) => {
                self.set_decoded(header, payload);
                self.ui.status("已解码，签名未验证。");
            }
            result => {
                self.set_decoded(String::new(), String::new());
                self.ui
                    .status_error(&result.err().unwrap_or_else(|| "解码结果过长。".into()));
            }
        }
    }

    fn sign_token(&self) {
        match codecs::encode_jwt(&ui::get_text(self.payload), &ui::get_text(self.secret)) {
            Ok(token) if output_fits(&token) => {
                self.set_signed(&token);
                self.ui.status("已生成 HS256 JWT。");
            }
            result => {
                self.set_signed("");
                self.ui
                    .status_error(&result.err().unwrap_or_else(|| "生成的 JWT 过长。".into()));
            }
        }
    }

    fn set_decoded(&mut self, header: String, payload: String) {
        for (document, text) in self.documents.iter_mut().zip([header, payload]) {
            document.set(text);
        }
        self.search.document_changed(self.documents[self.part].text);
        self.refresh_result();
    }

    fn set_signed(&self, token: &str) {
        ui::set_code_text(self.signed, token);
        unsafe { EnableWindow(self.copy, i32::from(!token.is_empty())) };
    }
}

fn output_fits(text: &str) -> bool {
    text.len() <= ui::EDIT_LIMIT || text.encode_utf16().count() <= ui::EDIT_LIMIT
}
