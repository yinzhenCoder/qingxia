use crate::ui::{self, Kind, Ui};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Globalization::{FIND_FROMSTART, FindStringOrdinal};
use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_SCROLLCARET, EM_SETCUEBANNER, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_F, VK_F3, VK_RETURN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, EN_CHANGE, KillTimer, SendMessageW, SetTimer, WM_APP,
};

pub const SHORTCUT: u32 = WM_APP + 32;
pub const REFRESH_TIMER: usize = 2;
const FIND: u16 = 111;
const FIRST_SCOPE: u16 = 112;
const SECOND_SCOPE: u16 = 113;
const PREVIOUS: u16 = 114;
const NEXT: u16 = 115;
const CLOSE: u16 = 116;
const QUERY: u16 = 118;

pub const HEIGHT: i32 = 28;
pub const GAP: i32 = 6;

pub enum Action {
    Open,
    Scope(usize),
    QueryChanged,
    Find { backwards: bool },
    Close,
}

pub struct SearchBar {
    pub button: HWND,
    scopes: Option<[HWND; 2]>,
    query: HWND,
    counter: HWND,
    previous: HWND,
    next: HWND,
    close: HWND,
    pub open: bool,
    page: HWND,
    matches: Option<Matches>,
    pending_refresh: Option<bool>,
}

struct Matches {
    editor: HWND,
    query: Vec<u16>,
    offsets: Vec<u32>,
}

#[derive(Clone, Copy)]
enum Movement {
    Keep,
    Nearest,
    Step { backwards: bool },
}

impl SearchBar {
    pub fn new(ui: Ui, scopes: Option<[&str; 2]>) -> Self {
        let mut bar = Self {
            button: ui.make(Kind::Button, "查找", FIND),
            scopes: scopes.map(|[first, second]| {
                [
                    ui.make(Kind::Button, first, FIRST_SCOPE),
                    ui.make(Kind::Button, second, SECOND_SCOPE),
                ]
            }),
            query: ui.make(Kind::Input, "", QUERY),
            counter: ui.make(Kind::Hint, "", 0),
            previous: ui.make(Kind::Button, "上一处", PREVIOUS),
            next: ui.make(Kind::Button, "下一处", NEXT),
            close: ui.make(Kind::Button, "关闭", CLOSE),
            open: false,
            page: ui.hwnd(),
            matches: None,
            pending_refresh: None,
        };
        let label = ui::wide("输入关键字");
        unsafe { SendMessageW(bar.query, EM_SETCUEBANNER, 1, label.as_ptr() as LPARAM) };
        bar.show(false);
        bar
    }

    pub fn show(&mut self, open: bool) {
        self.open = open;
        ui::set_selected(self.button, open);
        for control in self.scopes.into_iter().flatten().chain([
            self.query,
            self.counter,
            self.previous,
            self.next,
            self.close,
        ]) {
            ui::show(control, open);
        }
        if !open {
            self.cancel_refresh();
            self.matches = None;
            self.set_count(None);
        }
    }

    pub fn select_scope(&self, scope: usize) {
        if let Some(buttons) = self.scopes {
            for (index, button) in buttons.into_iter().enumerate() {
                ui::set_selected(button, index == scope);
            }
        }
    }

    pub fn focus(&self) {
        unsafe {
            SetFocus(self.query);
            SendMessageW(self.query, EM_SETSEL, 0, -1);
        }
    }

    pub fn layout(&self, ui: Ui, left: i32, right: i32, top: i32) {
        let mut x = right;
        for (button, width) in [(self.close, 50), (self.next, 62), (self.previous, 62)] {
            x -= width;
            ui.place(button, x, top, width, HEIGHT);
            x -= GAP;
        }
        let count_width = 118;
        x -= count_width;
        ui.place(self.counter, x, top + 5, count_width, 20);
        x -= GAP;
        let mut query_x = left;
        if let Some(buttons) = self.scopes {
            for button in buttons {
                ui.place(button, query_x, top, 50, HEIGHT);
                query_x += 50 + GAP;
            }
        }
        ui.place(self.query, query_x, top, x - query_x, HEIGHT);
    }

