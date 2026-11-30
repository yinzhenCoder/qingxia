use std::cell::Cell;
use std::mem::size_of;
use std::ptr::{from_mut, null, null_mut};
use std::slice;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TME_CANCEL, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_RETURN, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

pub const OPEN_TOOLBOX: u32 = WM_APP + 41;
pub const DISABLE_BALL: u32 = WM_APP + 42;
pub const EXIT_TOOLBOX: u32 = WM_APP + 43;

const CLASS: *const u16 = w!("OfflineToolbox.FloatingBall");
const BALL_SIDE: i32 = 56;
const HANDLE_WIDTH: i32 = 10;
const HANDLE_HEIGHT: i32 = 46;

pub struct FloatingBall {
    hwnd: HWND,
    // The window procedure borrows this allocation until DestroyWindow returns.
    state: Box<State>,
}

struct State {
    root: HWND,
    threshold: i32,
    handle: SIZE,
    ball: SIZE,
    docking: Cell<bool>,
    shape: Cell<Shape>,
    drag: Cell<Option<Drag>>,
    released_at: Cell<Option<POINT>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Handle(Edge),
    Peek(Edge, i32),
    Ball,
}

#[derive(Clone, Copy)]
struct Drag {
    start: POINT,
    last: POINT,
    moved: bool,
}

impl FloatingBall {
    pub fn new(root: HWND) -> Option<Self> {
        let instance = unsafe { GetModuleHandleW(null()) };
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(ball_proc),
            hInstance: instance,
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_HAND) },
            lpszClassName: CLASS,
            ..Default::default()
        };
        if unsafe { RegisterClassExW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS }
        {
            return None;
        }

        let area = work_area(unsafe { MonitorFromWindow(root, MONITOR_DEFAULTTONEAREST) })?;
        let side = crate::ui::scale(BALL_SIDE);
        let handle = SIZE {
            cx: crate::ui::scale(HANDLE_WIDTH),
            cy: crate::ui::scale(HANDLE_HEIGHT),
        };
        let initial = POINT {
            x: area.right,
            y: area.bottom - crate::ui::scale(119),
        };
        let (edge, bounds) = dock_bounds(initial, area, handle);
        let shape = Shape::Handle(edge);
        let mut state = Box::new(State {
            root,
            threshold: crate::ui::scale(4),
            handle,
            ball: SIZE { cx: side, cy: side },
            docking: Cell::new(true),
            shape: Cell::new(shape),
            drag: Cell::new(None),
            released_at: Cell::new(None),
        });
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
                CLASS,
                w!("轻匣悬浮条"),
                WS_POPUP,
                bounds.left,
                bounds.top,
                handle.cx,
                handle.cy,
                null_mut(),
                null_mut(),
                instance,
                from_mut(state.as_mut()).cast(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        let ball = Self { hwnd, state };
        draw_surface(hwnd, &ball.state, shape, bounds).then_some(ball)
    }

    pub fn show(&self) {
        settle(self.hwnd, &self.state, None);
        unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
    }

    pub fn hide(&self) {
        self.cancel_interaction();
        unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    pub fn set_docking(&self, enabled: bool) {
        if self.state.docking.replace(enabled) != enabled {
            self.cancel_interaction();
            settle(self.hwnd, &self.state, None);
        }
    }

    pub fn refresh_theme(&self) {
        if let Some(bounds) = window_position(self.hwnd) {
            draw_surface(self.hwnd, &self.state, self.state.shape.get(), bounds);
        }
    }

    fn cancel_interaction(&self) {
        self.state.released_at.set(None);
        self.state.drag.set(None);
        track_leave(self.hwnd, false);
        unsafe {
            if GetCapture() == self.hwnd {
                ReleaseCapture();
            }
        }
    }
}

