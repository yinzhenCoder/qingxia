use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::EM_SETPASSWORDCHAR;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CBN_SELCHANGE, EN_CHANGE, GetWindowTextLengthW, SendMessageW,
};

use crate::codecs;
use crate::ui::{self, Kind, Ui};

const PADDING: i32 = 28;
const GAP: i32 = 16;
const BUTTON_HEIGHT: i32 = 34;
const ENCODE: u16 = 601;
const DECODE: u16 = 602;
const COPY: u16 = 603;
const FORMAT: u16 = 604;
const INPUT: u16 = 605;

#[derive(Clone, Copy)]
pub enum TextCodec {
    Url,
    Base64,
}

pub struct TextCodecPage {
    ui: Ui,
    codec: TextCodec,
    title: HWND,
    format: HWND,
    encode: HWND,
    decode: HWND,
    hint: HWND,
    input_label: HWND,
    input: HWND,
    output_label: HWND,
    copy: HWND,
    output: HWND,
    result: String,
}

impl TextCodecPage {
    pub fn new(parent: HWND, codec: TextCodec, title: &str) -> Self {
        let ui = Ui::new(parent);
        let (formats, hint) = match codec {
            TextCodec::Url => (
                ["URL 组件", "表单（空格转 +）"],
                "转换 UTF-8 文本。可以输入一个路径段或查询参数值。",
            ),
            TextCodec::Base64 => (
                ["标准 Base64", "URL 安全 Base64"],
                "转换 UTF-8 文本。解码时忽略空格和换行。",
            ),
        };
        let page = Self {
            ui,
            codec,
            title: ui.make(Kind::Title, title, 0),
            format: ui.make(Kind::Combo, "", FORMAT),
            encode: ui.make(Kind::Primary, "编码", ENCODE),
            decode: ui.make(Kind::Button, "解码", DECODE),
            hint: ui.make(Kind::Hint, hint, 0),
            input_label: ui.make(Kind::Section, "输入", 0),
            input: ui.make(Kind::Editor, "", INPUT),
            output_label: ui.make(Kind::Section, "结果", 0),
            copy: ui.make(Kind::Button, "复制结果", COPY),
            output: ui.make(Kind::Output, "", 0),
            result: String::new(),
        };
        ui::combo_items(page.format, &formats, 0);
        unsafe { EnableWindow(page.copy, 0) };
        page
    }

