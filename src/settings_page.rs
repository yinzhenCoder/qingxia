use std::cell::Cell;
use std::mem::size_of;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::Dialogs::{
    CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW, CommDlgExtendedError,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CB_SETCURSEL, CBN_SELCHANGE, CBN_SELENDOK, GA_ROOT, GetAncestor, PostMessageW,
    SW_SHOWNORMAL, SendMessageW, WM_APP,
};
use windows_sys::w;

use crate::preferences;
use crate::ui::{self, Kind, Ui, combo_items, combo_selection, set_selected, set_text, show};

pub const TOGGLE_BALL: u32 = WM_APP + 44;
pub const COLLAPSE_TOOLBOX: u32 = WM_APP + 45;
pub const SETTINGS_BALL_STATE: u32 = WM_APP + 46;
pub const TOGGLE_DOCKING: u32 = WM_APP + 47;
pub const THEME_CHANGED: u32 = WM_APP + 48;
pub const TOOL_LIST_CHANGED: u32 = WM_APP + 49;
pub const UPDATE_PREF_CHANGED: u32 = WM_APP + 50;

const BALL: u16 = 501;
const COLLAPSE: u16 = 502;
const START_AT_LOGIN: u16 = 503;
const DOCKING: u16 = 504;
const COLOR_SCHEME: u16 = 505;
const PICK_COLOR: u16 = 506;
const TAB_BASE: u16 = 510;
const TOOL_BASE: u16 = 520;
const AUTOMATIC_UPDATES: u16 = 531;
const CHECK_NOW: u16 = 532;
const FEEDBACK: u16 = 533;
const GUIDE: u16 = 534;
const TOOL_UP: u16 = 540;
const TOOL_DOWN: u16 = 550;
const CUSTOM_SCHEME: u32 = 3;

struct ToolRow {
    name: HWND,
    visibility: HWND,
    up: HWND,
    down: HWND,
}

pub struct SettingsPage {
    ui: Ui,
    title: HWND,
    tabs: [HWND; 3],
    tab: Cell<usize>,
    floating: Cell<bool>,
    tools_heading: HWND,
    tools_hint: HWND,
    tools: [ToolRow; preferences::TOOL_NAMES.len()],
    tool_order: Cell<preferences::ToolOrder>,
    visible_tools: Cell<u32>,
    version_label: HWND,
    version_hint: HWND,
    check_now: HWND,
    update_label: HWND,
    update_hint: HWND,
    updates_toggle: HWND,
    feedback_label: HWND,
    feedback_hint: HWND,
    feedback: HWND,
    guide: HWND,
    color_label: HWND,
    scheme: HWND,
    pick_color: HWND,
    palette: Cell<(u32, u32)>,
    ball_label: HWND,
    ball_hint: HWND,
    ball: HWND,
    collapse: HWND,
    docking_label: HWND,
    docking_hint: HWND,
    docking: HWND,
    startup_label: HWND,
    startup_hint: HWND,
    startup: HWND,
}