impl Drop for FloatingBall {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn ball_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        let Some(state) = pointer.as_ref() else {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        };
        match message {
            WM_LBUTTONDOWN => {
                let start = point_from_message(GetMessagePos() as LPARAM);
                SetCapture(hwnd);
                if GetCapture() == hwnd {
                    state.drag.set(Some(Drag {
                        start,
                        last: start,
                        moved: false,
                    }));
                }
                0
            }
            WM_MOUSEMOVE => {
                if let Some(drag) = state.drag.get() {
                    move_drag(
                        hwnd,
                        state,
                        drag,
                        point_from_message(GetMessagePos() as LPARAM),
                    );
                } else if let Shape::Handle(edge) = state.shape.get()
                    && state.docking.get()
                {
                    let pointer = point_from_message(GetMessagePos() as LPARAM);
                    if !state
                        .released_at
                        .get()
                        .is_some_and(|released| released.x == pointer.x && released.y == pointer.y)
                    {
                        state.released_at.set(None);
                        reveal(hwnd, state, edge);
                    }
                }
                0
            }
            WM_MOUSELEAVE => {
                if state.drag.get().is_none() && matches!(state.shape.get(), Shape::Peek(..)) {
                    settle(hwnd, state, None);
                }
                0
            }
            WM_LBUTTONUP => {
                if let Some(drag) = state.drag.get() {
                    let pointer = point_from_message(GetMessagePos() as LPARAM);
                    let moved = crossed_threshold(drag, pointer, state.threshold);
                    state.drag.set(None);
                    ReleaseCapture();
                    if moved {
                        state.released_at.set(Some(pointer));
                        settle(hwnd, state, Some(pointer));
                    } else {
                        PostMessageW(state.root, OPEN_TOOLBOX, 0, 0);
                    }
                }
                0
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                let drag = state.drag.take();
                if message == WM_CANCELMODE && GetCapture() == hwnd {
                    ReleaseCapture();
                }
                if let Some(drag) = drag
                    && (drag.moved || matches!(state.shape.get(), Shape::Peek(..)))
                {
                    state.released_at.set(Some(drag.last));
                    settle(hwnd, state, None);
                }
                0
            }
            WM_CONTEXTMENU => {
                if state.drag.get().is_none() {
                    let point = if lparam == -1 {
                        window_position(hwnd).map(|bounds| POINT {
                            x: rect_center(bounds).x,
                            y: bounds.bottom,
                        })
                    } else {
                        Some(point_from_message(lparam))
                    };
                    if let Some(point) = point {
                        show_menu(hwnd, state.root, point);
                    }
                }
                0
            }
            WM_KEYUP if wparam == VK_RETURN as WPARAM || wparam == VK_SPACE as WPARAM => {
                PostMessageW(state.root, OPEN_TOOLBOX, 0, 0);
                0
            }
            WM_CLOSE => {
                PostMessageW(state.root, OPEN_TOOLBOX, 0, 0);
                0
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE if state.drag.get().is_none() => {
                settle(hwnd, state, None);
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn show_menu(hwnd: HWND, root: HWND, position: POINT) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, OPEN_TOOLBOX as usize, w!("打开轻匣"));
        AppendMenuW(menu, MF_STRING, DISABLE_BALL as usize, w!("关闭悬浮球"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, EXIT_TOOLBOX as usize, w!("退出轻匣"));
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD,
            position.x,
            position.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if selected != 0 {
            PostMessageW(root, selected as u32, 0, 0);
        }
    }
}

fn crossed_threshold(drag: Drag, pointer: POINT, threshold: i32) -> bool {
    drag.moved
        || (pointer.x - drag.start.x)
            .abs()
            .max((pointer.y - drag.start.y).abs())
            >= threshold
}

fn move_drag(hwnd: HWND, state: &State, mut drag: Drag, pointer: POINT) {
    if (pointer.x != drag.last.x || pointer.y != drag.last.y)
        && crossed_threshold(drag, pointer, state.threshold)
    {
        if !drag.moved && matches!(state.shape.get(), Shape::Peek(..)) {
            track_leave(hwnd, false);
        }
        drag.last = pointer;
        drag.moved = true;
        state.drag.set(Some(drag));
        let left = pointer.x - state.ball.cx / 2;
        let top = pointer.y - state.ball.cy / 2;
        present(
            hwnd,
            state,
            Shape::Ball,
            RECT {
                left,
                top,
                right: left + state.ball.cx,
                bottom: top + state.ball.cy,
            },
        );
    }
}

fn track_leave(hwnd: HWND, enabled: bool) -> bool {
    let mut request = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: if enabled {
            TME_LEAVE
        } else {
            TME_LEAVE | TME_CANCEL
        },
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe { TrackMouseEvent(&mut request) != 0 }
}

fn point_from_message(position: LPARAM) -> POINT {
    POINT {
        x: i32::from(position as i16),
        y: i32::from((position >> 16) as i16),
    }
}

fn window_position(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some(rect)
}

fn work_area(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info.rcWork)
}

fn rect_center(rect: RECT) -> POINT {
    POINT {
        x: rect.left + (rect.right - rect.left) / 2,
        y: rect.top + (rect.bottom - rect.top) / 2,
    }
}

fn work_area_at(anchor: POINT) -> Option<RECT> {
    work_area(unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) })
}

