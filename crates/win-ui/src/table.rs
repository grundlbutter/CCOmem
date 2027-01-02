//! Windows' own control for rows in columns. The list of the pages is one, with a single column
//! and without boxes, and so are the characters, with a box in front of each.

use std::mem::transmute;
use std::ptr::null;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::UI::Controls::{
    HIMAGELIST, ILC_COLOR, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_PARAM, LVIF_STATE, LVIF_TEXT,
    LVIR_BOUNDS, LVIS_FOCUSED, LVIS_SELECTED, LVIS_STATEIMAGEMASK, LVITEMW, LVM_DELETEALLITEMS,
    LVM_GETITEMRECT, LVM_GETITEMSTATE, LVM_GETITEMW, LVM_GETNEXTITEM, LVM_INSERTCOLUMNW,
    LVM_INSERTITEMW, LVM_SETBKCOLOR, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE,
    LVM_SETIMAGELIST, LVM_SETITEMSTATE, LVM_SETITEMTEXTW, LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR,
    LVNI_FOCUSED, LVNI_SELECTED, LVSIL_SMALL, LVS_EX_CHECKBOXES, LVS_EX_DOUBLEBUFFER,
    LVS_EX_FULLROWSELECT, LVS_EX_LABELTIP, NMLISTVIEW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use crate::layout::wide;
use crate::paint::Paint;
use crate::place::{Ground, Ink, Table};
use crate::version6::{call_in, Call};

/// Sends a message that carries a number, or a pointer that lives until the call returns.
fn send(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> isize {
    // SAFETY: every caller in this file gives a window that is such a control, and with each
    // message what Windows wants there. It keeps none of the pointers.
    unsafe { SendMessageW(window, message, first, second) }
}

/// Sets what such a control can do. With `boxes` each row has a box.
pub(crate) fn begin(window: HWND, boxes: bool) {
    let boxes = if boxes { LVS_EX_CHECKBOXES } else { 0 };
    let all = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP | boxes;
    send(
        window,
        LVM_SETEXTENDEDLISTVIEWSTYLE,
        all as usize,
        all as isize,
    );
}

/// Gives the control the colours of its window, and the looks of the lists that Windows shows
/// itself.
pub(crate) fn dress(window: HWND, paint: &Paint, ground: Ground) {
    type SetWindowTheme = unsafe extern "system" fn(HWND, PCWSTR, PCWSTR) -> i32;
    if let Some(found) = call_in("uxtheme.dll", c"SetWindowTheme") {
        // With a contrast theme the control keeps the colours that Windows gives it.
        let name = wide("Explorer");
        let name = if paint.contrast() {
            null()
        } else {
            name.as_ptr()
        };
        // SAFETY: the function was looked up under its name, so it has this signature. The
        // name is null or ends with a zero, and Windows copies it.
        unsafe { transmute::<Call, SetWindowTheme>(found)(window, name, null()) };
    }
    let (ground, ink) = (
        paint.ground(ground) as isize,
        paint.ink(Ink::Plain) as isize,
    );
    send(window, LVM_SETBKCOLOR, 0, ground);
    send(window, LVM_SETTEXTBKCOLOR, 0, ground);
    send(window, LVM_SETTEXTCOLOR, 0, ink);
}

/// Makes each row `tall` pixels high. Such a control has no number for it: it makes its rows as
/// high as the pictures in them, so it is given an empty row of pictures of that height. They
/// are `side` pixels wide, and the text begins right of them.
pub(crate) fn set_row_tall(window: HWND, side: i32, tall: i32) {
    type Create = unsafe extern "system" fn(i32, i32, u32, i32, i32) -> HIMAGELIST;
    type Destroy = unsafe extern "system" fn(HIMAGELIST) -> i32;
    let create = call_in("comctl32.dll", c"ImageList_Create");
    let destroy = call_in("comctl32.dll", c"ImageList_Destroy");
    let (Some(create), Some(destroy)) = (create, destroy) else {
        return;
    };
    // SAFETY: both functions were looked up under their names, so they have these signatures.
    // The control owns the pictures from now on and lets them go with itself. Those that it had
    // before come back, and nobody uses them any more.
    unsafe {
        let pictures = transmute::<Call, Create>(create)(side.max(1), tall.max(1), ILC_COLOR, 1, 1);
        let before = send(window, LVM_SETIMAGELIST, LVSIL_SMALL as usize, pictures);
        if before != 0 {
            transmute::<Call, Destroy>(destroy)(before);
        }
    }
}

/// The number that the control keeps for a box that is ticked, and for one that is not.
fn box_state(ticked: bool) -> u32 {
    if ticked {
        2 << 12
    } else {
        1 << 12
    }
}

fn set_state(window: HWND, row: usize, state: u32, mask: u32) {
    let item = LVITEMW {
        state,
        stateMask: mask,
        ..LVITEMW::default()
    };
    send(
        window,
        LVM_SETITEMSTATE,
        row,
        (&raw const item).addr() as isize,
    );
}

fn set_cell(window: HWND, row: usize, column: usize, text: &str) {
    let mut text = wide(text);
    let item = LVITEMW {
        iSubItem: column as i32,
        pszText: text.as_mut_ptr(),
        ..LVITEMW::default()
    };
    send(
        window,
        LVM_SETITEMTEXTW,
        row,
        (&raw const item).addr() as isize,
    );
}

/// Shows `new` in a control that shows `old`, and touches nothing that is right already. The
/// boxes stand as `new` says, whatever a person did to them.
pub(crate) fn fill(window: HWND, old: Option<&Table>, new: &Table) {
    for (at, (head, width)) in new.heads.iter().enumerate() {
        match old.and_then(|old| old.heads.get(at)) {
            None => {
                let mut head = wide(head);
                let column = LVCOLUMNW {
                    mask: LVCF_TEXT | LVCF_WIDTH,
                    cx: *width,
                    pszText: head.as_mut_ptr(),
                    ..LVCOLUMNW::default()
                };
                let column = (&raw const column).addr() as isize;
                send(window, LVM_INSERTCOLUMNW, at, column);
            }
            Some((_, before)) if before != width => {
                send(window, LVM_SETCOLUMNWIDTH, at, *width as isize);
            }
            Some(_) => {}
        }
    }
    if old.is_none_or(|old| old.row_tall != new.row_tall) {
        set_row_tall(window, 1, new.row_tall);
    }
    let same_rows = old.is_some_and(|old| {
        let about = |table: &Table| table.rows.iter().map(|row| row.about).collect::<Vec<_>>();
        about(old) == about(new)
    });
    if same_rows {
        let old = old.map(|old| old.rows.as_slice()).unwrap_or_default();
        for (at, (old, new)) in old.iter().zip(&new.rows).enumerate() {
            for (column, cell) in new.cells.iter().enumerate() {
                if old.cells.get(column) != Some(cell) {
                    set_cell(window, at, column, cell);
                }
            }
            if ticked(window, at) != new.ticked {
                set_state(window, at, box_state(new.ticked), LVIS_STATEIMAGEMASK);
            }
        }
        return;
    }
    // Who had the keyboard keeps it, wherever the row stands now.
    let focused = marked(window, LVNI_FOCUSED).and_then(|row| about(window, row));
    let selected = marked(window, LVNI_SELECTED).and_then(|row| about(window, row));
    send(window, LVM_DELETEALLITEMS, 0, 0);
    for (at, row) in new.rows.iter().enumerate() {
        let item = LVITEMW {
            mask: LVIF_PARAM,
            iItem: at as i32,
            lParam: row.about as isize,
            ..LVITEMW::default()
        };
        send(
            window,
            LVM_INSERTITEMW,
            0,
            (&raw const item).addr() as isize,
        );
        for (column, cell) in row.cells.iter().enumerate() {
            set_cell(window, at, column, cell);
        }
        set_state(window, at, box_state(row.ticked), LVIS_STATEIMAGEMASK);
    }
    let place = |about: Option<u64>| new.rows.iter().position(|row| Some(row.about) == about);
    set_state(
        window,
        place(focused).unwrap_or(0),
        LVIS_FOCUSED,
        LVIS_FOCUSED,
    );
    if let Some(row) = place(selected) {
        set_state(window, row, LVIS_SELECTED, LVIS_SELECTED);
    }
}

/// The names of the pages, in a control with one column.
pub(crate) fn fill_names(window: HWND, old: &[String], new: &[String], width: i32) {
    if old.is_empty() {
        let column = LVCOLUMNW {
            mask: LVCF_WIDTH,
            cx: width,
            ..LVCOLUMNW::default()
        };
        send(
            window,
            LVM_INSERTCOLUMNW,
            0,
            (&raw const column).addr() as isize,
        );
    } else {
        send(window, LVM_SETCOLUMNWIDTH, 0, width as isize);
    }
    for (at, name) in new.iter().enumerate() {
        match old.get(at) {
            None => {
                let mut name = wide(name);
                let item = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: at as i32,
                    pszText: name.as_mut_ptr(),
                    ..LVITEMW::default()
                };
                let item = (&raw const item).addr() as isize;
                send(window, LVM_INSERTITEMW, 0, item);
            }
            Some(before) if before != name => set_cell(window, at, 0, name),
            Some(_) => {}
        }
    }
}

/// Selects one row, and no other.
pub(crate) fn select(window: HWND, row: usize) {
    let both = LVIS_SELECTED | LVIS_FOCUSED;
    set_state(window, row, both, both);
}

/// The row that is selected.
pub(crate) fn selected(window: HWND) -> Option<usize> {
    marked(window, LVNI_SELECTED)
}

fn marked(window: HWND, what: u32) -> Option<usize> {
    usize::try_from(send(window, LVM_GETNEXTITEM, usize::MAX, what as isize)).ok()
}

/// The row that the keyboard is at, where it begins in the control, and how high it is.
pub(crate) fn focused_row(window: HWND) -> Option<(usize, i32, i32)> {
    let row = marked(window, LVNI_FOCUSED)?;
    let place = place_of(window, row)?;
    Some((row, place.top, place.bottom - place.top))
}

/// Where a row stands in the control.
fn place_of(window: HWND, row: usize) -> Option<RECT> {
    let mut place = RECT {
        left: LVIR_BOUNDS as i32,
        ..RECT::default()
    };
    let place_at = (&raw mut place).addr() as isize;
    (send(window, LVM_GETITEMRECT, row, place_at) != 0).then_some(place)
}

/// Whether the box of this row is ticked.
pub(crate) fn ticked(window: HWND, row: usize) -> bool {
    let state = send(window, LVM_GETITEMSTATE, row, LVIS_STATEIMAGEMASK as isize);
    state as u32 & LVIS_STATEIMAGEMASK == box_state(true)
}

fn about(window: HWND, row: usize) -> Option<u64> {
    let mut item = LVITEMW {
        mask: LVIF_PARAM,
        iItem: row as i32,
        ..LVITEMW::default()
    };
    let got = send(window, LVM_GETITEMW, 0, (&raw mut item).addr() as isize);
    (got != 0).then_some(item.lParam as u64)
}

/// The text of a row itself, which stands in the first column.
#[cfg(test)]
pub(crate) fn name_of(window: HWND, row: usize) -> String {
    let mut text = [0u16; 64];
    let mut item = LVITEMW {
        mask: LVIF_TEXT,
        iItem: row as i32,
        pszText: text.as_mut_ptr(),
        cchTextMax: text.len() as i32,
        ..LVITEMW::default()
    };
    send(window, LVM_GETITEMW, 0, (&raw mut item).addr() as isize);
    let end = text.iter().position(|unit| *unit == 0).unwrap_or(0);
    String::from_utf16_lossy(&text[..end])
}

#[cfg(test)]
/// The last row of pixels that the rows of the control take.
pub(crate) fn rows_bottom(window: HWND, rows: usize) -> i32 {
    place_of(window, rows.saturating_sub(1)).map_or(0, |place| place.bottom)
}

/// What the control tells of one of its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Told {
    /// The box of the row about this was ticked, or its tick was taken away.
    Ticked { about: u64, on: bool },
    /// This row was selected.
    Selected(usize),
}