    pub fn command(id: u16, notification: u16) -> Option<Action> {
        if id == QUERY && u32::from(notification) == EN_CHANGE {
            return Some(Action::QueryChanged);
        }
        if u32::from(notification) != BN_CLICKED {
            return None;
        }
        Some(match id {
            FIND => Action::Open,
            FIRST_SCOPE | SECOND_SCOPE => Action::Scope(usize::from(id == SECOND_SCOPE)),
            PREVIOUS | NEXT => Action::Find {
                backwards: id == PREVIOUS,
            },
            CLOSE => Action::Close,
            _ => return None,
        })
    }

    pub fn shortcut(&self, key: u16, focused: HWND) -> Option<Action> {
        Some(match key {
            VK_F if unsafe { GetKeyState(i32::from(VK_CONTROL)) } < 0 => Action::Open,
            VK_ESCAPE if self.open => Action::Close,
            VK_F3 | VK_RETURN if self.open && (key == VK_F3 || focused == self.query) => {
                Action::Find {
                    backwards: unsafe { GetKeyState(i32::from(VK_SHIFT)) } < 0,
                }
            }
            _ => return None,
        })
    }

    pub fn schedule_refresh(&mut self, select: bool) {
        if !self.open {
            return;
        }
        self.matches = None;
        if self.pending_refresh.is_none() {
            self.set_count(None);
        }
        self.pending_refresh = Some(select || self.pending_refresh == Some(true));
        unsafe { SetTimer(self.page, REFRESH_TIMER, 160, None) };
    }

    pub fn document_changed(&mut self, editor: HWND) {
        if self
            .matches
            .as_ref()
            .is_some_and(|matches| matches.editor == editor)
        {
            self.schedule_refresh(false);
        }
    }

    pub fn cancel_refresh(&mut self) -> Option<bool> {
        unsafe { KillTimer(self.page, REFRESH_TIMER) };
        self.pending_refresh.take()
    }

    pub fn refresh(&mut self, editor: HWND, select: bool) {
        self.update(
            editor,
            if select {
                Movement::Nearest
            } else {
                Movement::Keep
            },
        );
    }

    pub fn find(&mut self, editor: HWND, backwards: bool) {
        self.cancel_refresh();
        self.update(editor, Movement::Step { backwards });
    }

    fn update(&mut self, editor: HWND, movement: Movement) {
        let query = ui::get_text_units(self.query);
        if query.is_empty() {
            self.matches = None;
            self.set_count(None);
            return;
        }
        if !self
            .matches
            .as_ref()
            .is_some_and(|matches| matches.editor == editor && matches.query == query)
        {
            let mut text = ui::get_text_units(editor);
            if ui::uses_rich_edit() {
                // RichEdit counts a CRLF paragraph break as one UTF-16 unit.
                let mut previous_cr = false;
                text.retain(|&unit| {
                    let keep = unit != 10 || !previous_cr;
                    previous_cr = unit == 13;
                    keep
                });
            }
            self.matches = Some(Matches {
                editor,
                offsets: match_offsets(&text, &query),
                query,
            });
        }
        let Some(matches) = &self.matches else { return };
        let selected = selection(editor);
        let length = matches.query.len() as u32;
        let index = match_index(&matches.offsets, length, selected, movement);
        if let Some(index) = index {
            let start = matches.offsets[index];
            let end = start + length;
            if selected != [start, end] {
                unsafe {
                    SendMessageW(editor, EM_SETSEL, start as usize, end as LPARAM);
                    SendMessageW(editor, EM_SCROLLCARET, 0, 0);
                }
            }
        }
        self.set_count(Some((
            index.map_or(0, |index| index + 1),
            matches.offsets.len(),
        )));
    }

