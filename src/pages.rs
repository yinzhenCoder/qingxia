use std::fmt::Write;

use chrono::{DateTime, Local, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use uuid::Uuid;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CB_SETDROPPEDWIDTH, CBN_SELCHANGE, SendMessageW,
};

use crate::identity::{self, Gender};
use crate::ui::{
    Kind, Ui, combo_items, combo_selection, copy_result, get_text, set_code_text, set_text,
};

const MAX_BATCH: usize = 10_000;
const PAGE_PADDING: i32 = 28;
const PAGE_BOTTOM: i32 = 18;
const TITLE_TOP: i32 = 24;
const TITLE_HEIGHT: i32 = 39;
const FORM_TOP: i32 = 86;
const COLUMN_GAP: i32 = 16;
const FIELD_TOP: i32 = 24;
const CONTROL_HEIGHT: i32 = 34;
const COPY_WIDTH: i32 = 64;
const COPY_GAP: i32 = 8;

#[derive(Clone, Copy)]
struct Field {
    label: HWND,
    control: HWND,
    combo: bool,
}

impl Field {
    fn new(ui: Ui, name: &str, kind: Kind, value: &str, id: u16) -> Self {
        Self {
            label: ui.make(Kind::Label, name, 0),
            control: ui.make(kind, value, id),
            combo: matches!(kind, Kind::Combo),
        }
    }

    fn layout(self, ui: Ui, x: i32, y: i32, width: i32) {
        ui.place(self.label, x, y, width, 20);
        ui.place(
            self.control,
            x,
            y + FIELD_TOP,
            width,
            if self.combo { 252 } else { CONTROL_HEIGHT },
        );
    }

    fn text(self) -> String {
        get_text(self.control)
    }

    fn selection(self) -> usize {
        combo_selection(self.control)
    }

    fn options(self, choices: &[&str], selected: usize) {
        combo_items(self.control, choices, selected);
    }
}

pub struct TimePage {
    ui: Ui,
    title: HWND,
    now_label: HWND,
    seconds_label: HWND,
    millis_label: HWND,
    seconds: HWND,
    millis: HWND,
    refresh: HWND,
    copy_seconds: HWND,
    copy_millis: HWND,
    to_date_label: HWND,
    timestamp: Field,
    unit: Field,
    date_zone: Field,
    to_date: HWND,
    date_result: HWND,
    copy_date: HWND,
    to_stamp_label: HWND,
    fill_now: HWND,
    date: Field,
    stamp_zone: Field,
    stamp_unit: Field,
    to_stamp: HWND,
    stamp_result: HWND,
    copy_stamp: HWND,
    date_hint: HWND,
}