fn settle(hwnd: HWND, state: &State, pointer: Option<POINT>) {
    let shape = state.shape.get();
    let Some(anchor) = pointer.or_else(|| {
        let bounds = window_position(hwnd)?;
        Some(if let Shape::Peek(edge, top) = shape {
            rect_center(peek_handle_bounds(bounds, state.handle, edge, top))
        } else {
            rect_center(bounds)
        })
    }) else {
        return;
    };
    let Some(area) = work_area_at(anchor) else {
        return;
    };
    if matches!(shape, Shape::Peek(..)) {
        track_leave(hwnd, false);
    }
    if state.docking.get() {
        let (edge, bounds) = dock_bounds(anchor, area, state.handle);
        present(hwnd, state, Shape::Handle(edge), bounds);
    } else {
        present(
            hwnd,
            state,
            Shape::Ball,
            free_bounds(anchor, area, state.ball),
        );
    }
}

fn reveal(hwnd: HWND, state: &State, edge: Edge) {
    let Some(handle) = window_position(hwnd) else {
        return;
    };
    let Some(area) = work_area_at(rect_center(handle)) else {
        return;
    };
    if track_leave(hwnd, true) {
        let bounds = peek_bounds(handle, area, state.ball, edge);
        present(
            hwnd,
            state,
            Shape::Peek(edge, handle.top - bounds.top),
            bounds,
        );
        if matches!(state.shape.get(), Shape::Handle(_)) {
            track_leave(hwnd, false);
        }
    }
}

fn free_bounds(anchor: POINT, area: RECT, size: SIZE) -> RECT {
    let left = fit_axis(anchor.x, area.left, area.right, size.cx);
    let top = fit_axis(anchor.y, area.top, area.bottom, size.cy);
    RECT {
        left,
        top,
        right: left + size.cx,
        bottom: top + size.cy,
    }
}

fn fit_axis(center: i32, min: i32, max: i32, size: i32) -> i32 {
    (center - size / 2).clamp(min, (max - size).max(min))
}

fn dock_bounds(anchor: POINT, area: RECT, size: SIZE) -> (Edge, RECT) {
    let (edge, left) = if anchor.x < rect_center(area).x {
        (Edge::Left, area.left)
    } else {
        (Edge::Right, (area.right - size.cx).max(area.left))
    };
    let top = fit_axis(anchor.y, area.top, area.bottom, size.cy);
    (
        edge,
        RECT {
            left,
            top,
            right: left + size.cx,
            bottom: top + size.cy,
        },
    )
}

