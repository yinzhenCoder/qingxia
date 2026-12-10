use crate::json::Tree;
use crate::ui::{self, Ui};
use std::mem::size_of;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Controls::{
    CCM_SETUNICODEFORMAT, HTREEITEM, ICC_TREEVIEW_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, NMHDR, NMTREEVIEWW, SetWindowTheme, TVE_EXPAND, TVGN_CARET, TVGN_CHILD,
    TVGN_PARENT, TVGN_PREVIOUS, TVI_FIRST, TVI_LAST, TVI_ROOT, TVIF_CHILDREN, TVIF_PARAM,
    TVIF_TEXT, TVINSERTSTRUCTW, TVINSERTSTRUCTW_0, TVITEMW, TVM_DELETEITEM, TVM_EXPAND,
    TVM_GETNEXTITEM, TVM_INSERTITEMW, TVM_SELECTITEM, TVM_SETEXTENDEDSTYLE, TVM_SETITEMHEIGHT,
    TVN_ITEMEXPANDINGW, TVS_EX_DOUBLEBUFFER, TVS_HASBUTTONS, TVS_HASLINES, TVS_LINESATROOT,
    TVS_SHOWSELALWAYS, WC_TREEVIEWW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, PostMessageW, SendMessageW, WM_APP, WM_GETFONT, WM_SETFONT, WS_CHILD,
    WS_TABSTOP,
};

pub const MORE_CHILDREN: u32 = WM_APP + 31;
const CHILD_BATCH: usize = 256;
const TREE: u16 = 109;

pub struct TreeView {
    pub hwnd: HWND,
    ui: Ui,
    more: Option<(HTREEITEM, usize)>,
}

impl TreeView {
    pub fn new(ui: Ui, font_source: HWND) -> Self {
        Self {
            hwnd: create_tree(&ui, font_source),
            ui,
            more: None,
        }
    }

    pub fn layout(&self, x: i32, y: i32, width: i32, height: i32) {
        self.ui.place(self.hwnd, x, y, width, height);
        unsafe { SendMessageW(self.hwnd, TVM_SETITEMHEIGHT, self.ui.scale(20) as WPARAM, 0) };
    }

    pub fn clear(&mut self) {
        self.more = None;
        unsafe { SendMessageW(self.hwnd, TVM_DELETEITEM, 0, TVI_ROOT) };
    }

    pub fn render(&self, tree: &Tree) -> bool {
        let index = tree.root();
        let root = self.insert_node(tree, index, TVI_ROOT, TVI_LAST);
        if root == 0 {
            return false;
        }
        self.load_children(tree, root, index);
        unsafe {
            SendMessageW(self.hwnd, TVM_EXPAND, TVE_EXPAND as WPARAM, root);
            SendMessageW(self.hwnd, TVM_SELECTITEM, TVGN_CARET as WPARAM, root);
        }
        true
    }

    pub fn notify(&mut self, lparam: LPARAM, tree: &Tree) -> LRESULT {
        if lparam == 0 {
            return 0;
        }
        let header = unsafe { &*(lparam as *const NMHDR) };
        if header.hwndFrom != self.hwnd || header.code != TVN_ITEMEXPANDINGW {
            return 0;
        }
        let expansion = unsafe { *(lparam as *const NMTREEVIEWW) };
        if expansion.action != TVE_EXPAND {
            return 0;
        }
        let item = expansion.itemNew.hItem;
        let index = expansion.itemNew.lParam;
        if index < 0 {
            // Replace the placeholder only after the native control returns from its expansion.
            self.more = Some((item, (-index - 1) as usize));
            if unsafe { PostMessageW(self.ui.hwnd(), MORE_CHILDREN, self.hwnd as WPARAM, 0) } == 0 {
                self.more = None;
                self.ui.status_error("暂时无法加载后续条目，请再试一次。");
            }
            return 1;
        }
        if index > 0 && self.related_item(TVGN_CHILD, item) == 0 {
            self.load_children(tree, item, (index - 1) as usize);
        }
        0
    }

    fn load_children(&self, tree: &Tree, parent: HTREEITEM, index: usize) {
        if let Some(child) = tree.first_child(index) {
            self.insert_batch(tree, child, parent, TVI_LAST);
        }
    }

