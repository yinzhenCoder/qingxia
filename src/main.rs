#![cfg_attr(not(test), windows_subsystem = "windows")]

mod clock;
mod codec_page;
mod codecs;
mod floating;
mod identity;
mod json;
mod json_highlight;
mod json_page;
mod json_search;
mod json_tree;
mod pages;
mod preferences;
mod settings_page;
mod time_diff;
mod ui;
mod updates;

use std::cell::RefCell;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{
    ICC_TREEVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::Ime::{
    GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_F, VK_F3, VK_K, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

use codec_page::{JwtPage, TextCodec, TextCodecPage};
use floating::{DISABLE_BALL, EXIT_TOOLBOX, FloatingBall, OPEN_TOOLBOX};
use json_page::JsonPage;
use pages::{IdentityPage, TimePage, UuidPage};
use settings_page::{
    COLLAPSE_TOOLBOX, SETTINGS_BALL_STATE, SettingsPage, THEME_CHANGED, TOGGLE_BALL,
    TOGGLE_DOCKING, TOOL_LIST_CHANGED, UPDATE_PREF_CHANGED,
};
use ui::{Kind, Ui};

const PAGE_CLASS: *const u16 = w!("OfflineToolbox.Page");
const APP_NAME: *const u16 = w!("轻匣");
const APP_ICON: *const u16 = 101usize as *const u16;
const NAV: u16 = 20;
const SIDEBAR: i32 = 178;
const CLOCK: usize = 8;
fn tool_name(i: usize) -> &'static str {
    preferences::TOOL_NAMES.get(i).copied().unwrap_or("设置")
}
const SETTINGS_INDEX: usize = preferences::TOOL_NAMES.len();
const PAGE_COUNT: usize = SETTINGS_INDEX + 1;
const STATUS_HEIGHT: i32 = 23;
const MIN_WIDTH: i32 = 620 + SIDEBAR;
const MIN_HEIGHT: i32 = 585;
const UPDATE_TIMER: usize = 110;
const PAGE_ENTER: u32 = WM_APP + 33;
const SIX_HOURS_MS: u32 = 6 * 60 * 60 * 1000;

fn schedule_updates(hwnd: HWND) {
    unsafe {
        KillTimer(hwnd, UPDATE_TIMER);
        if preferences::check_updates() {
            SetTimer(hwnd, UPDATE_TIMER, SIX_HOURS_MS, None);
            PostMessageW(hwnd, updates::CHECK, 0, 0);
        }
    }
}

struct InstanceHandle(HANDLE);

impl Drop for InstanceHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn main() {
    if !run() {
        unsafe {
            MessageBoxW(
                null_mut(),
                w!("初始化窗口失败。"),
                APP_NAME,
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

fn run() -> bool {
    unsafe {
        let at_login = preferences::launched_at_login();
        let instance_name = ui::wide(concat!(
            "Local\\OfflineToolbox.Instance.",
            env!("CARGO_PKG_VERSION")
        ));
        let root_class = ui::wide(concat!(
            "OfflineToolbox.MainWindow.",
            env!("CARGO_PKG_VERSION")
        ));
        let app_title = ui::wide(concat!("轻匣 ", env!("CARGO_PKG_VERSION")));
        let instance_handle = InstanceHandle(CreateMutexW(null(), 0, instance_name.as_ptr()));
        let already_running =
            !instance_handle.0.is_null() && GetLastError() == ERROR_ALREADY_EXISTS;
        let existing = FindWindowW(root_class.as_ptr(), null());
        if already_running || !existing.is_null() {
            if !at_login && !existing.is_null() {
                let mut process_id = 0;
                GetWindowThreadProcessId(existing, &mut process_id);
                if process_id != 0 {
                    AllowSetForegroundWindow(process_id);
                }
                PostMessageW(existing, OPEN_TOOLBOX, 0, 0);
            }
            return true;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let (choice, custom_rgb) = preferences::color_scheme();
        ui::apply_palette(choice, custom_rgb);
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_TREEVIEW_CLASSES,
        });
        let instance = GetModuleHandleW(null());
        if !register_class(instance, root_class.as_ptr(), Some(root_proc), true)
            || !register_class(instance, PAGE_CLASS, Some(page_proc), false)
        {
            return false;
        }

        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        let mut target = RECT {
            left: 0,
            top: 0,
            right: ui::scale(1076),
            bottom: ui::scale(690),
        };
        AdjustWindowRectEx(&mut target, style, 0, 0);
        let mut work = RECT::default();
        let work_available =
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0) != 0;
        let (x, y, width, height) = if work_available {
            let width = (target.right - target.left).min(work.right - work.left);
            let height = (target.bottom - target.top).min(work.bottom - work.top);
            (
                work.left + (work.right - work.left - width) / 2,
                work.top + (work.bottom - work.top - height) / 2,
                width,
                height,
            )
        } else {
            (
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                target.right - target.left,
                target.bottom - target.top,
            )
        };
        let hwnd = CreateWindowExW(
            0,
            root_class.as_ptr(),
            app_title.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return false;
        }
        if !at_login || SendMessageW(hwnd, COLLAPSE_TOOLBOX, 0, 0) == 0 {
            SendMessageW(hwnd, OPEN_TOOLBOX, 0, 0);
        }

        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                -1 => return false,
                0 => break,
                _ => {
                    let visible = IsWindowVisible(hwnd) != 0;
                    if visible && handle_shortcut(hwnd, &msg) {
                        continue;
                    }
                    if !visible || IsDialogMessageW(hwnd, &msg) == 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
        }
        true
    }
}

fn handle_shortcut(root: HWND, msg: &MSG) -> bool {
    unsafe {
        let key = msg.wParam as u16;
        if msg.message != WM_KEYDOWN
            || !matches!(key, VK_ESCAPE | VK_F | VK_F3 | VK_K | VK_RETURN)
            || (msg.hwnd != root && IsChild(root, msg.hwnd) == 0)
        {
            return false;
        }
        if ui::dropdown_is_open(msg.hwnd) || composing_text(msg.hwnd) {
            if key != VK_ESCAPE {
                return false;
            }
            TranslateMessage(msg);
            DispatchMessageW(msg);
            return true;
        }
        if key == VK_ESCAPE && msg.lParam & (1isize << 30) != 0 {
            // Holding Esc after dismissing a dropdown should not close the window.
            return true;
        }
        let pointer = GetWindowLongPtrW(root, GWLP_USERDATA) as *const RefCell<Shell>;
        if key == VK_K && GetKeyState(i32::from(VK_CONTROL)) < 0 {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return false;
            }
            if let Some(shell) = pointer.as_ref().and_then(|slot| slot.try_borrow().ok()) {
                for i in shell.nav_order() {
                    AppendMenuW(
                        menu,
                        if i == shell.active {
                            MF_CHECKED
                        } else {
                            MF_STRING
                        },
                        NAV as usize + i,
                        ui::wide(tool_name(i)).as_ptr(),
                    );
                }
            }
            let mut pos = POINT {
                x: ui::scale(8),
                y: ui::scale(50),
            };
            ClientToScreen(root, &mut pos);
            TrackPopupMenu(menu, 0, pos.x, pos.y, 0, root, null());
            DestroyMenu(menu);
            return true;
        }
        if let Some(page) = pointer
            .as_ref()
            .and_then(|slot| slot.try_borrow().ok())
            .map(|s| s.pages[s.active])
        {
            if SendMessageW(page, json_search::SHORTCUT, msg.wParam, msg.hwnd as LPARAM) != 0 {
                return true;
            }
        }
        if key == VK_ESCAPE {
            SendMessageW(root, WM_CLOSE, 0, 0);
            return true;
        }
        false
    }
}

fn composing_text(hwnd: HWND) -> bool {
    unsafe {
        let input = ImmGetContext(hwnd);
        if input.is_null() {
            return false;
        }
        let composing = ImmGetCompositionStringW(input, GCS_COMPSTR, null_mut(), 0) > 0;
        ImmReleaseContext(hwnd, input);
        composing
    }
}

fn register_class(
    instance: HINSTANCE,
    name: *const u16,
    procedure: WNDPROC,
    application: bool,
) -> bool {
    unsafe {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: procedure,
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: if application {
                LoadIconW(instance, APP_ICON)
            } else {
                null_mut()
            },
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassExW(&class) != 0
    }
}

struct Shell {
    ui: Ui,
    nav: [HWND; PAGE_COUNT],
    brand: HWND,
    status: HWND,
    pages: [HWND; PAGE_COUNT],
    active: usize,
    visible_tools: u32,
    tool_order: preferences::ToolOrder,
    ball_enabled: bool,
    docking_enabled: bool,
    ball: Option<FloatingBall>,
}

impl Shell {
    fn new(hwnd: HWND) -> Self {
        let ui = Ui::new(hwnd);
        let visible_tools = preferences::visible_tools();
        let tool_order = preferences::tool_order();
        let shell = Self {
            ui,
            nav: std::array::from_fn(|i| ui.make(Kind::Button, tool_name(i), NAV + i as u16)),
            brand: ui.make(Kind::Title, "轻匣", 0),
            status: ui.make(Kind::Status, "就绪", ui::STATUS_ID),
            pages: [null_mut(); PAGE_COUNT],
            active: preferences::first_visible_tool(visible_tools, &tool_order),
            visible_tools,
            tool_order,
            ball_enabled: preferences::ball_enabled(),
            docking_enabled: preferences::docking_enabled(),
            ball: None,
        };
        shell.refresh_nav();
        shell
    }

    fn nav_order(&self) -> impl Iterator<Item = usize> + '_ {
        self.tool_order
            .into_iter()
            .filter(|&index| self.visible_tools & (1 << index) != 0)
            .chain([SETTINGS_INDEX])
    }

    fn refresh_nav(&self) {
        for (i, &button) in self.nav.iter().enumerate() {
            ui::show(
                button,
                i == SETTINGS_INDEX || self.visible_tools & (1 << i) != 0,
            );
            ui::set_selected(button, i == self.active);
        }
    }

    fn open(&mut self) {
        let hwnd = self.ui.hwnd();
        if self.pages[self.active].is_null() {
            self.select(self.active);
        }
        unsafe {
            ShowWindow(
                hwnd,
                if IsIconic(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(hwnd);
            if GetFocus().is_null() {
                SetFocus(self.nav[self.active]);
            }
            self.layout();
            InvalidateRect(hwnd, null(), 0);
            UpdateWindow(hwnd);
            PostMessageW(hwnd, updates::READY, 0, 0);
        }
        if let Some(ball) = &self.ball {
            ball.hide();
        }
    }

    fn collapse(&mut self) -> bool {
        if !self.ball_enabled {
            return false;
        }
        let hwnd = self.ui.hwnd();
        if self.ball.is_none() {
            self.ball = FloatingBall::new(hwnd);
            if let Some(ball) = &self.ball {
                ball.set_docking(self.docking_enabled);
            }
        }
        let Some(ball) = &self.ball else {
            self.ui.status_error("无法显示悬浮球。");
            return false;
        };
        ball.show();
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
        true
    }

    fn set_ball_enabled(&mut self, enabled: bool) {
        match preferences::set_ball_enabled(enabled) {
            Ok(()) => {
                self.ball_enabled = enabled;
                if !enabled {
                    self.ball = None;
                }
                self.refresh_settings();
                self.ui.status(if enabled {
                    "悬浮球已开启。"
                } else {
                    "悬浮球已关闭。"
                });
            }
            Err(message) => self.ui.status_error(&message),
        }
    }

    fn refresh_settings(&self) {
        let settings = self.pages[SETTINGS_INDEX];
        if !settings.is_null() {
            let flags = usize::from(self.ball_enabled) | (usize::from(self.docking_enabled) << 1);
            unsafe {
                SendMessageW(settings, SETTINGS_BALL_STATE, flags, 0);
            }
        }
    }

    fn toggle_docking(&mut self) {
        let enabled = !self.docking_enabled;
        match preferences::set_docking_enabled(enabled) {
            Ok(()) => {
                self.docking_enabled = enabled;
                if let Some(ball) = &self.ball {
                    ball.set_docking(enabled);
                }
                self.refresh_settings();
                self.ui.status(if enabled {
                    "自动贴边已开启。"
                } else {
                    "自动贴边已关闭。"
                });
            }
            Err(error) => self.ui.status_error(&error),
        }
    }

    fn refresh_theme(&self) {
        ui::refresh_palette(self.ui.hwnd());
        if let Some(ball) = &self.ball {
            ball.refresh_theme();
        }
        unsafe {
            RedrawWindow(
                self.ui.hwnd(),
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
            );
        }
    }

    fn select(&mut self, index: usize) {
        if index != SETTINGS_INDEX && self.visible_tools & (1 << index) == 0 {
            return;
        }
        let root = self.ui.hwnd();
        if index == self.active && !self.pages[index].is_null() {
            return;
        }
        if self.pages[index].is_null() {
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_CONTROLPARENT,
                    PAGE_CLASS,
                    w!(""),
                    WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                    0,
                    0,
                    0,
                    0,
                    root,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                )
            };
            if hwnd.is_null() {
                self.ui.status_error("无法打开工具页面。");
                return;
            }
            let page = match index {
                0 => Page::Json(JsonPage::new(hwnd)),
                1 => Page::Time(TimePage::new(hwnd)),
                2 => Page::Uuid(UuidPage::new(hwnd)),
                3 => Page::Identity(IdentityPage::new(hwnd)),
                4 => Page::TimeDiff(time_diff::TimeDiffPage::new(hwnd)),
                5 => Page::TextCodec(TextCodecPage::new(hwnd, TextCodec::Url)),
                6 => Page::Jwt(JwtPage::new(hwnd)),
                7 => Page::TextCodec(TextCodecPage::new(hwnd, TextCodec::Base64)),
                CLOCK => Page::Clock(clock::Clock::new(hwnd, self.nav[CLOCK])),
                _ => Page::Settings(SettingsPage::new(hwnd)),
            };
            unsafe {
                SetWindowLongPtrW(
                    hwnd,
                    GWLP_USERDATA,
                    Box::into_raw(Box::new(RefCell::new(page))) as isize,
                );
            }
            self.pages[index] = hwnd;
        }
        if index != self.active {
            ui::show(self.pages[self.active], false);
        }
        self.active = index;
        self.refresh_nav();
        self.layout();
        ui::show(self.pages[index], true);
        self.ui.status("就绪");
        unsafe { SendMessageW(self.pages[index], PAGE_ENTER, 0, 0) };
        if index == SETTINGS_INDEX {
            self.refresh_settings();
        }
    }

    fn layout(&self) {
        let (width, height) = self.ui.client_size();
        let inset = ui::WORKSPACE_INSET;
        self.ui.place(
            self.status,
            inset,
            height - STATUS_HEIGHT + 3,
            width - 2 * inset,
            18,
        );
        if !self.pages[self.active].is_null() {
            self.ui.place(
                self.pages[self.active],
                SIDEBAR,
                0,
                width - SIDEBAR,
                height - STATUS_HEIGHT,
            );
        }
        self.ui.place(self.brand, 22, 11, 128, 40);
        let bottom = height - STATUS_HEIGHT - 52;
        let step = ((bottom - 60) / 9).clamp(42, 55);
        for (row, i) in self.nav_order().enumerate() {
            let y = if i == SETTINGS_INDEX {
                bottom
            } else {
                60 + row as i32 * step
            };
            self.ui.place(self.nav[i], 9, y, SIDEBAR - 18, step - 3);
        }
    }
}

enum Page {
    Clock(clock::Clock),
    Json(JsonPage),
    Time(TimePage),
    TimeDiff(time_diff::TimeDiffPage),
    Uuid(UuidPage),
    Identity(IdentityPage),
    TextCodec(TextCodecPage),
    Jwt(JwtPage),
    Settings(SettingsPage),
}

unsafe extern "system" fn root_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                let shell = Box::new(RefCell::new(Shell::new(hwnd)));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(shell) as isize);
                let hide_focus = UIS_SET as WPARAM | ((UISF_HIDEFOCUS as WPARAM) << 16);
                SendMessageW(hwnd, WM_CHANGEUISTATE, hide_focus, 0);
                schedule_updates(hwnd);
                return 0;
            }
            updates::CHECK => {
                if wparam != 0 || preferences::check_updates() {
                    updates::check(hwnd, wparam != 0);
                }
                return 0;
            }
            updates::READY => {
                updates::finish(hwnd);
                return 0;
            }
            UPDATE_PREF_CHANGED => {
                schedule_updates(hwnd);
                return 0;
            }
            WM_TIMER if wparam == UPDATE_TIMER => {
                PostMessageW(hwnd, updates::CHECK, 0, 0);
                return 0;
            }
            WM_GETMINMAXINFO => {
                let mut bounds = RECT {
                    left: 0,
                    top: 0,
                    right: ui::scale(MIN_WIDTH),
                    bottom: ui::scale(MIN_HEIGHT),
                };
                AdjustWindowRectEx(&mut bounds, WS_OVERLAPPEDWINDOW, 0, 0);
                let info = &mut *(lparam as *mut MINMAXINFO);
                info.ptMinTrackSize = POINT {
                    x: bounds.right - bounds.left,
                    y: bounds.bottom - bounds.top,
                };
                return 0;
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                return ui::control_color(msg, wparam, lparam);
            }
            WM_DRAWITEM => return ui::draw_button(lparam),
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                paint_shell(hwnd);
                return 0;
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return 0;
            }
            EXIT_TOOLBOX => {
                DestroyWindow(hwnd);
                return 0;
            }
            WM_NCDESTROY => {
                let pointer = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut RefCell<Shell>;
                if !pointer.is_null() {
                    drop(Box::from_raw(pointer));
                }
            }
            _ => {}
        }

        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Shell>;
        if let Some(shell) = pointer.as_ref()
            && let Ok(mut shell) = shell.try_borrow_mut()
        {
            match msg {
                OPEN_TOOLBOX => {
                    shell.open();
                    return 0;
                }
                DISABLE_BALL => {
                    shell.open();
                    shell.set_ball_enabled(false);
                    return 0;
                }
                TOGGLE_BALL => {
                    let enabled = !shell.ball_enabled;
                    shell.set_ball_enabled(enabled);
                    return 0;
                }
                TOGGLE_DOCKING => {
                    shell.toggle_docking();
                    return 0;
                }
                THEME_CHANGED => {
                    shell.refresh_theme();
                    return 0;
                }
                TOOL_LIST_CHANGED => {
                    shell.visible_tools = preferences::visible_tools();
                    shell.tool_order = preferences::tool_order();
                    shell.refresh_nav();
                    if shell.active != SETTINGS_INDEX
                        && shell.visible_tools & (1 << shell.active) == 0
                    {
                        let next =
                            preferences::first_visible_tool(shell.visible_tools, &shell.tool_order);
                        shell.select(next);
                    } else {
                        shell.layout();
                    }
                    return 0;
                }
                COLLAPSE_TOOLBOX if wparam == 0 || IsIconic(hwnd) != 0 => {
                    return shell.collapse() as LRESULT;
                }
                WM_CLOSE => {
                    if shell.collapse() {
                        return 0;
                    }
                }
                WM_SIZE if wparam == SIZE_MINIMIZED as usize => {
                    if shell.ball_enabled {
                        PostMessageW(hwnd, COLLAPSE_TOOLBOX, 1, 0);
                    }
                    return 0;
                }
                WM_SIZE => {
                    shell.layout();
                    InvalidateRect(hwnd, null(), 0);
                    return 0;
                }
                WM_COMMAND => {
                    let (id, code) = command_parts(wparam);
                    if code == 0 && (NAV..NAV + PAGE_COUNT as u16).contains(&id) {
                        shell.select((id - NAV) as usize);
                        return 0;
                    }
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn paint_shell(hwnd: HWND) {
    unsafe {
        let mut paint = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut paint);
        let mut area = RECT::default();
        GetClientRect(hwnd, &mut area);
        FillRect(hdc, &area, ui::paper_brush(hdc));
        let brush = GetStockObject(DC_BRUSH) as HBRUSH;
        SetDCBrushColor(hdc, ui::workspace_rule());
        let y = area.bottom - ui::scale(STATUS_HEIGHT);
        let rule = RECT {
            top: y,
            bottom: y + 1,
            ..area
        };
        FillRect(hdc, &rule, brush);
        let x = ui::scale(SIDEBAR) - 1;
        FillRect(
            hdc,
            &RECT {
                left: x,
                right: x + 1,
                top: 0,
                bottom: y,
            },
            brush,
        );
        EndPaint(hwnd, &paint);
    }
}

fn command_parts(wparam: WPARAM) -> (u16, u16) {
    (wparam as u16, (wparam >> 16) as u16)
}

unsafe extern "system" fn page_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => {
                let mut area = RECT::default();
                let hdc = wparam as HDC;
                GetClientRect(hwnd, &mut area);
                ui::paint_workspace(hdc, &area);
                return 1;
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                return ui::control_color(msg, wparam, lparam);
            }
            WM_DRAWITEM => return ui::draw_button(lparam),
            WM_NCDESTROY => {
                let pointer = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut RefCell<Page>;
                if !pointer.is_null() {
                    drop(Box::from_raw(pointer));
                }
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            _ => {}
        }
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Page>;
        if let Some(slot) = pointer.as_ref()
            && let Ok(mut page) = slot.try_borrow_mut()
        {
            match msg {
                WM_SIZE => {
                    let mut bounds = RECT::default();
                    GetClientRect(hwnd, &mut bounds);
                    let width = ui::unscale(bounds.right);
                    let height = ui::unscale(bounds.bottom);
                    match &*page {
                        Page::Clock(page) => page.layout(width, height),
                        Page::Json(page) => page.layout(width, height),
                        Page::Time(page) => page.layout(width, height),
                        Page::TimeDiff(page) => page.layout(width),
                        Page::Uuid(page) => page.layout(width, height),
                        Page::Identity(page) => page.layout(width, height),
                        Page::TextCodec(page) => page.layout(width, height),
                        Page::Jwt(page) => page.layout(width, height),
                        Page::Settings(page) => page.layout(width),
                    }
                    return 0;
                }
                WM_COMMAND => {
                    let (id, notification) = command_parts(wparam);
                    match &mut *page {
                        Page::Clock(page) => page.command(id, notification),
                        Page::Json(page) => page.command(id, notification),
                        Page::Time(page) => page.command(id, notification),
                        Page::TimeDiff(page) => page.command(id, notification),
                        Page::Uuid(page) => page.command(id, notification),
                        Page::Identity(page) => page.command(id, notification),
                        Page::TextCodec(page) => page.command(id, notification),
                        Page::Jwt(page) => page.command(id, notification),
                        Page::Settings(page) => page.command(id, notification),
                    }
                    return 0;
                }
                WM_NOTIFY => match &mut *page {
                    Page::Json(page) => return page.notify(lparam),
                    Page::Jwt(page) => return page.notify(lparam),
                    _ => {}
                },
                PAGE_ENTER => {
                    match &mut *page {
                        Page::Uuid(page) => page.generate(),
                        Page::Identity(page) => page.generate(),
                        _ => {}
                    }
                    return 0;
                }
                SETTINGS_BALL_STATE => {
                    if let Page::Settings(page) = &*page {
                        page.set_floating(wparam & 1 != 0, wparam & 2 != 0);
                        page.refresh_startup();
                    }
                    return 0;
                }
                _ => {
                    let result = match &mut *page {
                        Page::Clock(page) => page.message(msg),
                        Page::Json(page) => page.message(msg, wparam, lparam),
                        Page::Jwt(page) => page.message(msg, wparam, lparam),
                        Page::TextCodec(page) => page.message(msg, wparam),
                        _ => None,
                    };
                    if let Some(result) = result {
                        return result;
                    }
                }
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}
