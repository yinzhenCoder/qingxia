use std::fmt::Write;

use chrono::{DateTime, Local, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use uuid::Uuid;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CB_SETDROPPEDWIDTH, CBN_SELCHANGE, EN_CHANGE, SendMessageW,
};

use crate::identity::{self, Gender};
use crate::ui::{
    self, Kind, Ui, combo_items, combo_selection, copy_result, get_text, set_code_text, set_text,
};

const MAX_BATCH: usize = 10_000;
const PAGE_PADDING: i32 = ui::WORKSPACE_INSET;
const PAGE_BOTTOM: i32 = 10;
const COLUMN_GAP: i32 = 10;
const FIELD_TOP: i32 = 20;
const CONTROL_HEIGHT: i32 = 28;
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

const REFRESH_UNIX: u16 = 201;
const COPY_SECONDS: u16 = 202;
const COPY_MILLIS: u16 = 203;
const CONVERT_TIME: u16 = 204;
const COPY_CONVERSION: u16 = 205;
const FILL_NOW: u16 = 208;
const TO_DATE_TAB: u16 = 209;
const TO_TIMESTAMP_TAB: u16 = 210;
const TIME_INPUT: u16 = 211;
const TIME_OPTION: u16 = 212;

pub struct TimePage {
    ui: Ui,
    tabs: [HWND; 2],
    from_date: bool,
    now_label: HWND,
    seconds_label: HWND,
    millis_label: HWND,
    seconds: HWND,
    millis: HWND,
    refresh: HWND,
    copy_seconds: HWND,
    copy_millis: HWND,
    timestamp: Field,
    unit: Field,
    date_zone: Field,
    fill_now: HWND,
    date: Field,
    stamp_zone: Field,
    stamp_unit: Field,
    convert: HWND,
    result_label: HWND,
    result: HWND,
    copy: HWND,
    date_hint: HWND,
}

impl TimePage {
    pub fn new(parent: HWND) -> Self {
        let ui = Ui::new(parent);
        let mut page = Self {
            ui,
            tabs: [
                ui.make(Kind::Button, "时间戳转日期", TO_DATE_TAB),
                ui.make(Kind::Button, "日期转时间戳", TO_TIMESTAMP_TAB),
            ],
            from_date: false,
            now_label: ui.make(Kind::Section, "当前 Unix 时间戳", 0),
            refresh: ui.make(Kind::Button, "更新", REFRESH_UNIX),
            seconds_label: ui.make(Kind::Label, "秒", 0),
            seconds: ui.make(Kind::Input, "", 0),
            copy_seconds: ui.make(Kind::Button, "复制", COPY_SECONDS),
            millis_label: ui.make(Kind::Label, "毫秒", 0),
            millis: ui.make(Kind::Input, "", 0),
            copy_millis: ui.make(Kind::Button, "复制", COPY_MILLIS),
            timestamp: Field::new(ui, "Unix 时间戳", Kind::Input, "", TIME_INPUT),
            unit: Field::new(ui, "输入单位", Kind::Combo, "", TIME_OPTION),
            date_zone: Field::new(ui, "输出时区", Kind::Combo, "", TIME_OPTION),
            fill_now: ui.make(Kind::Button, "填入当前时间", FILL_NOW),
            date: Field::new(ui, "日期时间", Kind::Input, "", TIME_INPUT),
            stamp_zone: Field::new(ui, "输入时区", Kind::Combo, "", TIME_OPTION),
            stamp_unit: Field::new(ui, "输出单位", Kind::Combo, "", TIME_OPTION),
            convert: ui.make(Kind::Primary, "转换", CONVERT_TIME),
            result_label: ui.make(Kind::Section, "日期时间", 0),
            result: ui.make(Kind::Input, "", 0),
            copy: ui.make(Kind::Button, "复制", COPY_CONVERSION),
            date_hint: ui.make(Kind::Hint, "例如 2026-01-01 08:00:00.123", 0),
        };
        page.unit.options(&["自动识别", "秒", "毫秒"], 0);
        page.date_zone.options(&["本地时间", "UTC"], 0);
        page.stamp_zone.options(&["本地时间", "UTC"], 0);
        page.stamp_unit.options(&["秒", "毫秒"], 0);
        for control in [page.seconds, page.millis, page.result] {
            const EM_SETREADONLY: u32 = 0x00CF;
            unsafe { SendMessageW(control, EM_SETREADONLY, 1, 0) };
        }
        let now = Utc::now();
        page.refresh(now);
        set_text(page.timestamp.control, &now.timestamp_millis().to_string());
        page.fill_date(now);
        page.switch_mode(false);
        page
    }