impl TimePage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let page = Self {
            ui,
            title: ui.make(Kind::Title, "时间戳转换", 0),
            now_label: ui.make(Kind::Section, "当前 Unix 时间戳", 0),
            refresh: ui.make(Kind::Button, "更新时间戳", 201),
            seconds_label: ui.make(Kind::Label, "秒", 0),
            seconds: ui.make(Kind::Input, "", 0),
            copy_seconds: ui.make(Kind::Button, "复制", 202),
            millis_label: ui.make(Kind::Label, "毫秒", 0),
            millis: ui.make(Kind::Input, "", 0),
            copy_millis: ui.make(Kind::Button, "复制", 203),
            to_date_label: ui.make(Kind::Section, "时间戳转日期", 0),
            timestamp: Field::new(ui, "Unix 时间戳", Kind::Input, "", 0),
            unit: Field::new(ui, "输入单位", Kind::Combo, "", 0),
            date_zone: Field::new(ui, "输出时区", Kind::Combo, "", 0),
            to_date: ui.make(Kind::Primary, "转换日期", 204),
            date_result: ui.make(Kind::Input, "", 0),
            copy_date: ui.make(Kind::Button, "复制", 205),
            to_stamp_label: ui.make(Kind::Section, "日期转时间戳", 0),
            fill_now: ui.make(Kind::Button, "填入当前时间", 208),
            date: Field::new(ui, "日期时间", Kind::Input, "", 0),
            stamp_zone: Field::new(ui, "输入时区", Kind::Combo, "", 0),
            stamp_unit: Field::new(ui, "输出单位", Kind::Combo, "", 0),
            to_stamp: ui.make(Kind::Primary, "转换时间戳", 206),
            stamp_result: ui.make(Kind::Input, "", 0),
            copy_stamp: ui.make(Kind::Button, "复制", 207),
            date_hint: ui.make(Kind::Hint, "例如 2026-01-01 08:00:00.123", 0),
        };
        page.unit.options(&["自动识别", "秒", "毫秒"], 0);
        page.date_zone.options(&["本地时间", "UTC"], 0);
        page.stamp_zone.options(&["本地时间", "UTC"], 0);
        page.stamp_unit.options(&["秒", "毫秒"], 0);
        for control in [
            page.seconds,
            page.millis,
            page.date_result,
            page.stamp_result,
        ] {
            const EM_SETREADONLY: u32 = 0x00CF;
            unsafe {
                SendMessageW(control, EM_SETREADONLY, 1, 0);
            }
        }
        let now = Utc::now();
        page.refresh(now);
        page.fill_date(now);
        page
    }

    pub fn layout(&self, width: i32, _height: i32) {
        let ui = self.ui;
        let left = PAGE_PADDING;
        let size = (width - 2 * PAGE_PADDING).min(880);
        let right = left + size;
        ui.place(self.title, left, TITLE_TOP, size, TITLE_HEIGHT);

        let header_action_width = 126;
        let header_width = size - header_action_width - COLUMN_GAP;
        ui.place(self.now_label, left, FORM_TOP, header_width, 24);
        ui.place(
            self.refresh,
            right - header_action_width,
            FORM_TOP - 6,
            header_action_width,
            CONTROL_HEIGHT,
        );
        let middle = left + (size - COLUMN_GAP) / 2;
        for (label, field, copy, start, end) in [
            (
                self.seconds_label,
                self.seconds,
                self.copy_seconds,
                left,
                middle,
            ),
            (
                self.millis_label,
                self.millis,
                self.copy_millis,
                middle + COLUMN_GAP,
                right,
            ),
        ] {
            let label_top = 124;
            let field_top = label_top + FIELD_TOP;
            ui.place(label, start, label_top, end - start, 20);
            ui.place(
                field,
                start,
                field_top,
                end - start - COPY_WIDTH - COPY_GAP,
                CONTROL_HEIGHT,
            );
            ui.place(
                copy,
                end - COPY_WIDTH,
                field_top,
                COPY_WIDTH,
                CONTROL_HEIGHT,
            );
        }

        let selector_width = 116;
        let last_selector = right - selector_width;
        let first_selector = last_selector - COLUMN_GAP - selector_width;
        let field_width = first_selector - COLUMN_GAP - left;
        ui.place(self.to_date_label, left, 212, size, 24);
        self.timestamp.layout(ui, left, 244, field_width);
        self.unit.layout(ui, first_selector, 244, selector_width);
        self.date_zone
            .layout(ui, last_selector, 244, selector_width);
        self.layout_result(
            left,
            right,
            316,
            self.to_date,
            self.date_result,
            self.copy_date,
        );

        ui.place(self.to_stamp_label, left, 376, header_width, 24);
        ui.place(
            self.fill_now,
            right - header_action_width,
            370,
            header_action_width,
            CONTROL_HEIGHT,
        );
        self.date.layout(ui, left, 411, field_width);
        self.stamp_zone
            .layout(ui, first_selector, 411, selector_width);
        self.stamp_unit
            .layout(ui, last_selector, 411, selector_width);
        ui.place(self.date_hint, left, 474, field_width, 20);
        self.layout_result(
            left,
            right,
            501,
            self.to_stamp,
            self.stamp_result,
            self.copy_stamp,
        );
    }

    fn layout_result(&self, left: i32, right: i32, y: i32, action: HWND, result: HWND, copy: HWND) {
        let action_width = 126;
        let result_left = left + action_width + COLUMN_GAP;
        let copy_left = right - COPY_WIDTH;
        self.ui.place(action, left, y, action_width, CONTROL_HEIGHT);
        self.ui.place(
            result,
            result_left,
            y,
            copy_left - COPY_GAP - result_left,
            CONTROL_HEIGHT,
        );
        self.ui
            .place(copy, copy_left, y, COPY_WIDTH, CONTROL_HEIGHT);
    }

    fn refresh(&self, now: DateTime<Utc>) {
        set_text(self.seconds, &now.timestamp().to_string());
        set_text(self.millis, &now.timestamp_millis().to_string());
    }

    fn fill_date(&self, now: DateTime<Utc>) {
        const FORMAT: &str = "%Y-%m-%d %H:%M:%S%.3f";
        let text = if self.stamp_zone.selection() == 1 {
            now.format(FORMAT).to_string()
        } else {
            now.with_timezone(&Local).format(FORMAT).to_string()
        };
        set_text(self.date.control, &text);
        set_text(self.stamp_result, "");
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        if u32::from(notification) != BN_CLICKED {
            return;
        }
        match id {
            201 => {
                self.refresh(Utc::now());
                self.ui.status("已更新当前时间戳。");
            }
            202 => copy_result(self.ui, &get_text(self.seconds)),
            203 => copy_result(self.ui, &get_text(self.millis)),
            204 => {
                let output = to_date(
                    &self.timestamp.text(),
                    self.unit.selection(),
                    self.date_zone.selection() == 1,
                );
                self.show_conversion(self.date_result, output);
            }
            205 => copy_result(self.ui, &get_text(self.date_result)),
            206 => {
                let output = to_timestamp(
                    &self.date.text(),
                    self.stamp_zone.selection() == 1,
                    self.stamp_unit.selection() == 1,
                );
                self.show_conversion(self.stamp_result, output.map(|stamp| stamp.to_string()));
            }
            207 => copy_result(self.ui, &get_text(self.stamp_result)),
            208 => {
                self.fill_date(Utc::now());
                self.ui.status("已填入当前时间，可直接修改。");
            }
            _ => {}
        }
    }

    fn show_conversion(&self, destination: HWND, result: Result<String, &'static str>) {
        match result {
            Ok(text) => {
                set_text(destination, &text);
                self.ui.status("转换完成。");
            }
            Err(error) => {
                set_text(destination, "");
                self.ui.status_error(error);
            }
        }
    }
}