    fn set_count(&self, count: Option<(usize, usize)>) {
        let label = count.map(|(current, total)| format!("{current} / {total}"));
        ui::set_text(self.counter, label.as_deref().unwrap_or(""));
        let enabled = i32::from(count.is_some_and(|(_, total)| total > 0));
        unsafe {
            EnableWindow(self.previous, enabled);
            EnableWindow(self.next, enabled);
        }
    }
}

pub fn selection(editor: HWND) -> [u32; 2] {
    let mut start = 0u32;
    let mut end = 0u32;
    unsafe {
        SendMessageW(
            editor,
            EM_GETSEL,
            (&raw mut start) as usize,
            (&raw mut end) as isize,
        );
    }
    [start, end]
}

fn match_offsets(text: &[u16], query: &[u16]) -> Vec<u32> {
    let mut offsets = Vec::new();
    let mut rest = text;
    while !query.is_empty() && rest.len() >= query.len() {
        let index = unsafe {
            FindStringOrdinal(
                FIND_FROMSTART,
                rest.as_ptr(),
                rest.len() as i32,
                query.as_ptr(),
                query.len() as i32,
                1,
            )
        };
        if index < 0 {
            break;
        }
        offsets.push((text.len() - rest.len() + index as usize) as u32);
        rest = &rest[index as usize + query.len()..];
    }
    offsets
}

fn match_index(
    offsets: &[u32],
    length: u32,
    [start, end]: [u32; 2],
    movement: Movement,
) -> Option<usize> {
    if offsets.is_empty() {
        return None;
    }
    let count = offsets.len();
    match movement {
        Movement::Keep => offsets
            .binary_search(&start)
            .ok()
            .filter(|_| start + length == end),
        Movement::Nearest => Some(offsets.partition_point(|&hit| hit < start) % count),
        Movement::Step { backwards: true } => {
            let before = offsets.partition_point(|&hit| hit + length <= start);
            Some(if before == 0 { count - 1 } else { before - 1 })
        }
        Movement::Step { backwards: false } => {
            Some(offsets.partition_point(|&hit| hit < end) % count)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_uses_native_utf16_offsets_and_wraps_in_both_directions() {
        let text: Vec<_> = "😀\rKEY 中文 key".encode_utf16().collect();
        let query: Vec<_> = "Key".encode_utf16().collect();
        let offsets = match_offsets(&text, &query);
        assert_eq!(offsets, [3, 10]);
        assert_eq!(match_index(&offsets, 3, [0, 0], Movement::Nearest), Some(0));
        assert_eq!(match_index(&offsets, 3, [10, 13], Movement::Keep), Some(1));
        assert_eq!(match_index(&offsets, 3, [10, 11], Movement::Keep), None);

        let next = Movement::Step { backwards: false };
        let previous = Movement::Step { backwards: true };
        assert_eq!(match_index(&offsets, 3, [3, 6], next), Some(1));
        assert_eq!(match_index(&offsets, 3, [10, 13], next), Some(0));
        assert_eq!(match_index(&offsets, 3, [10, 13], previous), Some(0));
        assert_eq!(match_index(&offsets, 3, [3, 6], previous), Some(1));
        assert_eq!(
            match_offsets(&text, &"😀".encode_utf16().collect::<Vec<_>>()),
            [0]
        );
    }

    #[test]
    fn counts_the_same_non_overlapping_matches_used_for_navigation() {
        let text: Vec<_> = "aaaaa".encode_utf16().collect();
        let query: Vec<_> = "aa".encode_utf16().collect();
        let offsets = match_offsets(&text, &query);
        assert_eq!(offsets, [0, 2]);
        assert_eq!(match_index(&offsets, 2, [2, 4], Movement::Keep), Some(1));
        assert_eq!(match_index(&[], 2, [0, 0], Movement::Nearest), None);
        assert!(match_offsets(&text, &[]).is_empty());
    }
}