fn peek_bounds(handle: RECT, area: RECT, ball: SIZE, edge: Edge) -> RECT {
    let width = ball.cx + (handle.right - handle.left) / 2;
    let left = match edge {
        Edge::Left => handle.left,
        Edge::Right => handle.right - width,
    };
    let top = fit_axis(rect_center(handle).y, area.top, area.bottom, ball.cy);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + ball.cy,
    }
}

fn peek_handle_bounds(peek: RECT, handle: SIZE, edge: Edge, offset: i32) -> RECT {
    let left = match edge {
        Edge::Left => peek.left,
        Edge::Right => peek.right - handle.cx,
    };
    let top = peek.top + offset;
    RECT {
        left,
        top,
        right: left + handle.cx,
        bottom: top + handle.cy,
    }
}

fn present(hwnd: HWND, state: &State, shape: Shape, bounds: RECT) {
    if shape == state.shape.get() {
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                bounds.left,
                bounds.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    } else if draw_surface(hwnd, state, shape, bounds) {
        state.shape.set(shape);
    }
}

fn draw_surface(hwnd: HWND, state: &State, shape: Shape, bounds: RECT) -> bool {
    let size = SIZE {
        cx: bounds.right - bounds.left,
        cy: bounds.bottom - bounds.top,
    };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.cx,
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return false;
        }
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            DeleteDC(dc);
            return false;
        }
        let previous = SelectObject(dc, bitmap);
        let pixels = bits.cast::<u32>();
        let length = (size.cx * size.cy) as usize;
        pixels.write_bytes(0, length);
        let buffer = slice::from_raw_parts_mut(pixels, length);
        let accent = crate::ui::accent_rgb();
        let stride = size.cx as usize;
        match shape {
            Shape::Handle(edge) => {
                paint_handle(buffer, stride, POINT::default(), size, edge, accent)
            }
            Shape::Ball => paint_ball(buffer, stride, 0, stride, accent),
            Shape::Peek(edge, top) => {
                let (handle_x, ball_x) = match edge {
                    Edge::Left => (0, size.cx - state.ball.cx),
                    Edge::Right => (size.cx - state.handle.cx, 0),
                };
                paint_handle(
                    buffer,
                    stride,
                    POINT {
                        x: handle_x,
                        y: top,
                    },
                    state.handle,
                    edge,
                    accent,
                );
                paint_ball(
                    buffer,
                    stride,
                    ball_x as usize,
                    state.ball.cx as usize,
                    accent,
                );
            }
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let updated = UpdateLayeredWindow(
            hwnd,
            null_mut(),
            &POINT {
                x: bounds.left,
                y: bounds.top,
            },
            &size,
            dc,
            &POINT { x: 0, y: 0 },
            0,
            &blend,
            ULW_ALPHA,
        ) != 0;
        SelectObject(dc, previous);
        DeleteObject(bitmap);
        DeleteDC(dc);
        updated
    }
}

// Each pixel is generated once. The compositor retains the bitmap while the
// cursor moves the window, including the antialiased transparent edge.
fn paint_ball(buffer: &mut [u32], stride: usize, offset: usize, side: usize, accent: (u8, u8, u8)) {
    let scale = side as f32 / BALL_SIDE as f32;
    let center = side as f32 / 2.0;
    for (row, pixels) in buffer.chunks_exact_mut(stride).enumerate() {
        let y = row as f32 + 0.5 - center;
        for (column, pixel) in pixels[offset..offset + side].iter_mut().enumerate() {
            let x = column as f32 + 0.5 - center;
            let foreground = ball_pixel(x, y, scale, accent);
            *pixel = over(foreground, *pixel);
        }
    }
}