    pub fn layout(&self, width: i32, _height: i32) {
        let ui = self.ui;
        let left = PAGE_PADDING;
        let size = (width - 2 * left).min(880);
        let right = left + size;
        for (index, tab) in self.tabs.into_iter().enumerate() {
            ui.place(
                tab,
                ui::TOOLBAR_START + index as i32 * 105,
                ui::TOOLBAR_TOP,
                99,
                CONTROL_HEIGHT,
            );
        }
        ui.place(
            self.convert,
            ui::TOOLBAR_START + 214,
            ui::TOOLBAR_TOP,
            66,
            CONTROL_HEIGHT,
        );
        ui.place(
            self.fill_now,
            ui::TOOLBAR_START + 286,
            ui::TOOLBAR_TOP,
            112,
            CONTROL_HEIGHT,
        );

        let selector_width = 105;
        let last_selector = right - selector_width;
        let first_selector = last_selector - COLUMN_GAP - selector_width;
        let source_width = first_selector - COLUMN_GAP - left;
        let input_top = ui::TOOLBAR_HEIGHT + 14;
        for field in [self.timestamp, self.date] {
            field.layout(ui, left, input_top, source_width);
        }
        for field in [self.unit, self.stamp_zone] {
            field.layout(ui, first_selector, input_top, selector_width);
        }
        for field in [self.date_zone, self.stamp_unit] {
            field.layout(ui, last_selector, input_top, selector_width);
        }
        ui.place(self.date_hint, left, input_top + 50, size, 19);

        let result_top = input_top + 76;
        ui.place(self.result_label, left, result_top, size, 20);
        ui.place(
            self.result,
            left,
            result_top + 24,
            size - COPY_WIDTH - COPY_GAP,
            38,
        );
        ui.place(
            self.copy,
            right - COPY_WIDTH,
            result_top + 29,
            COPY_WIDTH,
            CONTROL_HEIGHT,
        );

        let current_top = result_top + 86;
        ui.place(self.now_label, left, current_top + 5, size - 80, 20);
        ui.place(self.refresh, right - 64, current_top, 64, CONTROL_HEIGHT);
        let middle = left + (size - COLUMN_GAP) / 2;
        for (label, value, copy, start, end) in [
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
            ui.place(label, start, current_top + 35, end - start, 19);
            ui.place(
                value,
                start,
                current_top + 55,
                end - start - COPY_WIDTH - COPY_GAP,
                CONTROL_HEIGHT,
            );
            ui.place(
                copy,
                end - COPY_WIDTH,
                current_top + 55,
                COPY_WIDTH,
                CONTROL_HEIGHT,
            );
        }
    }

    fn switch_mode(&mut self, from_date: bool) {
        self.from_date = from_date;
        ui::set_selected(self.tabs[0], !from_date);
        ui::set_selected(self.tabs[1], from_date);
        for (fields, visible) in [
            ([self.timestamp, self.unit, self.date_zone], !from_date),
            ([self.date, self.stamp_zone, self.stamp_unit], from_date),
        ] {
            for field in fields {
                ui::show(field.label, visible);
                ui::show(field.control, visible);
            }
        }
        ui::show(self.date_hint, from_date);
        set_text(
            self.result_label,
            if from_date {
                "Unix 时间戳"
            } else {
                "日期时间"
            },
        );
        self.update_conversion(false);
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
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        match (id, u32::from(notification)) {
            (TIME_INPUT, EN_CHANGE) | (TIME_OPTION, CBN_SELCHANGE) => self.update_conversion(false),
            (TO_DATE_TAB | TO_TIMESTAMP_TAB, BN_CLICKED) => {
                self.switch_mode(id == TO_TIMESTAMP_TAB)
            }
            (REFRESH_UNIX, BN_CLICKED) => self.refresh(Utc::now()),
            (COPY_SECONDS, BN_CLICKED) => copy_result(self.ui, &get_text(self.seconds)),
            (COPY_MILLIS, BN_CLICKED) => copy_result(self.ui, &get_text(self.millis)),
            (CONVERT_TIME, BN_CLICKED) => self.update_conversion(true),
            (COPY_CONVERSION, BN_CLICKED) => copy_result(self.ui, &get_text(self.result)),
            (FILL_NOW, BN_CLICKED) => {
                let now = Utc::now();
                if self.from_date {
                    self.fill_date(now);
                } else {
                    let value = if self.unit.selection() == 1 {
                        now.timestamp()
                    } else {
                        now.timestamp_millis()
                    };
                    set_text(self.timestamp.control, &value.to_string());
                }
                self.update_conversion(true);
            }
            _ => {}
        }
    }