impl SettingsPage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let palette = preferences::color_scheme();
        let page = Self {
            ui,
            title: ui.make(Kind::Title, "设置", 0),
            tabs: std::array::from_fn(|i| {
                ui.make(
                    Kind::Button,
                    ["外观与启动", "常用工具", "版本与反馈"][i],
                    TAB_BASE + i as u16,
                )
            }),
            tab: Cell::new(0),
            floating: Cell::new(preferences::ball_enabled()),
            tools_heading: ui.make(Kind::Section, "侧栏工具", 0),
            tools_hint: ui.make(
                Kind::Hint,
                "调整上下顺序，或选择每个工具是否显示在侧栏。",
                0,
            ),
            tools: std::array::from_fn(|i| ToolRow {
                name: ui.make(Kind::Label, "", 0),
                visibility: ui.make(Kind::Button, "", TOOL_BASE + i as u16),
                up: ui.make(Kind::Button, "上移", TOOL_UP + i as u16),
                down: ui.make(Kind::Button, "下移", TOOL_DOWN + i as u16),
            }),
            tool_order: Cell::new(preferences::tool_order()),
            visible_tools: Cell::new(preferences::visible_tools()),
            version_label: ui.make(
                Kind::Section,
                concat!("轻匣 ", env!("CARGO_PKG_VERSION")),
                0,
            ),
            version_hint: ui.make(Kind::Hint, "从 GitHub Releases 检查最新正式版。", 0),
            check_now: ui.make(Kind::Primary, "检查更新", CHECK_NOW),
            update_label: ui.make(Kind::Section, "自动检查更新", 0),
            update_hint: ui.make(Kind::Hint, "启动时和运行期间检查，安装前会询问你。", 0),
            updates_toggle: ui.make(Kind::Button, "", AUTOMATIC_UPDATES),
            feedback_label: ui.make(Kind::Section, "工具建议", 0),
            feedback_hint: ui.make(Kind::Hint, "在官网留言，告诉我们你需要什么工具。", 0),
            feedback: ui.make(Kind::Button, "留言提建议", FEEDBACK),
            guide: ui.make(Kind::Button, "使用指南", GUIDE),
            color_label: ui.make(Kind::Section, "配色", 0),
            scheme: ui.make(Kind::Combo, "", COLOR_SCHEME),
            pick_color: ui.make(Kind::Button, "选择颜色", PICK_COLOR),
            palette: Cell::new(palette),
            ball_label: ui.make(Kind::Section, "悬浮球", 0),
            ball_hint: ui.make(Kind::Hint, "收起窗口后，用悬浮入口随时打开轻匣。", 0),
            ball: ui.make(Kind::Button, "已关闭", BALL),
            collapse: ui.make(Kind::Button, "收起到悬浮球", COLLAPSE),
            docking_label: ui.make(Kind::Section, "自动贴边", 0),
            docking_hint: ui.make(Kind::Hint, "悬浮球贴边后收成细条，鼠标移入即展开。", 0),
            docking: ui.make(Kind::Button, "已开启", DOCKING),
            startup_label: ui.make(Kind::Section, "开机启动", 0),
            startup_hint: ui.make(
                Kind::Hint,
                "登录 Windows 时启动轻匣。悬浮球开启时直接收起。",
                0,
            ),
            startup: ui.make(Kind::Button, "已关闭", START_AT_LOGIN),
        };
        combo_items(
            page.scheme,
            &["青绿", "靛蓝", "暖棕", "自定义"],
            palette.0 as usize,
        );
        page.refresh_tools();
        set_toggle(page.updates_toggle, preferences::check_updates());
        page.switch_tab(0);
        page
    }

    fn switch_tab(&self, tab: usize) {
        self.tab.set(tab);
        for (i, &button) in self.tabs.iter().enumerate() {
            set_selected(button, i == tab);
        }
        for hwnd in [
            self.color_label,
            self.scheme,
            self.pick_color,
            self.ball_label,
            self.ball_hint,
            self.ball,
            self.docking_label,
            self.docking_hint,
            self.docking,
            self.startup_label,
            self.startup_hint,
            self.startup,
        ] {
            show(hwnd, tab == 0);
        }
        show(self.collapse, tab == 0 && self.floating.get());
        show(self.tools_heading, tab == 1);
        show(self.tools_hint, tab == 1);
        for row in &self.tools {
            for hwnd in [row.name, row.visibility, row.up, row.down] {
                show(hwnd, tab == 1);
            }
        }
        for hwnd in [
            self.version_label,
            self.version_hint,
            self.check_now,
            self.update_label,
            self.update_hint,
            self.updates_toggle,
            self.feedback_label,
            self.feedback_hint,
            self.feedback,
            self.guide,
        ] {
            show(hwnd, tab == 2);
        }
    }

    pub fn layout(&self, width: i32) {
        let x = 28;
        let right = (width - 28).min(720);
        let toggle_width = 96;
        let toggle_x = right - toggle_width;
        let text_width = toggle_x - x - 16;
        self.ui.place(self.title, x, 24, right - x, 39);
        for (i, &tab) in self.tabs.iter().enumerate() {
            self.ui.place(tab, x + i as i32 * 119, 80, 110, 33);
        }
        self.ui
            .place(self.color_label, x, 151, text_width - 168, 24);
        self.ui.place(self.scheme, toggle_x - 166, 148, 154, 194);
        self.ui
            .place(self.pick_color, toggle_x, 148, toggle_width, 34);
        self.ui.place(self.ball_label, x, 216, text_width - 140, 26);
        self.ui.place(self.ball_hint, x, 252, right - x, 22);
        self.ui.place(self.ball, toggle_x, 214, toggle_width, 34);
        self.ui.place(self.collapse, toggle_x - 144, 214, 132, 34);
        self.ui.place(self.docking_label, x, 301, text_width, 26);
        self.ui.place(self.docking_hint, x, 337, right - x, 22);
        self.ui.place(self.docking, toggle_x, 299, toggle_width, 34);
        self.ui.place(self.startup_label, x, 386, text_width, 26);
        self.ui.place(self.startup_hint, x, 422, right - x, 22);
        self.ui.place(self.startup, toggle_x, 384, toggle_width, 34);

        self.ui.place(self.tools_heading, x, 140, text_width, 27);
        self.ui.place(self.tools_hint, x, 174, right - x, 24);
        let tools_right = right.min(x + 520);
        for (i, row) in self.tools.iter().enumerate() {
            let y = 207 + i as i32 * 39;
            self.ui.place(row.name, x, y + 6, tools_right - x - 242, 24);
            self.ui.place(row.visibility, tools_right - 226, y, 82, 32);
            self.ui.place(row.up, tools_right - 134, y, 62, 32);
            self.ui.place(row.down, tools_right - 62, y, 62, 32);
        }
        for (row, (heading, hint, button)) in [
            (self.version_label, self.version_hint, self.check_now),
            (self.update_label, self.update_hint, self.updates_toggle),
            (self.feedback_label, self.feedback_hint, self.feedback),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 148 + row as i32 * 90;
            self.ui.place(heading, x, y, text_width - 100, 28);
            self.ui.place(hint, x, y + 38, right - x, 22);
            self.ui.place(button, right - 110, y, 110, 34);
        }
        self.ui.place(self.guide, right - 220, 328, 100, 34);
    }

    pub fn set_floating(&self, enabled: bool, docking: bool) {
        set_toggle(self.ball, enabled);
        self.floating.set(enabled);
        show(self.collapse, enabled && self.tab.get() == 0);
        set_toggle(self.docking, docking);
        set_text(
            self.docking_hint,
            if docking {
                "贴边后收成细条，鼠标移入即展开。"
            } else {
                "悬浮球会停在拖放的位置。"
            },
        );
    }

    pub fn refresh_startup(&self) {
        match preferences::start_enabled() {
            Ok(enabled) => set_toggle(self.startup, enabled),
            Err(message) => {
                set_text(self.startup, "无法读取");
                self.ui.status_error(&message);
            }
        }
    }

    pub fn command(&self, id: u16, notification: u16) {
        if id == COLOR_SCHEME {
            let code = u32::from(notification);
            if code == CBN_SELENDOK || (code == CBN_SELCHANGE && !ui::dropdown_is_open(self.scheme))
            {
                self.apply_theme(combo_selection(self.scheme) as u32, self.palette.get().1);
            }
            return;
        }
        if u32::from(notification) != BN_CLICKED {
            return;
        }
        if (TAB_BASE..TAB_BASE + self.tabs.len() as u16).contains(&id) {
            self.switch_tab(usize::from(id - TAB_BASE));
            return;
        }
        for base in [TOOL_BASE, TOOL_UP, TOOL_DOWN] {
            if (base..base + self.tools.len() as u16).contains(&id) {
                let row = usize::from(id - base);
                if base == TOOL_BASE {
                    self.toggle_tool(row);
                } else {
                    self.move_tool(row, base == TOOL_UP);
                }
                return;
            }
        }
        if id == START_AT_LOGIN {
            match preferences::start_enabled().and_then(|enabled| {
                preferences::set_start_enabled(!enabled)?;
                Ok(!enabled)
            }) {
                Ok(enabled) => {
                    set_toggle(self.startup, enabled);
                    self.ui.status(if enabled {
                        "开机启动已开启。"
                    } else {
                        "开机启动已关闭。"
                    });
                }
                Err(message) => self.ui.status_error(&message),
            }
        } else {
            match id {
                BALL => self.send_to_shell(TOGGLE_BALL),
                COLLAPSE => self.send_to_shell(COLLAPSE_TOOLBOX),
                DOCKING => self.send_to_shell(TOGGLE_DOCKING),
                PICK_COLOR => self.choose_color(),
                AUTOMATIC_UPDATES => {
                    let enabled = !preferences::check_updates();
                    match preferences::set_check_updates(enabled) {
                        Ok(()) => {
                            set_toggle(self.updates_toggle, enabled);
                            self.send_to_shell(UPDATE_PREF_CHANGED);
                        }
                        Err(error) => self.ui.status_error(&error),
                    }
                }
                CHECK_NOW => unsafe {
                    PostMessageW(
                        GetAncestor(self.ui.hwnd(), GA_ROOT),
                        crate::updates::CHECK,
                        1,
                        0,
                    );
                },
                FEEDBACK => self.open_site(w!("https://qingxia.msfpswlai.cn/feedback")),
                GUIDE => self.open_site(w!("https://qingxia.msfpswlai.cn/guide")),
                _ => {}
            }
        }
    }

    fn refresh_tools(&self) {
        for (i, index) in self.tool_order.get().into_iter().enumerate() {
            let row = &self.tools[i];
            let visible = self.visible_tools.get() & (1 << index) != 0;
            set_text(row.name, preferences::TOOL_NAMES[index]);
            set_text(row.visibility, if visible { "已显示" } else { "已隐藏" });
            set_selected(row.visibility, visible);
            unsafe {
                EnableWindow(row.up, i32::from(i > 0));
                EnableWindow(row.down, i32::from(i + 1 < self.tools.len()));
            }
        }
    }

    fn toggle_tool(&self, row: usize) {
        let index = self.tool_order.get()[row];
        let mask = self.visible_tools.get() ^ (1 << index);
        match preferences::set_visible_tools(mask) {
            Ok(()) => {
                self.visible_tools.set(mask);
                self.refresh_tools();
                self.send_to_shell(TOOL_LIST_CHANGED);
                self.ui.status(&format!(
                    "{}已{}。",
                    preferences::TOOL_NAMES[index],
                    if mask & (1 << index) != 0 {
                        "显示"
                    } else {
                        "隐藏"
                    }
                ));
            }
            Err(error) => self.ui.status_error(&error),
        }
    }

    fn move_tool(&self, row: usize, up: bool) {
        let offset = if up { -1 } else { 1 };
        let Some(target) = row
            .checked_add_signed(offset)
            .filter(|&i| i < self.tools.len())
        else {
            return;
        };
        let mut order = self.tool_order.get();
        order.swap(row, target);
        match preferences::set_tool_order(order) {
            Ok(()) => {
                self.tool_order.set(order);
                self.refresh_tools();
                let row = &self.tools[target];
                let focus = if target + 1 == self.tools.len() || (up && target > 0) {
                    row.up
                } else {
                    row.down
                };
                unsafe { SetFocus(focus) };
                self.send_to_shell(TOOL_LIST_CHANGED);
                self.ui.status("工具顺序已保存。");
            }
            Err(error) => self.ui.status_error(&error),
        }
    }

    fn open_site(&self, url: *const u16) {
        let result = unsafe {
            ShellExecuteW(
                self.ui.hwnd(),
                w!("open"),
                url,
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result as isize) <= 32 {
            self.ui.status_error("无法打开默认浏览器。");
        }
    }

    fn send_to_shell(&self, message: u32) {
        unsafe {
            PostMessageW(GetAncestor(self.ui.hwnd(), GA_ROOT), message, 0, 0);
        }
    }

    fn choose_color(&self) {
        let mut recent_colors = [0x00ffffff; 16];
        let mut dialog = CHOOSECOLORW {
            lStructSize: size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: unsafe { GetAncestor(self.ui.hwnd(), GA_ROOT) },
            rgbResult: self.palette.get().1,
            lpCustColors: recent_colors.as_mut_ptr(),
            Flags: CC_FULLOPEN | CC_RGBINIT,
            ..Default::default()
        };
        if unsafe { ChooseColorW(&mut dialog) } != 0 {
            self.apply_theme(CUSTOM_SCHEME, dialog.rgbResult);
        } else if unsafe { CommDlgExtendedError() } != 0 {
            self.ui.status_error("无法打开颜色选择器。");
        }
    }

    fn apply_theme(&self, choice: u32, custom_rgb: u32) {
        let previous = self.palette.get();
        if (choice, custom_rgb) == previous {
            return;
        }
        let active = match preferences::set_color_scheme(choice, custom_rgb) {
            Ok(()) => {
                self.palette.set((choice, custom_rgb));
                ui::apply_palette(choice, custom_rgb);
                self.send_to_shell(THEME_CHANGED);
                self.ui.status("配色已更新。");
                choice
            }
            Err(error) => {
                self.ui.status_error(&error);
                previous.0
            }
        };
        unsafe {
            SendMessageW(self.scheme, CB_SETCURSEL, active as usize, 0);
        }
    }
}

fn set_toggle(control: HWND, enabled: bool) {
    set_text(control, if enabled { "已开启" } else { "已关闭" });
    set_selected(control, enabled);
}