fn to_date(input: &str, unit: usize, utc: bool) -> Result<String, &'static str> {
    let input = input.trim();
    let stamp: i64 = input.parse().map_err(|_| "请输入整数时间戳。")?;
    let millis = unit == 2 || (unit == 0 && input.trim_start_matches(['-', '+']).len() > 10);
    let time = if millis {
        DateTime::from_timestamp_millis(stamp)
    } else {
        DateTime::from_timestamp(stamp, 0)
    }
    .ok_or("时间戳超出可转换的日期范围。")?;
    let format = if millis {
        "%Y-%m-%d %H:%M:%S%.3f %:z"
    } else {
        "%Y-%m-%d %H:%M:%S %:z"
    };
    if utc {
        Ok(time.format(format).to_string())
    } else {
        let local = time.with_timezone(&Local);
        local
            .naive_utc()
            .checked_add_offset(*local.offset())
            .ok_or("日期超出本地时区可转换的范围。")?;
        Ok(local.format(format).to_string())
    }
}

fn to_timestamp(input: &str, utc: bool, millis: bool) -> Result<i64, &'static str> {
    let input = input.trim();
    let offset_time = DateTime::parse_from_rfc3339(input)
        .or_else(|_| DateTime::parse_from_str(input, "%Y-%m-%d %H:%M:%S%.f %:z"));
    let time = if let Ok(with_offset) = offset_time {
        with_offset.to_utc()
    } else {
        let local = [
            "%Y-%m-%d %H:%M:%S%.f",
            "%Y-%m-%dT%H:%M:%S%.f",
            "%Y-%m-%d %H:%M",
            "%Y-%m-%dT%H:%M",
        ]
        .into_iter()
        .find_map(|pattern| NaiveDateTime::parse_from_str(input, pattern).ok())
        .or_else(|| {
            NaiveDate::parse_from_str(input, "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
        })
        .ok_or("日期格式无效。可输入日期、日期时间或带时区的 ISO 8601 时间。")?;
        if utc {
            local.and_utc()
        } else {
            match Local.from_local_datetime(&local) {
                LocalResult::Single(time) => time.to_utc(),
                LocalResult::Ambiguous(_, _) => {
                    return Err("该本地时间有两个可能的时区偏移，请在日期中写明偏移。");
                }
                LocalResult::None => return Err("该日期在本地时区不可用，请核对时间或指定 UTC。"),
            }
        }
    };
    Ok(if millis {
        time.timestamp_millis()
    } else {
        time.timestamp()
    })
}

struct BatchResult {
    title: HWND,
    generate: HWND,
    copy: HWND,
    result: HWND,
    text: String,
}

impl BatchResult {
    fn new(ui: Ui, base_id: u16) -> Self {
        let batch = Self {
            title: ui.make(Kind::Section, "生成结果", 0),
            generate: ui.make(Kind::Primary, "生成", base_id),
            copy: ui.make(Kind::Button, "复制全部", base_id + 1),
            result: ui.make(Kind::Output, "", 0),
            text: String::new(),
        };
        unsafe { EnableWindow(batch.copy, 0) };
        batch
    }

