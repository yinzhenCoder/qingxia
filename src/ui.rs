use std::cell::{Cell, OnceCell};
use std::mem::{size_of, size_of_val};
use std::ptr::{copy_nonoverlapping, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETMARGINS, EM_SETREADONLY, ODS_COMBOBOXEDIT, ODS_DISABLED, ODS_FOCUS,
    ODS_NOFOCUSRECT, ODS_SELECTED, ODT_COMBOBOX, TVM_SETBKCOLOR, TVM_SETLINECOLOR,
    TVM_SETTEXTCOLOR, WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, IsWindowEnabled, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::{BOOL, PCWSTR};
use windows_sys::w;

pub const STATUS_ID: u16 = 9;
const KIND_PROPERTY: PCWSTR = w!("OfflineToolbox.Kind");
const SELECTED_PROPERTY: PCWSTR = w!("OfflineToolbox.Selected");
const HOT_PROPERTY: PCWSTR = w!("OfflineToolbox.Hot");
pub const EDIT_LIMIT: usize = 16 * 1024 * 1024;
const CF_UNICODETEXT: u32 = 13;
const SS_NOPREFIX: u32 = 0x0080;
const EM_LIMITTEXT: u32 = 0x00c5;
const EM_EXLIMITTEXT: u32 = WM_USER + 53;
const EM_SETBKGNDCOLOR: u32 = WM_USER + 67;
const EM_SETEVENTMASK: u32 = WM_USER + 69;
const EM_SETTEXTMODE: u32 = WM_USER + 89;
const TM_PLAINTEXT: usize = 1;
const TM_MULTILEVELUNDO: usize = 8;
const ENM_CHANGE: LPARAM = 1;
const FIELD_SUBCLASS: usize = 1;
const NAV_SUBCLASS: usize = 1;
const TREE_FRAME: usize = 0;

const BLACK: COLORREF = rgb(0, 0, 0);
const WHITE: COLORREF = rgb(255, 255, 255);
const DEFAULT_ACCENT: COLORREF = rgb(12, 101, 94);

const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | (g << 8) | (b << 16)
}

fn components(color: COLORREF) -> [u32; 3] {
    [color & 0xff, (color >> 8) & 0xff, (color >> 16) & 0xff]
}

fn mix(base: COLORREF, other: COLORREF, percent: u32) -> COLORREF {
    let base = components(base);
    let other = components(other);
    let component =
        |channel: usize| (base[channel] * (100 - percent) + other[channel] * percent + 50) / 100;
    rgb(component(0), component(1), component(2))
}

