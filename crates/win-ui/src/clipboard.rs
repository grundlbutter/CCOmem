//! Puts a text into the clipboard.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

/// Puts a text into the clipboard for `window`. Gives whether that worked: another program may
/// have the clipboard at this moment.
pub(crate) fn copy(window: HWND, text: &str) -> bool {
    // In the clipboard the lines end as in a file of Windows, and the text with a zero.
    let lines = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let units: Vec<u16> = lines
        .encode_utf16()
        .filter(|unit| *unit != 0)
        .chain([0])
        .collect();
    // SAFETY: the memory has room for all of `units`, and only this program knows it until it
    // is given to the clipboard. Windows owns it then, and else it is let go here.
    unsafe {
        if OpenClipboard(window) == 0 {
            return false;
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units.as_slice()));
        let place = GlobalLock(memory).cast::<u16>();
        let mut given = false;
        if !place.is_null() {
            place.copy_from_nonoverlapping(units.as_ptr(), units.len());
            GlobalUnlock(memory);
            given = SetClipboardData(u32::from(CF_UNICODETEXT), memory) != null_mut();
        }
        if !given {
            GlobalFree(memory);
        }
        CloseClipboard();
        given
    }
}