    fn layout(&self, ui: Ui, width: i32, height: i32, top: i32, fields: [Field; 3]) {
        let mut x = PAGE_PADDING;
        for (field, field_width) in fields.into_iter().zip([148, 116, 136]) {
            field.layout(ui, x, top, field_width);
            x += field_width + COLUMN_GAP;
        }
        ui.place(self.generate, x, top + FIELD_TOP, 96, CONTROL_HEIGHT);

        let header_top = top + FIELD_TOP + CONTROL_HEIGHT + 24;
        let result_top = header_top + CONTROL_HEIGHT + 10;
        let size = width - 2 * PAGE_PADDING;
        let copy_width = 96;
        ui.place(
            self.title,
            PAGE_PADDING,
            header_top + 6,
            size - copy_width - COLUMN_GAP,
            24,
        );
        ui.place(
            self.copy,
            width - PAGE_PADDING - copy_width,
            header_top,
            copy_width,
            CONTROL_HEIGHT,
        );
        ui.place(
            self.result,
            PAGE_PADDING,
            result_top,
            size,
            height - result_top - PAGE_BOTTOM,
        );
    }

    fn set(&mut self, ui: Ui, text: String, count: usize) {
        set_code_text(self.result, &text);
        set_text(self.title, &format!("生成结果（{count} 条）"));
        self.text = text;
        unsafe { EnableWindow(self.copy, 1) };
        ui.status(&format!("已生成 {count} 条。"));
    }
}

pub struct UuidPage {
    ui: Ui,
    title: HWND,
    separator: Field,
    case: Field,
    count: Field,
    batch: BatchResult,
}

impl UuidPage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let page = Self {
            ui,
            title: ui.make(Kind::Title, "随机 UUID", 0),
            separator: Field::new(ui, "分隔符", Kind::Combo, "", 0),
            case: Field::new(ui, "字母大小写", Kind::Combo, "", 0),
            count: Field::new(ui, "数量（1–10000）", Kind::Input, "10", 0),
            batch: BatchResult::new(ui, 301),
        };
        page.separator
            .options(&["连字符  -", "下划线  _", "无分隔符"], 0);
        page.case.options(&["小写", "大写"], 0);
        page
    }

    pub fn layout(&self, width: i32, height: i32) {
        let size = width - 2 * PAGE_PADDING;
        self.ui
            .place(self.title, PAGE_PADDING, TITLE_TOP, size, TITLE_HEIGHT);
        self.batch.layout(
            self.ui,
            width,
            height,
            FORM_TOP,
            [self.separator, self.case, self.count],
        );
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        if u32::from(notification) != BN_CLICKED {
            return;
        }
        match id {
            301 => {
                if let Some(count) = batch_count(self.ui, self.count) {
                    let text = generate_uuids(
                        self.separator.selection(),
                        self.case.selection() == 1,
                        count,
                    );
                    self.batch.set(self.ui, text, count);
                }
            }
            302 => copy_result(self.ui, &self.batch.text),
            _ => {}
        }
    }
}

fn generate_uuids(separator: usize, uppercase: bool, count: usize) -> String {
    let mut text = String::with_capacity(count * 37);
    let mut encoding = Uuid::encode_buffer();
    for index in 0..count {
        let uuid = Uuid::new_v4();
        let encoded = match (separator, uppercase) {
            (2, true) => uuid.simple().encode_upper(&mut encoding),
            (2, false) => uuid.simple().encode_lower(&mut encoding),
            (_, true) => uuid.hyphenated().encode_upper(&mut encoding),
            (_, false) => uuid.hyphenated().encode_lower(&mut encoding),
        };
        if index > 0 {
            text.push('\n');
        }
        if separator == 1 {
            text.extend(
                encoded
                    .bytes()
                    .map(|byte| if byte == b'-' { '_' } else { char::from(byte) }),
            );
        } else {
            text.push_str(encoded);
        }
    }
    text
}

pub struct IdentityPage {
    ui: Ui,
    title: HWND,
    hint: HWND,
    province: Field,
    district: Field,
    gender: Field,
    age_from: Field,
    age_to: Field,
    count: Field,
    batch: BatchResult,
}