fn luminance(color: COLORREF) -> f32 {
    let [r, g, b] = components(color).map(|channel| {
        let srgb = channel as f32 / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn readable_accent(color: COLORREF) -> COLORREF {
    let light = luminance(color);
    if light < 0.018 {
        return mix(color, WHITE, 18);
    }
    if light <= 0.16 {
        return color;
    }

    // Keep white action text over the chosen hue at about 5:1 contrast or better.
    let (mut low, mut high) = (0, 100);
    while high - low > 1 {
        let mid = (low + high) / 2;
        if luminance(mix(BLACK, color, mid)) <= 0.16 {
            low = mid;
        } else {
            high = mid;
        }
    }
    mix(BLACK, color, low)
}

#[derive(Clone, Copy)]
struct Palette {
    paper: COLORREF,
    rail: COLORREF,
    ink: COLORREF,
    muted: COLORREF,
    output: COLORREF,
    read_only: COLORREF,
    edge: COLORREF,
    accent: COLORREF,
    pressed: COLORREF,
    focus: COLORREF,
    selection: COLORREF,
    workspace_rule: COLORREF,
    rail_rule: COLORREF,
    rail_hot: COLORREF,
    rail_active: COLORREF,
    rail_active_hot: COLORREF,
    rail_focus: COLORREF,
    rail_active_text: COLORREF,
    rail_marker: COLORREF,
}

impl Palette {
    fn new(choice: u32, custom_rgb: COLORREF) -> Self {
        let chosen = match choice {
            1 => rgb(65, 77, 157),
            2 => rgb(141, 79, 47),
            3 => custom_rgb & 0x00ff_ffff,
            _ => DEFAULT_ACCENT,
        };
        let accent = readable_accent(chosen);
        let hue = mix(chosen, accent, 65);
        let paper = mix(rgb(250, 251, 253), hue, 2);
        let rail = mix(rgb(20, 34, 48), hue, 10);
        let rail_active = mix(rail, accent, 30);
        Self {
            paper,
            rail,
            ink: mix(rgb(24, 39, 54), hue, 6),
            muted: mix(rgb(82, 99, 117), hue, 8),
            output: mix(WHITE, hue, 2),
            read_only: mix(WHITE, hue, 7),
            edge: mix(rgb(214, 221, 229), hue, 10),
            accent,
            pressed: mix(accent, BLACK, 19),
            focus: mix(accent, WHITE, 22),
            selection: mix(WHITE, hue, 10),
            workspace_rule: mix(paper, hue, 10),
            rail_rule: mix(rail, WHITE, 15),
            rail_hot: mix(rail, WHITE, 8),
            rail_active,
            rail_active_hot: mix(rail_active, WHITE, 8),
            rail_focus: mix(hue, WHITE, 46),
            rail_active_text: mix(hue, WHITE, 79),
            rail_marker: mix(hue, WHITE, 65),
        }
    }
}

#[repr(usize)]
#[derive(Clone, Copy)]
pub enum Kind {
    Label = 1,
    Title,
    Section,
    Hint,
    Button,
    Primary,
    Input,
    Editor,
    Output,
    Combo,
    Nav,
    Brand,
    Status,
}

struct Theme {
    dpi: i32,
    regular: HFONT,
    title: HFONT,
    section: HFONT,
    hint: HFONT,
    mono: HFONT,
    brand: HFONT,
    palette: Cell<Palette>,
    rich_edit: OnceCell<bool>,
}

thread_local! {
    static THEME: OnceCell<Theme> = const { OnceCell::new() };
}

fn with_theme<T>(f: impl FnOnce(&Theme) -> T) -> T {
    THEME.with(|theme| f(theme.get_or_init(Theme::new)))
}

impl Theme {
    fn new() -> Self {
        unsafe {
            let dpi = GetDpiForSystem().max(96) as i32;
            let font = |px: i32, weight, face| {
                CreateFontW(
                    -(px * dpi / 96),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    face,
                )
            };
            Self {
                dpi,
                regular: font(15, 400, w!("Microsoft YaHei UI")),
                title: font(28, 700, w!("Microsoft YaHei UI")),
                section: font(17, 600, w!("Microsoft YaHei UI")),
                hint: font(13, 400, w!("Microsoft YaHei UI")),
                mono: font(15, 400, w!("Consolas")),
                brand: font(21, 700, w!("Microsoft YaHei UI")),
                palette: Cell::new(Palette::new(0, 0)),
                rich_edit: OnceCell::new(),
            }
        }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            for object in [
                self.regular,
                self.title,
                self.section,
                self.hint,
                self.mono,
                self.brand,
            ] {
                DeleteObject(object);
            }
        }
    }
}

pub fn scale(value: i32) -> i32 {
    with_theme(|theme| (value * theme.dpi + 48) / 96)
}

pub fn unscale(value: i32) -> i32 {
    with_theme(|theme| (value * 96 + theme.dpi / 2) / theme.dpi)
}

fn palette() -> Palette {
    with_theme(|theme| theme.palette.get())
}

pub fn apply_palette(choice: u32, custom_rgb: COLORREF) {
    with_theme(|theme| theme.palette.set(Palette::new(choice, custom_rgb)));
}

pub fn accent_rgb() -> (u8, u8, u8) {
    let [r, g, b] = components(palette().accent);
    (r as u8, g as u8, b as u8)
}

pub fn workspace_rule() -> COLORREF {
    palette().workspace_rule
}

pub fn rail_rule() -> COLORREF {
    palette().rail_rule
}

fn solid_brush(dc: HDC, color: COLORREF) -> HBRUSH {
    unsafe {
        SetDCBrushColor(dc, color);
        GetStockObject(DC_BRUSH) as HBRUSH
    }
}

// The stock brush uses the color of this DC. Fill the area before changing it again.
pub fn paper_brush(dc: HDC) -> HBRUSH {
    solid_brush(dc, palette().paper)
}

pub fn rail_brush(dc: HDC) -> HBRUSH {
    solid_brush(dc, palette().rail)
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[derive(Clone, Copy)]
pub struct Ui {
    parent: HWND,
}

impl Ui {
    pub fn new(parent: HWND) -> Self {
        Self { parent }
    }

    pub fn hwnd(&self) -> HWND {
        self.parent
    }

    pub fn scale(&self, logical: i32) -> i32 {
        scale(logical)
    }

    pub fn make(&self, kind: Kind, label: &str, id: u16) -> HWND {
        with_theme(|theme| unsafe {
            let editor = matches!(kind, Kind::Editor | Kind::Output);
            let rich_edit = editor
                && *theme.rich_edit.get_or_init(|| {
                    !LoadLibraryExW(w!("Msftedit.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
                        .is_null()
                });
            let (class, styles, extra) = match kind {
                Kind::Label
                | Kind::Hint
                | Kind::Title
                | Kind::Section
                | Kind::Brand
                | Kind::Status => (w!("STATIC"), SS_NOPREFIX, 0),
                Kind::Button | Kind::Primary | Kind::Nav => {
                    (w!("BUTTON"), WS_TABSTOP | BS_OWNERDRAW as u32, 0)
                }
                Kind::Input => (w!("EDIT"), WS_TABSTOP | ES_AUTOHSCROLL as u32, 0),
                Kind::Editor | Kind::Output => {
                    let class = if rich_edit {
                        w!("RICHEDIT50W")
                    } else {
                        w!("EDIT")
                    };
                    let readonly = if matches!(kind, Kind::Output) {
                        ES_READONLY
                    } else {
                        0
                    };
                    (
                        class,
                        WS_TABSTOP
                            | WS_HSCROLL
                            | WS_VSCROLL
                            | (ES_MULTILINE | ES_AUTOHSCROLL | ES_AUTOVSCROLL | readonly) as u32,
                        0,
                    )
                }
                Kind::Combo => (
                    w!("COMBOBOX"),
                    WS_TABSTOP
                        | WS_VSCROLL
                        | (CBS_DROPDOWNLIST
                            | CBS_NOINTEGRALHEIGHT
                            | CBS_OWNERDRAWFIXED
                            | CBS_HASSTRINGS) as u32,
                    0,
                ),
            };
            let hwnd = CreateWindowExW(
                extra,
                class,
                wide(if editor { "" } else { label }).as_ptr(),
                WS_CHILD | WS_VISIBLE | styles,
                0,
                0,
                0,
                0,
                self.parent,
                id as usize as HMENU,
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            SetPropW(hwnd, KIND_PROPERTY, kind as usize as HANDLE);
            let font = match kind {
                Kind::Title => theme.title,
                Kind::Section => theme.section,
                Kind::Hint | Kind::Status => theme.hint,
                Kind::Editor | Kind::Output => theme.mono,
                Kind::Brand => theme.brand,
                _ => theme.regular,
            };
            if rich_edit {
                SendMessageW(hwnd, EM_SETTEXTMODE, TM_PLAINTEXT | TM_MULTILEVELUNDO, 0);
                SendMessageW(hwnd, EM_EXLIMITTEXT, 0, EDIT_LIMIT as isize);
                SendMessageW(hwnd, EM_SETEVENTMASK, 0, ENM_CHANGE);
                let background = if matches!(kind, Kind::Output) {
                    theme.palette.get().output
                } else {
                    WHITE
                };
                SendMessageW(hwnd, EM_SETBKGNDCOLOR, 0, background as LPARAM);
            } else if editor {
                SendMessageW(hwnd, EM_LIMITTEXT, EDIT_LIMIT, 0);
            }
            SendMessageW(hwnd, WM_SETFONT, font as usize, 0);
            match kind {
                Kind::Input | Kind::Editor | Kind::Output => {
                    let margin = scale(if editor { 9 } else { 5 }) as LPARAM;
                    SendMessageW(
                        hwnd,
                        EM_SETMARGINS,
                        (EC_LEFTMARGIN | EC_RIGHTMARGIN) as WPARAM,
                        margin | (margin << 16),
                    );
                    if SetWindowSubclass(hwnd, Some(field_proc), FIELD_SUBCLASS, kind as usize) != 0
                    {
                        recalculate_frame(hwnd);
                    }
                }
                Kind::Combo => {
                    SendMessageW(hwnd, CB_SETITEMHEIGHT, usize::MAX, scale(27) as LPARAM);
                    SendMessageW(hwnd, CB_SETITEMHEIGHT, 0, scale(28) as LPARAM);
                    SetWindowSubclass(hwnd, Some(field_proc), FIELD_SUBCLASS, kind as usize);
                }
                Kind::Nav => {
                    SetWindowSubclass(hwnd, Some(nav_proc), NAV_SUBCLASS, 0);
                }
                _ => {}
            }
            if editor {
                set_code_text(hwnd, label);
            }
            hwnd
        })
    }

    pub fn place(&self, hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                scale(x),
                scale(y),
                scale(w.max(0)),
                scale(h.max(0)),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn status(&self, message: &str) {
        self.set_status(message, false);
    }

    pub fn status_error(&self, message: &str) {
        self.set_status(message, true);
    }

    fn set_status(&self, message: &str, error: bool) {
        unsafe {
            let root = GetAncestor(self.parent, GA_ROOT);
            if root != self.parent && IsWindowVisible(self.parent) == 0 {
                return;
            }
            let label = GetDlgItem(root, i32::from(STATUS_ID));
            set_selected(label, error);
            set_text(label, message);
        }
    }
}

fn recalculate_frame(hwnd: HWND) {
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn style_tree(hwnd: HWND) {
    unsafe {
        if SetWindowSubclass(hwnd, Some(field_proc), FIELD_SUBCLASS, TREE_FRAME) == 0 {
            return;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let extended_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_BORDER as isize));
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            extended_style & !(WS_EX_CLIENTEDGE as isize),
        );
        apply_tree_palette(hwnd, &palette());
        recalculate_frame(hwnd);
    }
}

fn apply_tree_palette(hwnd: HWND, colors: &Palette) {
    unsafe {
        SendMessageW(hwnd, TVM_SETBKCOLOR, 0, colors.output as LPARAM);
        SendMessageW(hwnd, TVM_SETTEXTCOLOR, 0, colors.ink as LPARAM);
        SendMessageW(hwnd, TVM_SETLINECOLOR, 0, colors.edge as LPARAM);
    }
}

pub fn refresh_palette(root: HWND) {
    unsafe {
        EnumChildWindows(root, Some(refresh_control_palette), 0);
    }
}

unsafe extern "system" fn refresh_control_palette(hwnd: HWND, _data: LPARAM) -> BOOL {
    unsafe {
        let colors = palette();
        let kind = GetPropW(hwnd, KIND_PROPERTY) as usize;
        if kind == Kind::Output as usize
            && with_theme(|theme| theme.rich_edit.get().copied().unwrap_or(false))
        {
            // Update the background without touching the document or its selection.
            SendMessageW(hwnd, EM_SETBKGNDCOLOR, 0, colors.output as LPARAM);
        } else if kind == 0 {
            let mut role = 0;
            if GetWindowSubclass(hwnd, Some(field_proc), FIELD_SUBCLASS, &mut role) != 0
                && role == TREE_FRAME
            {
                apply_tree_palette(hwnd, &colors);
            }
        }
    }
    1
}

pub fn set_selected(hwnd: HWND, selected: bool) {
    unsafe {
        if selected {
            SetPropW(hwnd, SELECTED_PROPERTY, 1usize as HANDLE);
        } else {
            RemovePropW(hwnd, SELECTED_PROPERTY);
        }
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

pub fn control_color(msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let hdc = wparam as HDC;
        let hwnd = lparam as HWND;
        let kind = GetPropW(hwnd, KIND_PROPERTY) as usize;
        let active = !GetPropW(hwnd, SELECTED_PROPERTY).is_null();
        let colors = palette();
        let (ink, background) = if kind == Kind::Brand as usize {
            (WHITE, colors.rail)
        } else if kind == Kind::Input as usize && read_only(hwnd) {
            (colors.ink, colors.read_only)
        } else if kind == Kind::Output as usize {
            (colors.ink, colors.output)
        } else if msg == WM_CTLCOLOREDIT || kind == Kind::Input as usize {
            (colors.ink, WHITE)
        } else if kind == Kind::Status as usize && active {
            (rgb(170, 41, 36), colors.paper)
        } else if kind == Kind::Hint as usize || kind == Kind::Status as usize {
            (colors.muted, colors.paper)
        } else {
            (colors.ink, colors.paper)
        };
        SetTextColor(hdc, ink);
        SetBkColor(hdc, background);
        solid_brush(hdc, background) as LRESULT
    }
}

pub fn draw_button(lparam: LPARAM) -> LRESULT {
    unsafe {
        let item = &*(lparam as *const DRAWITEMSTRUCT);
        if item.CtlType == ODT_COMBOBOX {
            draw_combo_row(item);
            return 1;
        }
        let kind = GetPropW(item.hwndItem, KIND_PROPERTY) as usize;
        let nav = kind == Kind::Nav as usize;
        let primary = kind == Kind::Primary as usize;
        let active = !GetPropW(item.hwndItem, SELECTED_PROPERTY).is_null();
        let hot = nav && !GetPropW(item.hwndItem, HOT_PROPERTY).is_null();
        let pushed = item.itemState & ODS_SELECTED != 0;
        let disabled = item.itemState & ODS_DISABLED != 0;
        let keyboard_focus = item.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS
            && SendMessageW(item.hwndItem, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0;
        let colors = palette();
        let (fill, edge, ink) = if nav {
            let fill = match (active, hot || pushed) {
                (true, true) => colors.rail_active_hot,
                (true, false) => colors.rail_active,
                (false, true) => colors.rail_hot,
                (false, false) => colors.rail,
            };
            (
                fill,
                if keyboard_focus {
                    colors.rail_focus
                } else {
                    fill
                },
                if active {
                    colors.rail_active_text
                } else {
                    rgb(213, 226, 237)
                },
            )
        } else if disabled {
            (
                mix(colors.paper, colors.muted, 6),
                colors.edge,
                colors.muted,
            )
        } else if primary || active {
            let fill = if pushed {
                colors.pressed
            } else {
                colors.accent
            };
            (
                fill,
                if keyboard_focus { colors.focus } else { fill },
                WHITE,
            )
        } else {
            let fill = if pushed { colors.selection } else { WHITE };
            (
                fill,
                if keyboard_focus {
                    colors.accent
                } else {
                    colors.edge
                },
                colors.ink,
            )
        };

        let hdc = item.hDC;
        let mut bounds = item.rcItem;
        let background = if nav { colors.rail } else { colors.paper };
        draw_rounded_surface(hdc, &bounds, background, fill, edge);
        if active && nav {
            let rect = RECT {
                left: bounds.left + scale(3),
                top: bounds.top + scale(11),
                right: bounds.left + scale(6),
                bottom: bounds.bottom - scale(11),
            };
            FillRect(hdc, &rect, solid_brush(hdc, colors.rail_marker));
        }

        let align = if nav {
            bounds.left += scale(17);
            DT_LEFT
        } else {
            DT_CENTER
        };
        let mut label = [0; 96];
        let length = GetWindowTextW(item.hwndItem, label.as_mut_ptr(), label.len() as i32).max(0);
        draw_control_text(
            item.hwndItem,
            hdc,
            &label[..length as usize],
            &mut bounds,
            ink,
            align,
        );
        1
    }
}

unsafe extern "system" fn nav_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        match message {
            WM_MOUSEMOVE if GetPropW(hwnd, HOT_PROPERTY).is_null() => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut track) != 0 {
                    SetPropW(hwnd, HOT_PROPERTY, 1usize as HANDLE);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            WM_MOUSELEAVE => {
                RemovePropW(hwnd, HOT_PROPERTY);
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(nav_proc), id);
                RemovePropW(hwnd, HOT_PROPERTY);
                RemovePropW(hwnd, KIND_PROPERTY);
                RemovePropW(hwnd, SELECTED_PROPERTY);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

unsafe extern "system" fn field_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    kind: usize,
) -> LRESULT {
    unsafe {
        let combo = kind == Kind::Combo as usize;
        let single_line = kind == Kind::Input as usize;
        if single_line {
            match message {
                WM_NCPAINT => {
                    paint_edit_frame(hwnd, true);
                    return 0;
                }
                // The padded custom frame is part of the input's click target.
                WM_NCHITTEST => return HTCLIENT as LRESULT,
                _ => {}
            }
        }
        if combo {
            match message {
                WM_PAINT => {
                    let mut paint = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut paint);
                    paint_combo(hwnd, dc);
                    EndPaint(hwnd, &paint);
                    return 0;
                }
                WM_PRINTCLIENT => {
                    paint_combo(hwnd, wparam as HDC);
                    return 0;
                }
                WM_ERASEBKGND => return 1,
                _ => {}
            }
        }

        if message == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(field_proc), id);
            RemovePropW(hwnd, KIND_PROPERTY);
        }
        let native = DefSubclassProc(hwnd, message, wparam, lparam);
        if combo {
            if matches!(
                message,
                WM_SETFOCUS
                    | WM_KILLFOCUS
                    | WM_ENABLE
                    | WM_KEYDOWN
                    | WM_CHAR
                    | WM_MOUSEWHEEL
                    | WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | WM_CAPTURECHANGED
                    | WM_CANCELMODE
                    | CB_SETCURSEL
                    | CB_SHOWDROPDOWN
            ) {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            return native;
        }

        match message {
            WM_NCCALCSIZE if lparam != 0 => {
                // Both variants of WM_NCCALCSIZE start with the client rectangle.
                let rect = &mut *(lparam as *mut RECT);
                let edge = scale(1);
                let (horizontal, vertical) = if single_line {
                    (
                        scale(4),
                        ((rect.bottom - rect.top - scale(19)) / 2).max(edge),
                    )
                } else {
                    // Reserve the thin outline around the native text and scrollbar areas.
                    (edge, edge)
                };
                if rect.right - rect.left > horizontal * 2 && rect.bottom - rect.top > vertical * 2
                {
                    InflateRect(rect, -horizontal, -vertical);
                    return 0;
                }
            }
            WM_NCPAINT => paint_edit_frame(hwnd, false),
            WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | EM_SETREADONLY => {
                RedrawWindow(
                    hwnd,
                    std::ptr::null(),
                    null_mut(),
                    RDW_INVALIDATE | RDW_FRAME | RDW_NOCHILDREN,
                );
            }
            _ => {}
        }
        native
    }
}

fn field_edge(hwnd: HWND, colors: &Palette) -> COLORREF {
    unsafe {
        if GetFocus() == hwnd {
            colors.accent
        } else {
            colors.edge
        }
    }
}

fn read_only(hwnd: HWND) -> bool {
    unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) & ES_READONLY as isize != 0 }
}

fn paint_edit_frame(hwnd: HWND, rounded: bool) {
    unsafe {
        let mut bounds = RECT::default();
        let mut client = RECT::default();
        let mut origin = POINT::default();
        if GetWindowRect(hwnd, &mut bounds) == 0
            || GetClientRect(hwnd, &mut client) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
        {
            return;
        }
        OffsetRect(&mut client, origin.x - bounds.left, origin.y - bounds.top);
        let offset_x = -bounds.left;
        let offset_y = -bounds.top;
        OffsetRect(&mut bounds, offset_x, offset_y);
        let dc = GetWindowDC(hwnd);
        if dc.is_null() {
            return;
        }
        ExcludeClipRect(dc, client.left, client.top, client.right, client.bottom);
        let colors = palette();
        let edge = field_edge(hwnd, &colors);
        if rounded {
            let fill = if read_only(hwnd) {
                colors.read_only
            } else {
                WHITE
            };
            draw_rounded_surface(dc, &bounds, colors.paper, fill, edge);
        } else {
            let brush = solid_brush(dc, edge);
            for _ in 0..scale(1) {
                FrameRect(dc, &bounds, brush);
                InflateRect(&mut bounds, -1, -1);
            }
        }
        ReleaseDC(hwnd, dc);
    }
}

unsafe fn draw_rounded_surface(
    dc: HDC,
    bounds: &RECT,
    background: COLORREF,
    fill: COLORREF,
    edge: COLORREF,
) {
    unsafe {
        FillRect(dc, bounds, solid_brush(dc, background));
        let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        let pen = SelectObject(dc, GetStockObject(DC_PEN));
        SetDCBrushColor(dc, fill);
        SetDCPenColor(dc, edge);
        let corner = scale(11);
        RoundRect(
            dc,
            bounds.left,
            bounds.top,
            bounds.right,
            bounds.bottom,
            corner,
            corner,
        );
        SelectObject(dc, pen);
        SelectObject(dc, brush);
    }
}

fn paint_combo(hwnd: HWND, dc: HDC) {
    unsafe {
        let mut bounds = RECT::default();
        if dc.is_null() || GetClientRect(hwnd, &mut bounds) == 0 {
            return;
        }
        let open = SendMessageW(hwnd, CB_GETDROPPEDSTATE, 0, 0) != 0;
        let enabled = IsWindowEnabled(hwnd) != 0;
        let colors = palette();
        let ink = if enabled { colors.ink } else { colors.muted };
        let fill = if enabled { WHITE } else { colors.paper };
        draw_rounded_surface(
            dc,
            &bounds,
            colors.paper,
            fill,
            if open {
                colors.accent
            } else {
                field_edge(hwnd, &colors)
            },
        );

        let mut text = bounds;
        text.left += scale(10);
        text.right -= scale(29);
        let index = SendMessageW(hwnd, CB_GETCURSEL, 0, 0) as u32;
        draw_combo_text(hwnd, dc, index, &mut text, ink);

        let center_x = bounds.right - scale(15);
        let center_y = (bounds.top + bounds.bottom) / 2;
        let tip = scale(4);
        let rise = if open { -scale(2) } else { scale(2) };
        let points = [
            POINT {
                x: center_x - tip,
                y: center_y - rise,
            },
            POINT {
                x: center_x,
                y: center_y + rise,
            },
            POINT {
                x: center_x + tip,
                y: center_y - rise,
            },
        ];
        let pen = SelectObject(dc, GetStockObject(DC_PEN));
        SetDCPenColor(dc, colors.muted);
        Polyline(dc, points.as_ptr(), points.len() as i32);
        SelectObject(dc, pen);
    }
}

fn draw_combo_row(row: &DRAWITEMSTRUCT) {
    unsafe {
        let dc = row.hDC;
        let mut bounds = row.rcItem;
        let disabled = row.itemState & ODS_DISABLED != 0;
        let selected = row.itemState & ODS_SELECTED != 0;
        let closed = row.itemState & ODS_COMBOBOXEDIT != 0;
        let colors = palette();
        let foreground = if disabled {
            colors.muted
        } else if selected && !closed {
            colors.pressed
        } else {
            colors.ink
        };
        let fill = if selected && !closed {
            colors.selection
        } else {
            WHITE
        };
        FillRect(dc, &bounds, solid_brush(dc, fill));
        bounds.left += scale(9);
        bounds.right -= scale(7);
        draw_combo_text(row.hwndItem, dc, row.itemID, &mut bounds, foreground);
    }
}

fn draw_combo_text(hwnd: HWND, dc: HDC, index: u32, bounds: &mut RECT, ink: COLORREF) {
    if index == u32::MAX || bounds.right <= bounds.left {
        return;
    }
    unsafe {
        let length = SendMessageW(hwnd, CB_GETLBTEXTLEN, index as WPARAM, 0);
        if length <= 0 {
            return;
        }
        let mut short = [0u16; 96];
        let mut long;
        let text = if (length as usize) < short.len() {
            &mut short[..]
        } else {
            long = vec![0; length as usize + 1];
            &mut long
        };
        let count = SendMessageW(
            hwnd,
            CB_GETLBTEXT,
            index as WPARAM,
            text.as_mut_ptr() as LPARAM,
        );
        if count <= 0 {
            return;
        }
        draw_control_text(hwnd, dc, &text[..count as usize], bounds, ink, DT_LEFT);
    }
}

unsafe fn draw_control_text(
    hwnd: HWND,
    dc: HDC,
    text: &[u16],
    bounds: &mut RECT,
    ink: COLORREF,
    align: DRAW_TEXT_FORMAT,
) {
    if text.is_empty() || bounds.right <= bounds.left {
        return;
    }
    unsafe {
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
        let previous = if font.is_null() {
            null_mut()
        } else {
            SelectObject(dc, font)
        };
        let previous_color = SetTextColor(dc, ink);
        let previous_mode = SetBkMode(dc, TRANSPARENT as i32);
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32,
            bounds,
            align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SetTextColor(dc, previous_color);
        SetBkMode(dc, previous_mode);
        if !previous.is_null() {
            SelectObject(dc, previous);
        }
    }
}

pub fn get_text(hwnd: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let found = GetWindowTextW(hwnd, buffer.as_mut_ptr(), length + 1).max(0);
        String::from_utf16_lossy(&buffer[..found as usize])
    }
}

pub fn set_text(hwnd: HWND, text: &str) {
    unsafe {
        SetWindowTextW(hwnd, wide(text).as_ptr());
    }
}

pub fn set_code_text(hwnd: HWND, text: &str) {
    let buffer = windows_lines(text);
    unsafe {
        SetWindowTextW(hwnd, buffer.as_ptr());
    }
}

pub fn windows_lines(text: &str) -> Vec<u16> {
    let mut buffer = Vec::with_capacity(text.len() + 1);
    let mut previous = 0;
    for unit in text.encode_utf16() {
        if unit == 10 && previous != 13 {
            buffer.push(13);
        }
        buffer.push(unit);
        previous = unit;
    }
    buffer.push(0);
    buffer
}

pub fn uses_rich_edit() -> bool {
    with_theme(|theme| theme.rich_edit.get().copied().unwrap_or(false))
}

pub fn show(hwnd: HWND, yes: bool) {
    unsafe {
        ShowWindow(hwnd, if yes { SW_SHOWNA } else { SW_HIDE });
    }
}

pub fn combo_items(hwnd: HWND, items: &[&str], selected: usize) {
    unsafe {
        SendMessageW(hwnd, CB_RESETCONTENT, 0, 0);
        let mut widest = 0;
        for item in items {
            let label = wide(item);
            widest = widest.max(label.len().saturating_sub(1));
            SendMessageW(hwnd, CB_ADDSTRING, 0, label.as_ptr() as LPARAM);
        }
        SendMessageW(
            hwnd,
            CB_SETDROPPEDWIDTH,
            scale((widest as i32 * 15 + 35).max(98)) as WPARAM,
            0,
        );
        SendMessageW(hwnd, CB_SETCURSEL, selected, 0);
    }
}

pub fn combo_selection(hwnd: HWND) -> usize {
    unsafe { SendMessageW(hwnd, CB_GETCURSEL, 0, 0).max(0) as usize }
}

pub fn dropdown_is_open(hwnd: HWND) -> bool {
    unsafe {
        GetPropW(hwnd, KIND_PROPERTY) as usize == Kind::Combo as usize
            && SendMessageW(hwnd, CB_GETDROPPEDSTATE, 0, 0) != 0
    }
}

struct Clipboard;

impl Clipboard {
    fn open(hwnd: HWND) -> Option<Self> {
        unsafe { (OpenClipboard(hwnd) != 0).then_some(Self) }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

pub fn copy_text(hwnd: HWND, text: &str) -> bool {
    write_clipboard(hwnd, &wide(text))
}

fn write_clipboard(hwnd: HWND, units: &[u16]) -> bool {
    let Some(_clipboard) = Clipboard::open(hwnd) else {
        return false;
    };
    unsafe {
        let allocation = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units));
        if allocation.is_null() {
            return false;
        }
        let pointer = GlobalLock(allocation) as *mut u16;
        if pointer.is_null() {
            GlobalFree(allocation);
            return false;
        }
        copy_nonoverlapping(units.as_ptr(), pointer, units.len());
        GlobalUnlock(allocation);
        if EmptyClipboard() == 0 || SetClipboardData(CF_UNICODETEXT, allocation).is_null() {
            GlobalFree(allocation);
            return false;
        }
        true
    }
}

pub fn paste_text(hwnd: HWND) -> Option<String> {
    let _clipboard = Clipboard::open(hwnd)?;
    unsafe {
        let allocation = GetClipboardData(CF_UNICODETEXT);
        if allocation.is_null() {
            return None;
        }
        let len = GlobalSize(allocation) / size_of::<u16>();
        let pointer = GlobalLock(allocation) as *const u16;
        if pointer.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(pointer, len);
        let end = units.iter().position(|&unit| unit == 0).unwrap_or(len);
        let text = String::from_utf16_lossy(&units[..end]);
        GlobalUnlock(allocation);
        Some(text)
    }
}

pub fn copy_result(ui: Ui, result: &str) {
    if result.is_empty() {
        ui.status_error("请先生成或转换结果。");
    } else if write_clipboard(ui.hwnd(), &windows_lines(result)) {
        ui.status("已复制到剪贴板。");
    } else {
        ui.status_error("暂时无法访问剪贴板，请重试。");
    }
}