    pub fn layout(&self, width: i32, height: i32) {
        let right = width - PADDING;
        let area = right - PADDING;
        let column = (area - GAP) / 2;
        let second = PADDING + column + GAP;
        let place = |control, x, y, w, h| self.ui.place(control, x, y, w, h);
        place(self.title, PADDING, 24, area, 39);
        place(self.format, PADDING, 82, 176, 136);
        place(self.encode, PADDING + 188, 82, 82, BUTTON_HEIGHT);
        place(self.decode, PADDING + 280, 82, 82, BUTTON_HEIGHT);
        place(self.hint, PADDING, 126, area, 22);
        place(self.input_label, PADDING, 166, column, 24);
        place(self.output_label, second, 166, right - second - 98, 24);
        place(self.copy, right - 88, 160, 88, BUTTON_HEIGHT);
        place(self.input, PADDING, 202, column, height - 220);
        place(self.output, second, 202, right - second, height - 220);
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        let code = u32::from(notification);
        if (id == INPUT && code == EN_CHANGE) || (id == FORMAT && code == CBN_SELCHANGE) {
            if !self.result.is_empty() {
                self.set_result(String::new());
                self.ui.status("就绪");
            }
            return;
        }
        if code != BN_CLICKED {
            return;
        }
        match id {
            ENCODE | DECODE => self.convert(id == ENCODE),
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

    fn convert(&mut self, encode: bool) {
        let input = ui::get_text(self.input);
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

pub struct JwtPage {
    ui: Ui,
    title: HWND,
    decode_tab: HWND,
    encode_tab: HWND,
    token_label: HWND,
    decode: HWND,
    token: HWND,
    header_label: HWND,
    decoded_payload_label: HWND,
    header: HWND,
    decoded_payload: HWND,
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
    pub fn new(parent: HWND, title: &str) -> Self {
        let ui = Ui::new(parent);
        let page = Self {
            ui,
            title: ui.make(Kind::Title, title, 0),
            decode_tab: ui.make(Kind::Button, "解码", DECODE_TAB),
            encode_tab: ui.make(Kind::Button, "编码", ENCODE_TAB),
            token_label: ui.make(Kind::Section, "JWT", 0),
            decode: ui.make(Kind::Primary, "解码 JWT", DECODE_TOKEN),
            token: ui.make(Kind::Editor, "", TOKEN_INPUT),
            header_label: ui.make(Kind::Section, "Header", 0),
            decoded_payload_label: ui.make(Kind::Section, "Payload", 0),
            header: ui.make(Kind::Output, "", 0),
            decoded_payload: ui.make(Kind::Output, "", 0),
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

    fn switch_tab(&self, encode: bool) {
        ui::set_selected(self.encode_tab, encode);
        ui::set_selected(self.decode_tab, !encode);
        for control in [
            self.token_label,
            self.decode,
            self.token,
            self.header_label,
            self.decoded_payload_label,
            self.header,
            self.decoded_payload,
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
    }

    pub fn layout(&self, width: i32, height: i32) {
        let right = width - PADDING;
        let area = right - PADDING;
        let column = (area - GAP) / 2;
        let second = PADDING + column + GAP;
        let place = |control, x, y, w, h| self.ui.place(control, x, y, w, h);
        place(self.title, PADDING, 24, area, 39);
        place(self.decode_tab, PADDING, 80, 86, BUTTON_HEIGHT);
        place(self.encode_tab, PADDING + 96, 80, 86, BUTTON_HEIGHT);

        place(self.token_label, PADDING, 141, area - 106, 24);
        place(self.decode, right - 94, 135, 94, BUTTON_HEIGHT);
        place(self.token, PADDING, 177, area, 104);
        place(self.header_label, PADDING, 296, column, 24);
        place(self.decoded_payload_label, second, 296, right - second, 24);
        place(self.header, PADDING, 326, column, height - 373);
        place(
            self.decoded_payload,
            second,
            326,
            right - second,
            height - 373,
        );
        place(self.decode_hint, PADDING, height - 36, area, 22);

        let secret_top = height / 2 + 14;
        place(self.payload_label, PADDING, 141, area, 24);
        place(self.payload, PADDING, 175, area, secret_top - 185);
        place(self.secret_label, PADDING, secret_top, area, 22);
        place(
            self.secret,
            PADDING,
            secret_top + 27,
            area - 108,
            BUTTON_HEIGHT,
        );
        place(self.sign, right - 96, secret_top + 27, 96, BUTTON_HEIGHT);
        place(self.signed_label, PADDING, secret_top + 81, area - 106, 24);
        place(self.copy, right - 94, secret_top + 75, 94, BUTTON_HEIGHT);
        place(
            self.signed,
            PADDING,
            secret_top + 117,
            area,
            height - secret_top - 135,
        );
    }

    pub fn command(&self, id: u16, notification: u16) {
        match (id, u32::from(notification)) {
            (DECODE_TAB | ENCODE_TAB, BN_CLICKED) => {
                self.switch_tab(id == ENCODE_TAB);
                self.ui.status("就绪");
            }
            (DECODE_TOKEN, BN_CLICKED) => self.decode_token(),
            (SIGN_TOKEN, BN_CLICKED) => self.sign_token(),
            (COPY_TOKEN, BN_CLICKED) => ui::copy_result(self.ui, &ui::get_text(self.signed)),
            (TOKEN_INPUT, EN_CHANGE) if unsafe { GetWindowTextLengthW(self.header) } > 0 => {
                self.set_decoded("", "");
                self.ui.status("就绪");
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

    fn decode_token(&self) {
        match codecs::decode_jwt(&ui::get_text(self.token)) {
            Ok((header, payload)) if output_fits(&header) && output_fits(&payload) => {
                self.set_decoded(&header, &payload);
                self.ui.status("已解码，签名未验证。");
            }
            result => {
                self.set_decoded("", "");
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

    fn set_decoded(&self, header: &str, payload: &str) {
        ui::set_code_text(self.header, header);
        ui::set_code_text(self.decoded_payload, payload);
    }

    fn set_signed(&self, token: &str) {
        ui::set_code_text(self.signed, token);
        unsafe { EnableWindow(self.copy, i32::from(!token.is_empty())) };
    }
}

fn output_fits(text: &str) -> bool {
    text.len() <= ui::EDIT_LIMIT || text.encode_utf16().count() <= ui::EDIT_LIMIT
}