impl IdentityPage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let page = Self {
            ui,
            title: ui.make(Kind::Title, "身份证号生成", 0),
            hint: ui.make(
                Kind::Hint,
                "生成中国大陆 18 位身份证号测试样本，请勿用于身份认证。",
                0,
            ),
            province: Field::new(ui, "省级地区", Kind::Combo, "", 401),
            district: Field::new(ui, "区县", Kind::Combo, "", 0),
            gender: Field::new(ui, "性别", Kind::Combo, "", 0),
            age_from: Field::new(ui, "最小年龄", Kind::Input, "18", 0),
            age_to: Field::new(ui, "最大年龄", Kind::Input, "60", 0),
            count: Field::new(ui, "数量（1–10000）", Kind::Input, "10", 0),
            batch: BatchResult::new(ui, 402),
        };
        page.province.options(identity::provinces(), 0);
        page.district.options(identity::districts(0), 0);
        page.gender.options(&["随机", "男", "女"], 0);
        unsafe {
            SendMessageW(
                page.district.control,
                CB_SETDROPPEDWIDTH,
                ui.scale(420) as usize,
                0,
            );
        }
        page
    }

    pub fn layout(&self, width: i32, height: i32) {
        let size = width - 2 * PAGE_PADDING;
        self.ui
            .place(self.title, PAGE_PADDING, TITLE_TOP, size, TITLE_HEIGHT);
        self.ui.place(self.hint, PAGE_PADDING, 68, size, 22);
        let area_top = 105;
        let province_width = 148;
        let gender_width = 116;
        let district_width = (size - province_width - gender_width - 2 * COLUMN_GAP).min(440);
        let district_left = PAGE_PADDING + province_width + COLUMN_GAP;
        self.province
            .layout(self.ui, PAGE_PADDING, area_top, province_width);
        self.district
            .layout(self.ui, district_left, area_top, district_width);
        self.gender.layout(
            self.ui,
            district_left + district_width + COLUMN_GAP,
            area_top,
            gender_width,
        );
        self.batch.layout(
            self.ui,
            width,
            height,
            180,
            [self.age_from, self.age_to, self.count],
        );
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        if id == 401 && u32::from(notification) == CBN_SELCHANGE {
            self.district
                .options(identity::districts(self.province.selection()), 0);
            return;
        }
        if u32::from(notification) != BN_CLICKED {
            return;
        }
        match id {
            402 => self.generate(),
            403 => copy_result(self.ui, &self.batch.text),
            _ => {}
        }
    }

    fn generate(&mut self) {
        let Some(count) = batch_count(self.ui, self.count) else {
            return;
        };
        let (Ok(min), Ok(max)) = (
            self.age_from.text().trim().parse(),
            self.age_to.text().trim().parse(),
        ) else {
            self.ui.status_error("请输入 0 到 120 之间的整数年龄。");
            return;
        };
        let gender = match self.gender.selection() {
            1 => Gender::Male,
            2 => Gender::Female,
            _ => Gender::Any,
        };
        match identity::generate(
            self.province.selection(),
            self.district.selection(),
            gender,
            min,
            max,
            count,
        ) {
            Ok(text) => self.batch.set(self.ui, text, count),
            Err(message) => self.ui.status_error(&message),
        }
    }
}

fn batch_count(ui: Ui, field: Field) -> Option<usize> {
    let valid = field
        .text()
        .trim()
        .parse()
        .ok()
        .filter(|count| (1..=MAX_BATCH).contains(count));
    if valid.is_none() {
        let mut message = String::new();
        let _ = write!(message, "数量必须是 1 到 {MAX_BATCH} 之间的整数。");
        ui.status_error(&message);
    }
    valid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_preserve_negative_milliseconds_and_iso_offsets() {
        assert_eq!(
            to_date("-1", 2, true).unwrap(),
            "1969-12-31 23:59:59.999 +00:00"
        );
        assert_eq!(
            to_date("1700000000000", 0, true).unwrap(),
            "2023-11-14 22:13:20.000 +00:00"
        );
        assert_eq!(
            to_timestamp("1970-01-01T08:00:00.123+08:00", false, true),
            Ok(123)
        );
        assert_eq!(to_timestamp("1969-12-31 23:59:59.999", true, true), Ok(-1));
        assert_eq!(to_timestamp("1970-01-01", true, false), Ok(0));
        assert!(to_timestamp("2025-02-29", true, false).is_err());
    }

    #[test]
    fn uuid_batch_styles_are_valid_version_four_ids() {
        use std::collections::HashSet;

        for (separator, uppercase) in [(0, false), (1, true), (2, false)] {
            let batch = generate_uuids(separator, uppercase, 100);
            assert_eq!(batch.lines().collect::<HashSet<_>>().len(), 100);
            for id in batch.lines() {
                assert_eq!(id.len(), if separator == 2 { 32 } else { 36 });
                assert_eq!(id.contains('_'), separator == 1);
                assert_eq!(id.contains('-'), separator == 0);
                assert_eq!(
                    id,
                    if uppercase {
                        id.to_ascii_uppercase()
                    } else {
                        id.to_ascii_lowercase()
                    }
                );
                assert_eq!(
                    Uuid::parse_str(&id.replace('_', "-"))
                        .unwrap()
                        .get_version_num(),
                    4
                );
            }
        }
    }
}
