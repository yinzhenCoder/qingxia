use crate::ui::{self, Kind, Ui, scale, set_text};
use chrono::{Datelike, Local};
use std::{
    ptr::null,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*, Graphics::Gdi::*, System::Diagnostics::Debug::MessageBeep,
        UI::WindowsAndMessaging::*,
    },
    w,
};

const MINUTES: [u64; 6] = [1, 5, 10, 15, 25, 30];
const START: u16 = 701;
const RESET: u16 = 702;
const SOUND: u16 = 703;
const APPLY: u16 = 704;
const CANCEL: u16 = 705;
const PRESET: u16 = 710;

struct Timer {
    total: Duration,
    left: Duration,
    started: Option<Instant>,
}
impl Timer {
    fn new(seconds: u64) -> Self {
        let total = Duration::from_secs(seconds);
        Self {
            total,
            left: total,
            started: None,
        }
    }
    fn tick(&mut self, now: Instant) -> bool {
        if let Some(start) = self.started {
            self.left = self.left.saturating_sub(now.duration_since(start));
            self.started = (!self.left.is_zero()).then_some(now);
            return self.left.is_zero();
        }
        false
    }
    fn toggle(&mut self, now: Instant) {
        if self.started.is_some() {
            self.tick(now);
            self.started = None
        } else {
            if self.left.is_zero() {
                self.left = self.total
            }
            self.started = Some(now)
        }
    }
    fn seconds(&self) -> u64 {
        self.left.as_nanos().div_ceil(1_000_000_000) as u64
    }
    fn state(&self) -> &'static str {
        if self.started.is_some() {
            "计时中"
        } else if self.left.is_zero() {
            "时间到"
        } else if self.left == self.total {
            "待开始"
        } else {
            "已暂停"
        }
    }
}
fn digits(s: u64) -> String {
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
fn parse_time(s: &str) -> Option<u64> {
    let mut fields = s.trim().split(':');
    let mut next = || fields.next()?.parse::<u64>().ok();
    let (h, m, s) = (next()?, next()?, next()?);
    if fields.next().is_some() || h > 99 || m > 59 || s > 59 {
        return None;
    }
    let total = h * 3600 + m * 60 + s;
    (total > 0).then_some(total)
}

pub struct Clock {
    ui: Ui,
    nav: HWND,
    timer: Timer,
    sound: bool,
    editing: bool,
    toggle: HWND,
    reset: HWND,
    audio: HWND,
    presets: [HWND; 7],
    edit: [HWND; 4],
    last: i64,
}
impl Clock {
    pub fn new(hwnd: HWND, nav: HWND) -> Self {
        let ui = Ui::new(hwnd);
        let mut page = Self {
            ui,
            nav,
            timer: Timer::new(1500),
            sound: true,
            editing: false,
            last: 0,
            toggle: ui.make(Kind::Primary, "开始倒计时", START),
            reset: ui.make(Kind::Button, "重置", RESET),
            audio: ui.make(Kind::Button, "提示音开", SOUND),
            presets: std::array::from_fn(|i| {
                ui.make(
                    Kind::Button,
                    &MINUTES
                        .get(i)
                        .map(|m| format!("{m} 分钟"))
                        .unwrap_or_else(|| "自定义".into()),
                    PRESET + i as u16,
                )
            }),
            edit: [
                ui.make(Kind::Label, "时:分:秒", 0),
                ui.make(Kind::Input, "", 720),
                ui.make(Kind::Primary, "确定", APPLY),
                ui.make(Kind::Button, "取消", CANCEL),
            ],
        };
        page.editing(false);
        page.refresh();
        unsafe {
            SetTimer(hwnd, 1, 200, None);
        }
        page
    }
    pub fn layout(&self, w: i32, h: i32) {
        let mid = w / 2;
        self.ui.place(self.audio, w - 126, 9, 100, 30);
        for (i, &b) in self.presets.iter().enumerate() {
            self.ui.place(b, mid - 277 + i as i32 * 80, h - 132, 74, 34)
        }
        for (b, x, width) in [
            (self.edit[0], -214, 76),
            (self.edit[1], -138, 150),
            (self.edit[2], 24, 86),
            (self.edit[3], 120, 86),
        ] {
            self.ui.place(b, mid + x, h - 132, width, 34);
        }
        self.ui.place(self.toggle, mid - 139, h - 76, 168, 42);
        self.ui.place(self.reset, mid + 41, h - 76, 98, 42);
        self.invalidate();
    }
    fn invalidate(&self) {
        unsafe {
            InvalidateRect(self.ui.hwnd(), null(), 0);
        }
    }
    fn editing(&mut self, yes: bool) {
        self.editing = yes;
        for b in self.presets {
            ui::show(b, !yes)
        }
        for b in self.edit {
            ui::show(b, yes)
        }
        if yes {
            set_text(self.edit[1], &digits(self.timer.total.as_secs()));
            unsafe {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(self.edit[1]);
            }
        }
    }
    fn badge(&self) {
        let title = crate::tool_name(crate::CLOCK);
        let label = match self.timer.state() {
            "待开始" => title.to_owned(),
            "时间到" => format!("{title}\n时间到"),
            _ => format!("{title}\n{}", digits(self.timer.seconds())),
        };
        set_text(self.nav, &label);
        unsafe {
            InvalidateRect(self.nav, null(), 0);
        }
    }
    fn refresh(&self) {
        set_text(
            self.toggle,
            match self.timer.state() {
                _ if self.editing => "开始倒计时",
                "计时中" => "暂停",
                "已暂停" => "继续",
                "时间到" => "重新开始",
                _ => "开始倒计时",
            },
        );
        for (i, &b) in self.presets.iter().enumerate() {
            ui::set_selected(
                b,
                MINUTES
                    .iter()
                    .position(|m| m * 60 == self.timer.total.as_secs())
                    .unwrap_or(6)
                    == i,
            );
        }
        self.badge();
        self.invalidate();
    }
    fn replace(&mut self, s: u64) {
        if self.timer.started.is_some()
            && unsafe {
                MessageBoxW(
                    self.ui.hwnd(),
                    w!("结束当前倒计时并重新设置？"),
                    w!("轻匣"),
                    MB_YESNO | MB_ICONQUESTION,
                )
            } != IDYES
        {
            return;
        }
        self.timer = Timer::new(s);
        self.editing(false);
        self.ui.status("就绪");
    }
    pub fn command(&mut self, id: u16, code: u16) {
        if code != 0 {
            return;
        }
        match id {
            START => {
                if self.editing {
                    self.command(APPLY, 0);
                    if self.editing {
                        return;
                    }
                }
                self.timer.toggle(Instant::now())
            }
            RESET => {
                self.timer = Timer::new(self.timer.total.as_secs());
                self.editing(false)
            }
            SOUND => {
                self.sound = !self.sound;
                set_text(
                    self.audio,
                    if self.sound {
                        "提示音开"
                    } else {
                        "提示音关"
                    },
                )
            }
            APPLY => {
                if let Some(s) = parse_time(&ui::get_text(self.edit[1])) {
                    self.replace(s)
                } else {
                    self.ui
                        .status_error("请输入 00:00:01 至 99:59:59 之间的时长，例如 00:02:30。")
                }
            }
            CANCEL => {
                self.editing(false);
                self.ui.status("就绪");
            }
            _ if id == PRESET + 6 => self.editing(true),
            _ if (PRESET..PRESET + 6).contains(&id) => {
                self.replace(MINUTES[(id - PRESET) as usize] * 60)
            }
            _ => return,
        }
        self.refresh();
    }
    pub fn message(&mut self, msg: u32) -> Option<LRESULT> {
        match msg {
            WM_TIMER => {
                let prev = self.timer.seconds();
                let now = Local::now().timestamp();
                if self.timer.tick(Instant::now()) {
                    self.refresh();
                    unsafe {
                        if self.sound {
                            MessageBeep(MB_ICONINFORMATION);
                        }
                        FlashWindow(GetAncestor(self.ui.hwnd(), GA_ROOT), 0);
                    }
                } else if self.timer.seconds() != prev {
                    self.badge();
                    self.invalidate();
                }
                if now != self.last {
                    self.last = now;
                    if unsafe { IsWindowVisible(self.ui.hwnd()) } != 0 {
                        self.invalidate()
                    }
                }
            }
            WM_PAINT => self.paint(),
            _ => return None,
        }
        Some(0)
    }
    fn paint(&self) {
        unsafe {
            let hwnd = self.ui.hwnd();
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r);
            let mem = CreateCompatibleDC(dc);
            let bitmap = CreateCompatibleBitmap(dc, r.right, r.bottom);
            let old = SelectObject(mem, bitmap);
            FillRect(mem, &r, ui::paper_brush(mem));
            self.draw(mem);
            BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bitmap);
            DeleteDC(mem);
            EndPaint(hwnd, &ps);
        }
    }
    fn draw(&self, dc: HDC) {
        let (w, h) = self.ui.client_size();
        let (r, g, b) = ui::accent_rgb();
        let accent = u32::from_le_bytes([r, g, b, 0]);
        let tint = |n| ui::mix(0xffffff, accent, n);
        let ink = 0x322e19;
        let mid = w / 2;
        let bottom = (h / 3 + 28).min(290);
        let now = Local::now();
        unsafe {
            SelectObject(dc, GetStockObject(NULL_PEN));
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SetBkMode(dc, TRANSPARENT as i32);
            let surface = |x, y, right, lower, rad, color| {
                SetDCBrushColor(dc, color);
                RoundRect(
                    dc,
                    scale(x),
                    scale(y),
                    scale(right),
                    scale(lower),
                    scale(rad),
                    scale(rad),
                );
            };
            let text = |x, y, right, size, bold: bool, center: bool, label: &str, color| {
                let font = CreateFontW(
                    -scale(size),
                    0,
                    0,
                    0,
                    if bold { 600 } else { 400 },
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    if label.is_ascii() {
                        w!("Segoe UI")
                    } else {
                        w!("Microsoft YaHei UI")
                    },
                );
                let old = SelectObject(dc, font);
                SetTextColor(dc, color);
                let mut rect = RECT {
                    left: scale(x),
                    top: scale(y - size),
                    right: scale(right),
                    bottom: scale(y + size),
                };
                DrawTextW(
                    dc,
                    ui::wide(label).as_ptr(),
                    -1,
                    &mut rect,
                    DT_SINGLELINE | DT_VCENTER | if center { DT_CENTER } else { DT_LEFT },
                );
                SelectObject(dc, old);
                DeleteObject(font);
            };
            text(26, 24, w, 20, true, false, "时钟与倒计时", ink);
            surface(24, 53, w - 24, bottom, 28, tint(10));
            let save = SaveDC(dc);
            let clip = CreateRoundRectRgn(
                scale(24),
                scale(53),
                scale(w - 24),
                scale(bottom),
                scale(28),
                scale(28),
            );
            SelectClipRgn(dc, clip);
            DeleteObject(clip);
            let sun = w * 3 / 4;
            let cy = (bottom + 53) / 2 - 14;
            SetDCBrushColor(dc, 0xd4f6ff);
            Ellipse(
                dc,
                scale(sun - 34),
                scale(cy - 34),
                scale(sun + 34),
                scale(cy + 34),
            );
            for layer in 0..4 {
                let mut pts = Vec::new();
                for i in 0..=100 {
                    let t = i as f64 / 100.;
                    let x = mid - 70 + (mid + 70) * i / 100;
                    let y = bottom + layer * 20
                        - ((t.sqrt() * 105.) + 16. * (t * 8. + layer as f64 * 1.6).sin()) as i32;
                    pts.push(POINT {
                        x: scale(x),
                        y: scale(y),
                    });
                }
                pts.extend([
                    POINT {
                        x: scale(w),
                        y: scale(bottom + 5),
                    },
                    POINT {
                        x: scale(mid - 70),
                        y: scale(bottom + 5),
                    },
                ]);
                SetDCBrushColor(dc, tint(28 + layer as u32 * 20));
                Polygon(dc, pts.as_ptr(), pts.len() as i32);
            }
            RestoreDC(dc, save);
            let center = (bottom + 53) / 2;
            text(52, center - 50, w, 15, false, false, "当前时间", ink);
            text(
                50,
                center - 2,
                w,
                50,
                true,
                false,
                &now.format("%H:%M:%S").to_string(),
                ink,
            );
            let day = ["一", "二", "三", "四", "五", "六", "日"]
                [now.weekday().num_days_from_monday() as usize];
            text(
                52,
                center + 46,
                w,
                14,
                false,
                false,
                &format!("{}  星期{day}", now.format("%Y年%m月%d日")),
                ink,
            );
            surface(24, bottom + 18, w - 24, h - 12, 26, ui::workspace_rule());
            surface(25, bottom + 19, w - 25, h - 13, 26, 0xffffff);
            text(48, bottom + 48, w, 17, true, false, "倒计时", ink);
            text(
                w - 106,
                bottom + 48,
                w - 36,
                15,
                false,
                true,
                self.timer.state(),
                accent,
            );
            text(
                24,
                (bottom + 65 + h - 164) / 2,
                w - 24,
                ((h - bottom - 235) * 3 / 4).clamp(52, 94),
                true,
                true,
                &digits(self.timer.seconds()),
                ink,
            );
            let half = (mid - 72).min(300);
            surface(mid - half, h - 166, mid + half, h - 159, 7, tint(12));
            let len = (2. * half as f64 * self.timer.left.as_secs_f64()
                / self.timer.total.as_secs_f64())
            .ceil() as i32;
            if len > 0 {
                surface(mid - half, h - 166, mid - half + len, h - 159, 7, accent);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_resume_and_finish_once() {
        let mut t = Timer::new(2);
        let now = Instant::now();
        t.toggle(now);
        t.toggle(now + Duration::from_millis(750));
        assert_eq!(t.seconds(), 2);
        t.toggle(now + Duration::from_secs(60));
        assert!(!t.tick(now + Duration::from_millis(61249)));
        assert!(t.tick(now + Duration::from_millis(61250)));
        assert!(!t.tick(now + Duration::from_secs(100)));
        t.toggle(now + Duration::from_secs(101));
        assert_eq!(t.seconds(), 2);
    }
    #[test]
    fn valid_custom_duration() {
        assert_eq!(parse_time("99:59:59"), Some(359999));
        for s in [
            "00:00:00",
            "00:60:00",
            "100:00:00",
            "1:1:60",
            "::",
            "1:2:3:4",
        ] {
            assert_eq!(parse_time(s), None);
        }
    }
}