    pub fn load_more(&mut self, tree: &Tree) {
        let Some((placeholder, index)) = self.more.take() else {
            return;
        };
        let parent = self.related_item(TVGN_PARENT, placeholder);
        if parent == 0 {
            return;
        }
        let previous = self.related_item(TVGN_PREVIOUS, placeholder);
        let after = if previous == 0 { TVI_FIRST } else { previous };
        let first = self.insert_batch(tree, index, parent, after);
        if first != 0 {
            unsafe {
                if self.related_item(TVGN_CARET, 0) == placeholder {
                    SendMessageW(self.hwnd, TVM_SELECTITEM, TVGN_CARET as WPARAM, first);
                }
                SendMessageW(self.hwnd, TVM_DELETEITEM, 0, placeholder);
            }
        }
    }

    fn insert_batch(
        &self,
        tree: &Tree,
        start: usize,
        parent: HTREEITEM,
        mut after: HTREEITEM,
    ) -> HTREEITEM {
        let mut first = 0;
        let mut next = Some(start);
        for _ in 0..CHILD_BATCH {
            let Some(index) = next else { break };
            let item = self.insert_node(tree, index, parent, after);
            if item == 0 {
                break;
            }
            if first == 0 {
                first = item;
            }
            after = item;
            next = tree.next_sibling(index);
        }
        if let Some(index) = next {
            self.insert_item(
                parent,
                after,
                "加载更多条目…",
                -((index + 1) as LPARAM),
                true,
            );
        }
        first
    }

    fn insert_node(
        &self,
        tree: &Tree,
        index: usize,
        parent: HTREEITEM,
        after: HTREEITEM,
    ) -> HTREEITEM {
        self.insert_item(
            parent,
            after,
            &tree.label(index),
            (index + 1) as LPARAM,
            tree.first_child(index).is_some(),
        )
    }

    fn insert_item(
        &self,
        parent: HTREEITEM,
        after: HTREEITEM,
        label: &str,
        index: LPARAM,
        children: bool,
    ) -> HTREEITEM {
        let mut label = ui::wide(label);
        let item = TVINSERTSTRUCTW {
            hParent: parent,
            hInsertAfter: after,
            Anonymous: TVINSERTSTRUCTW_0 {
                item: TVITEMW {
                    mask: TVIF_CHILDREN | TVIF_PARAM | TVIF_TEXT,
                    pszText: label.as_mut_ptr(),
                    cChildren: i32::from(children),
                    lParam: index,
                    ..Default::default()
                },
            },
        };
        unsafe { SendMessageW(self.hwnd, TVM_INSERTITEMW, 0, &item as *const _ as LPARAM) }
    }

    fn related_item(&self, relation: u32, item: HTREEITEM) -> HTREEITEM {
        unsafe { SendMessageW(self.hwnd, TVM_GETNEXTITEM, relation as WPARAM, item) }
    }
}

fn create_tree(ui: &Ui, font_source: HWND) -> HWND {
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_TREEVIEW_CLASSES,
        });
        let tree = CreateWindowExW(
            0,
            WC_TREEVIEWW,
            null(),
            WS_CHILD
                | WS_TABSTOP
                | TVS_HASBUTTONS
                | TVS_HASLINES
                | TVS_LINESATROOT
                | TVS_SHOWSELALWAYS,
            0,
            0,
            0,
            0,
            ui.hwnd(),
            TREE as usize as _,
            null_mut(),
            null(),
        );
        if tree.is_null() {
            return tree;
        }
        SendMessageW(tree, CCM_SETUNICODEFORMAT, 1, 0);
        SetWindowTheme(tree, ui::wide("Explorer").as_ptr(), null());
        let font = SendMessageW(font_source, WM_GETFONT, 0, 0);
        SendMessageW(tree, WM_SETFONT, font as WPARAM, 0);
        SendMessageW(
            tree,
            TVM_SETEXTENDEDSTYLE,
            TVS_EX_DOUBLEBUFFER as WPARAM,
            TVS_EX_DOUBLEBUFFER as LPARAM,
        );
        ui::style_tree(tree);
        tree
    }
}