fn ball_pixel(x: f32, y: f32, scale: f32, accent: (u8, u8, u8)) -> u32 {
    let distance = x.hypot(y);
    if distance > 24.0 * scale {
        let shadow = ((27.0 * scale - x.hypot(y - scale)) / (4.0 * scale)).clamp(0.0, 1.0);
        return premultiplied(20.0, 34.0, 48.0, shadow * 0.19);
    }
    let radius = 2.6 * scale;
    let box_x = x.abs() - 12.0 * scale + radius;
    let box_y = (y - scale).abs() - 9.6 * scale + radius;
    let box_distance = box_x.max(0.0).hypot(box_y.max(0.0)) + box_x.max(box_y).min(0.0) - radius;
    let outline = (scale + 0.5 - box_distance.abs()).clamp(0.0, 1.0);
    let lid = (0.8 * scale + 0.5 - (y + 2.0 * scale).abs()).clamp(0.0, 1.0)
        * (12.0 * scale + 0.5 - x.abs()).clamp(0.0, 1.0);
    let pull_distance = (x.abs() - 3.3 * scale).max(0.0).hypot(y - 2.9 * scale);
    let pull = (scale + 0.5 - pull_distance).clamp(0.0, 1.0);
    let lightness = outline.max(lid).max(pull * 0.74);
    let tint = ((24.0 * scale - y) / (48.0 * scale)).clamp(0.0, 1.0) * 0.08;
    let lift = lightness + (1.0 - lightness) * tint;
    let fill = (24.0 * scale - distance).clamp(0.0, 1.0);
    premultiplied(
        brighten(accent.0, lift),
        brighten(accent.1, lift),
        brighten(accent.2, lift),
        fill.max(0.19),
    )
}

fn paint_handle(
    buffer: &mut [u32],
    stride: usize,
    position: POINT,
    size: SIZE,
    edge: Edge,
    accent: (u8, u8, u8),
) {
    let handle_width = size.cx as usize;
    let width = size.cx as f32;
    let height = size.cy as f32;
    let scale = height / HANDLE_HEIGHT as f32;
    let radius = 4.0 * scale;
    let left = position.x as usize;
    let rows = buffer
        .chunks_exact_mut(stride)
        .skip(position.y as usize)
        .take(size.cy as usize);
    for (row, pixels) in rows.enumerate() {
        let y = (row as f32 + 0.5 - height / 2.0).abs();
        for (column, pixel) in pixels[left..left + handle_width].iter_mut().enumerate() {
            let offset = column as f32 + 0.5;
            let x = if edge == Edge::Left {
                offset
            } else {
                width - offset
            };
            let distance = (x - (width - radius))
                .max(0.0)
                .hypot((y - (height / 2.0 - radius)).max(0.0));
            let alpha = (radius + 0.5 - distance).clamp(0.0, 1.0);
            let highlight = (x / width).powi(2) * 0.14;
            *pixel = premultiplied(
                brighten(accent.0, highlight),
                brighten(accent.1, highlight),
                brighten(accent.2, highlight),
                alpha,
            );
        }
    }
}

fn brighten(channel: u8, amount: f32) -> f32 {
    f32::from(channel) + (255.0 - f32::from(channel)) * amount
}