/// What a person did, from what the control told with `LVN_ITEMCHANGED`.
pub(crate) fn told(change: &NMLISTVIEW) -> Option<Told> {
    if change.uChanged & LVIF_STATE == 0 {
        return None;
    }
    let boxes = |state: u32| state & LVIS_STATEIMAGEMASK;
    let (old, new) = (boxes(change.uOldState), boxes(change.uNewState));
    if old != 0 && new != 0 && old != new {
        return Some(Told::Ticked {
            about: change.lParam as u64,
            on: new == box_state(true),
        });
    }
    let selected = |state: u32| state & LVIS_SELECTED != 0;
    let row = usize::try_from(change.iItem).ok()?;
    (selected(change.uNewState) && !selected(change.uOldState)).then_some(Told::Selected(row))
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::Controls::{LVIF_STATE, LVIF_TEXT, NMLISTVIEW};

    use super::{box_state, told, Told};

    #[test]
    fn only_what_a_person_changed_is_told() {
        let change = |what, old, new| NMLISTVIEW {
            iItem: 3,
            uChanged: what,
            uOldState: old,
            uNewState: new,
            lParam: -1,
            ..NMLISTVIEW::default()
        };
        let (off, on) = (box_state(false), box_state(true));
        let about = u64::MAX;

        let ticked = Some(Told::Ticked { about, on: true });
        assert_eq!(told(&change(LVIF_STATE, off, on)), ticked);
        let empty = Some(Told::Ticked { about, on: false });
        assert_eq!(told(&change(LVIF_STATE, on, off)), empty);
        // A new row gets its box: that is no answer.
        assert_eq!(told(&change(LVIF_STATE, 0, on)), None);
        assert_eq!(told(&change(LVIF_TEXT, off, on)), None);
        // 2 is selected, 1 has the keyboard.
        let selected = Some(Told::Selected(3));
        assert_eq!(told(&change(LVIF_STATE, 0, 3)), selected);
        assert_eq!(told(&change(LVIF_STATE, 1, 1)), None);
        assert_eq!(told(&change(LVIF_STATE, 2, 0)), None);
    }
}