    fn update_conversion(&self, report: bool) {
        let result = if self.from_date {
            to_timestamp(
                &self.date.text(),
                self.stamp_zone.selection() == 1,
                self.stamp_unit.selection() == 1,
            )
            .map(|stamp| stamp.to_string())
        } else {
            to_date(
                &self.timestamp.text(),
                self.unit.selection(),
                self.date_zone.selection() == 1,
            )
        };
        unsafe { EnableWindow(self.copy, i32::from(result.is_ok())) };
        match result {
            Ok(text) => {
                set_text(self.result, &text);
                if report {
                    self.ui.status("已转换。")
                }
            }
            Err(error) => {
                set_text(self.result, "");
                if report {
                    self.ui.status_error(error)
                }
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

    fn layout(&self, ui: Ui, x: i32, top: i32, width: i32, height: i32) {
        ui.place(
            self.generate,
            crate::ui::TOOLBAR_START,
            crate::ui::TOOLBAR_TOP,
            68,
            CONTROL_HEIGHT,
        );
        ui.place(
            self.copy,
            crate::ui::TOOLBAR_START + 74,
            crate::ui::TOOLBAR_TOP,
            82,
            CONTROL_HEIGHT,
        );
        ui.place(self.title, x, top, width, 20);
        ui.place(
            self.result,
            x,
            top + 24,
            width,
            height - top - 24 - PAGE_BOTTOM,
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
            separator: Field::new(ui, "分隔符", Kind::Combo, "", 0),
            case: Field::new(ui, "字母大小写", Kind::Combo, "", 0),
            count: Field::new(ui, "数量（1–10000）", Kind::Input, "10", 0),
            batch: BatchResult::new(ui, 301),
        };
        page.separator
            .options(&["连字符  -", "下划线  _", "无分隔符"], 2);
        page.case.options(&["小写", "大写"], 0);
        page
    }

    pub fn layout(&self, width: i32, height: i32) {
        let mut x = PAGE_PADDING;
        let top = crate::ui::TOOLBAR_HEIGHT + 14;
        for (field, field_width) in [self.separator, self.case, self.count]
            .into_iter()
            .zip([148, 116, 136])
        {
            field.layout(self.ui, x, top, field_width);
            x += field_width + COLUMN_GAP;
        }
        self.batch.layout(
            self.ui,
            PAGE_PADDING,
            top + 64,
            width - 2 * PAGE_PADDING,
            height,
        );
    }

    pub fn command(&mut self, id: u16, notification: u16) {
        if u32::from(notification) != BN_CLICKED {
            return;
        }
        match id {
            301 => self.generate(),
            302 => copy_result(self.ui, &self.batch.text),
            _ => {}
        }
    }

    pub fn generate(&mut self) {
        if let Some(count) = batch_count(self.ui, self.count) {
            let text = generate_uuids(
                self.separator.selection(),
                self.case.selection() == 1,
                count,
            );
            self.batch.set(self.ui, text, count);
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
        let top = crate::ui::TOOLBAR_HEIGHT + 14;
        if size >= 800 {
            let controls = 258;
            let row_width = (controls - COLUMN_GAP) / 2;
            self.province.layout(self.ui, PAGE_PADDING, top, controls);
            self.district
                .layout(self.ui, PAGE_PADDING, top + 55, controls);
            for (row, pair) in [[self.gender, self.count], [self.age_from, self.age_to]]
                .into_iter()
                .enumerate()
            {
                let y = top + 110 + row as i32 * 55;
                for (column, field) in pair.into_iter().enumerate() {
                    field.layout(
                        self.ui,
                        PAGE_PADDING + column as i32 * (row_width + COLUMN_GAP),
                        y,
                        row_width,
                    );
                }
            }
            self.ui
                .place(self.hint, PAGE_PADDING, top + 224, controls, 40);
            let result_x = PAGE_PADDING + controls + 18;
            self.batch.layout(
                self.ui,
                result_x,
                top,
                width - PAGE_PADDING - result_x,
                height,
            );
        } else {
            let province_width = 142;
            let gender_width = 100;
            let district_width = size - province_width - gender_width - 2 * COLUMN_GAP;
            self.province
                .layout(self.ui, PAGE_PADDING, top, province_width);
            self.district.layout(
                self.ui,
                PAGE_PADDING + province_width + COLUMN_GAP,
                top,
                district_width,
            );
            self.gender.layout(
                self.ui,
                width - PAGE_PADDING - gender_width,
                top,
                gender_width,
            );
            for (index, field) in [self.age_from, self.age_to, self.count]
                .into_iter()
                .enumerate()
            {
                field.layout(self.ui, PAGE_PADDING + index as i32 * 132, top + 55, 122);
            }
            self.ui.place(self.hint, PAGE_PADDING, top + 111, size, 20);
            self.batch
                .layout(self.ui, PAGE_PADDING, top + 139, size, height);
        }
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

    pub fn generate(&mut self) {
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