// Source-over for the overlapping antialiased edges of the strip and the ball.
fn over(foreground: u32, background: u32) -> u32 {
    if foreground >> 24 == 255 || background == 0 {
        return foreground;
    }
    let remainder = 255 - (foreground >> 24);
    let channel = |shift: u32| {
        let front = (foreground >> shift) & 255;
        let back = (background >> shift) & 255;
        (front + (back * remainder + 127) / 255) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

fn premultiplied(red: f32, green: f32, blue: f32, alpha: f32) -> u32 {
    ((alpha * 255.0).round() as u32) << 24
        | ((alpha * red).round() as u32) << 16
        | ((alpha * green).round() as u32) << 8
        | (alpha * blue).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docking_uses_the_selected_monitor_work_area() {
        let area = RECT {
            left: -1280,
            top: -160,
            right: -40,
            bottom: 800,
        };
        let size = SIZE {
            cx: HANDLE_WIDTH,
            cy: HANDLE_HEIGHT,
        };
        let (left_edge, left) = dock_bounds(POINT { x: -1100, y: -220 }, area, size);
        let (right_edge, right) = dock_bounds(POINT { x: -145, y: 803 }, area, size);
        assert!(left_edge == Edge::Left);
        assert!(right_edge == Edge::Right);
        assert_eq!(
            (left.left, left.top, left.right, left.bottom),
            (-1280, -160, -1270, -114)
        );
        assert_eq!(
            (right.left, right.top, right.right, right.bottom),
            (-50, 754, -40, 800)
        );

        let (_, centered) = dock_bounds(POINT { x: -640, y: 241 }, area, size);
        assert_eq!(rect_center(centered).y, 241);
    }

    #[test]
    fn movement_within_click_threshold_never_toggles_the_ball() {
        let start = POINT { x: -5, y: 35 };
        let drag = Drag {
            start,
            last: start,
            moved: false,
        };
        assert!(!crossed_threshold(drag, POINT { x: -2, y: 32 }, 4));
        assert!(crossed_threshold(drag, POINT { x: -2, y: 31 }, 4));
        assert!(crossed_threshold(
            Drag {
                moved: true,
                ..drag
            },
            drag.start,
            4
        ));
    }

    #[test]
    fn reveal_keeps_the_original_strip_and_opens_inward() {
        let area = RECT {
            left: -1280,
            top: -160,
            right: -40,
            bottom: 800,
        };
        let handle_size = SIZE {
            cx: HANDLE_WIDTH,
            cy: HANDLE_HEIGHT,
        };
        let ball_size = SIZE {
            cx: BALL_SIDE,
            cy: BALL_SIDE,
        };

        for anchor in [POINT { x: -1280, y: -160 }, POINT { x: -41, y: 800 }] {
            let (edge, bar) = dock_bounds(anchor, area, handle_size);
            let peek = peek_bounds(bar, area, ball_size, edge);
            let restored = peek_handle_bounds(peek, handle_size, edge, bar.top - peek.top);
            assert_eq!((restored.left, restored.top), (bar.left, bar.top));
            assert!(peek.left >= area.left && peek.right <= area.right);
            assert!(peek.top <= bar.top && peek.bottom >= bar.bottom);
            assert!(peek.top >= area.top && peek.bottom <= area.bottom);
        }
    }

    #[test]
    fn free_release_preserves_interior_point_and_clamps_to_work_area() {
        let area = RECT {
            left: -1280,
            top: -160,
            right: -40,
            bottom: 800,
        };
        let size = SIZE {
            cx: BALL_SIDE,
            cy: BALL_SIDE,
        };
        let centered = free_bounds(POINT { x: -350, y: 600 }, area, size);
        let center = rect_center(centered);
        assert_eq!((center.x, center.y), (-350, 600));
        let clamped = free_bounds(POINT { x: -1280, y: 810 }, area, size);
        assert_eq!((clamped.left, clamped.bottom), (-1280, 800));
    }

    #[test]
    fn revealed_strip_and_ball_share_a_continuous_hit_area() {
        let size = SIZE {
            cx: HANDLE_WIDTH,
            cy: HANDLE_HEIGHT,
        };
        let stride = (BALL_SIDE + HANDLE_WIDTH / 2) as usize;
        let mut pixels = vec![0; stride * BALL_SIDE as usize];
        let accent = (12, 101, 94);
        paint_handle(
            &mut pixels,
            stride,
            POINT {
                x: 0,
                y: (BALL_SIDE - HANDLE_HEIGHT) / 2,
            },
            size,
            Edge::Left,
            accent,
        );
        paint_ball(
            &mut pixels,
            stride,
            (HANDLE_WIDTH / 2) as usize,
            BALL_SIDE as usize,
            accent,
        );
        let center_row = stride * (BALL_SIDE / 2) as usize;
        assert!(
            pixels[center_row..center_row + stride / 2]
                .iter()
                .all(|pixel| pixel >> 24 != 0)
        );
    }
}
