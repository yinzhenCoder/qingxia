use chrono::{Local, NaiveDate, NaiveDateTime};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{BN_CLICKED, CBN_SELCHANGE, EN_CHANGE};

use crate::ui::{self, Kind, Ui};

const UNITS: [(&str, i64); 6] = [
    ("年", 365 * 86_400_000),
    ("月", 30 * 86_400_000),
    ("日", 86_400_000),
    ("小时", 3_600_000),
    ("分钟", 60_000),
    ("秒", 1_000),
];
const START: u16 = 601;
const END: u16 = 602;
const START_NOW: u16 = 603;
const END_NOW: u16 = 604;
const UNIT: u16 = 605;
const COPY: u16 = 606;
const SWAP: u16 = 607;
const CLEAR: u16 = 608;

fn digits(s: &str, min: usize, max: usize) -> Option<u32> {
    if !(min..=max).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse_time(s: &str) -> Option<NaiveDateTime> {
    let (date, time) = s
        .trim()
        .split_once([' ', 'T'])
        .map_or((s.trim(), "00:00"), |parts| parts);
    let mut parts = date.split(['-', '/']);
    let year = digits(parts.next()?, 4, 4)? as i32;
    let month = digits(parts.next()?, 1, 2)?;
    let day = digits(parts.next()?, 1, 2)?;
    if parts.next().is_some() {
        return None;
    }
    let mut clock = time.split(':');
    let hour = digits(clock.next()?, 1, 2)?;
    let minute = digits(clock.next()?, 2, 2)?;
    let seconds = clock.next().unwrap_or("00");
    if clock.next().is_some() {
        return None;
    }
    let (seconds, millis) = match seconds.split_once('.') {
        Some((seconds, fraction)) => (
            seconds,
            digits(fraction, 1, 3)? * 10u32.pow(3 - fraction.len() as u32),
        ),
        None => (seconds, 0),
    };
    NaiveDate::from_ymd_opt(year, month, day)?.and_hms_milli_opt(
        hour,
        minute,
        digits(seconds, 2, 2)?,
        millis,
    )
}

fn difference(start: NaiveDateTime, end: NaiveDateTime, unit_ms: i64) -> (String, String) {
    let delta = (end - start).num_milliseconds();
    let ms = delta.abs();
    let scaled = (i128::from(ms) * 1_000_000 + i128::from(unit_ms / 2)) / i128::from(unit_ms);
    let sign = if delta < 0 && scaled != 0 { "-" } else { "" };
    let number = format!("{sign}{}.{:06}", scaled / 1_000_000, scaled % 1_000_000);
    let seconds = format!("{}.{:03}", ms / 1_000 % 60, ms % 1_000);
    let detail = format!(
        "{}{} 天 {} 小时 {} 分 {} 秒",
        if delta < 0 { "负 " } else { "" },
        ms / 86_400_000,
        ms / 3_600_000 % 24,
        ms / 60_000 % 60,
        seconds.trim_end_matches('0').trim_end_matches('.')
    );
    (
        number
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned(),
        detail,
    )
}

pub struct TimeDiffPage {
    ui: Ui,
    title: HWND,
    labels: [HWND; 2],
    times: [HWND; 2],
    now: [HWND; 2],
    unit_label: HWND,
    unit: HWND,
    result_label: HWND,
    result: HWND,
    detail: HWND,
    actions: [HWND; 3],
    hint: HWND,
    value: String,
}

impl TimeDiffPage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let page = Self {
            ui,
            title: ui.make(Kind::Title, "时间差值计算器", 0),
            labels: ["开始时间", "结束时间"].map(|name| ui.make(Kind::Label, name, 0)),
            times: [START, END].map(|id| ui.make(Kind::Input, "", id)),
            now: [START_NOW, END_NOW].map(|id| ui.make(Kind::Button, "当前时间", id)),
            unit_label: ui.make(Kind::Label, "差值单位", 0),
            unit: ui.make(Kind::Combo, "", UNIT),
            result_label: ui.make(Kind::Section, "结束时间 − 开始时间", 0),
            result: ui.make(Kind::Title, "—", 0),
            detail: ui.make(Kind::Label, "请输入开始和结束时间。", 0),
            actions: [
                ui.make(Kind::Primary, "复制结果", COPY),
                ui.make(Kind::Button, "交换时间", SWAP),
                ui.make(Kind::Button, "清空", CLEAR),
            ],
            hint: ui.make(
                Kind::Hint,
                "例如 2026-11-26 08:30:00.123。按同一时区计算，年按 365 天、月按 30 天。",
                0,
            ),
            value: String::new(),
        };
        ui::combo_items(page.unit, &UNITS.map(|(name, _)| name), 4);
        unsafe {
            EnableWindow(page.actions[0], 0);
        }
        page
    }

    pub fn layout(&self, width: i32) {
        let place = |hwnd, x, y, w, h| self.ui.place(hwnd, x, y, w, h);
        let w = (width - 56).min(760);
        place(self.title, 28, 24, w, 39);
        for i in 0..2 {
            let y = 84 + 78 * i as i32;
            place(self.labels[i], 28, y, w, 22);
            place(self.times[i], 28, y + 24, w - 110, 34);
            place(self.now[i], 28 + w - 100, y + 24, 100, 34);
        }
        place(self.unit_label, 28, 241, 100, 23);
        place(self.unit, 28, 266, 142, 242);
        place(self.result_label, 28, 327, w, 26);
        place(self.result, 28, 360, w, 45);
        place(self.detail, 28, 411, w, 25);
        for (i, &button) in self.actions.iter().enumerate() {
            place(button, 28 + 108 * i as i32, 453, 100, 34);
        }
        place(self.hint, 28, 502, w, 44);
    }

    pub fn command(&mut self, id: u16, code: u16) {
        match (id, u32::from(code)) {
            (START | END, EN_CHANGE) | (UNIT, CBN_SELCHANGE) => {}
            (START_NOW | END_NOW, BN_CLICKED) => {
                let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
                ui::set_text(self.times[usize::from(id == END_NOW)], &now);
            }
            (SWAP, BN_CLICKED) => {
                let [start, end] = self.times.map(ui::get_text);
                ui::set_text(self.times[0], &end);
                ui::set_text(self.times[1], &start);
            }
            (CLEAR, BN_CLICKED) => {
                for field in self.times {
                    ui::set_text(field, "");
                }
                unsafe {
                    SetFocus(self.times[0]);
                }
            }
            (COPY, BN_CLICKED) => return ui::copy_result(self.ui, &self.value),
            _ => return,
        }
        let [a, b] = self.times.map(ui::get_text);
        let (unit, factor) = UNITS[ui::combo_selection(self.unit)];
        let (text, detail) = match (parse_time(&a), parse_time(&b)) {
            (Some(start), Some(end)) => {
                let (number, detail) = difference(start, end, factor);
                self.value = number;
                (format!("{} {unit}", self.value), detail)
            }
            (start, _) => {
                self.value.clear();
                let hint = if a.trim().is_empty() || b.trim().is_empty() {
                    "请输入开始和结束时间。"
                } else if start.is_none() {
                    "开始时间无效，请核对日期和时间。"
                } else {
                    "结束时间无效，请核对日期和时间。"
                };
                ("—".into(), hint.into())
            }
        };
        ui::set_text(self.result, &text);
        ui::set_text(self.detail, &detail);
        unsafe {
            EnableWindow(self.actions[0], (!self.value.is_empty()).into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_attachment_inputs_and_calendar_rules() {
        let a = parse_time("2024/2/29T8:30:00.012").unwrap();
        let b = parse_time("2024-03-01 09:30").unwrap();
        assert_eq!(
            difference(a, b, 60_000),
            ("1499.9998".into(), "1 天 0 小时 59 分 59.988 秒".into())
        );
        assert_eq!(difference(b, a, 1_000).0, "-89999.988");
        let start = parse_time("0000-1-1").unwrap();
        let end = parse_time("0000-1-31").unwrap();
        assert_eq!(difference(start, end, UNITS[1].1).0, "1");
        assert_eq!(difference(start, end, UNITS[0].1).0, "0.082192");
        for bad in [
            "2023-2-29",
            "2024-2-1 24:00",
            "24-2-29",
            "2024-02-29T12:00:60",
            "2024-02-29T12:00:00.0001",
            "2024-1-1T08:0",
        ] {
            assert!(parse_time(bad).is_none(), "{bad}");
        }
    }
}
