//! Puts a text into the clipboard.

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
            given = !SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null();
        }
        if !given {
            GlobalFree(memory);
        }
        CloseClipboard();
        given
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED};
    use windows_sys::Win32::System::DataExchange::GetClipboardData;
    use windows_sys::Win32::System::StationsAndDesktops::{
        CreateWindowStationW, SetProcessWindowStation,
    };

    use super::*;
    use crate::desk::on_a_desk;

    /// Says to this test program that it is the one that a test has started.
    const CHILD: &str = "CCOMEM_TEST_CLIPBOARD";

    fn read() -> String {
        // SAFETY: the text in the clipboard ends with a zero and is there until the clipboard
        // is closed.
        unsafe {
            assert_ne!(OpenClipboard(null_mut()), 0);
            let memory = GetClipboardData(u32::from(CF_UNICODETEXT));
            let place = GlobalLock(memory).cast::<u16>().cast_const();
            assert!(!place.is_null());
            let end = (0..).find(|at| *place.add(*at) == 0).unwrap_or(0);
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(place, end));
            GlobalUnlock(memory);
            CloseClipboard();
            text
        }
    }

    /// Whether Windows refuses to open the clipboard, as it does while nobody is at the PC.
    fn pc_is_locked() -> bool {
        // SAFETY: both calls take no pointer, and what was opened is closed again.
        unsafe {
            let opened = OpenClipboard(null_mut()) != 0;
            let refused = !opened && GetLastError() == ERROR_ACCESS_DENIED;
            if opened {
                CloseClipboard();
            }
            refused
        }
    }

    /// A window station has a clipboard of its own. This test starts itself once more and does
    /// its work there, so that what the person at this PC has copied stays as it is.
    #[test]
    fn a_text_is_copied() {
        if std::env::var_os(CHILD).is_none() {
            let program = std::env::current_exe().expect("this program");
            let name = "clipboard::tests::a_text_is_copied";
            let child = Command::new(program)
                .args(["--exact", name, "--test-threads=1"])
                .env(CHILD, "1")
                .output()
                .expect("it starts");
            let said = String::from_utf8_lossy(&child.stdout);
            assert!(child.status.success(), "{said}");
            assert!(said.contains("1 passed"), "{said}");
            return;
        }
        const ALL: u32 = 0x1000_0000;
        // SAFETY: no name and no rules of access are given, which Windows allows. This program
        // ends after this test, and its window station with it.
        unsafe {
            let station = CreateWindowStationW(null(), 0, ALL, null());
            assert!(!station.is_null(), "Windows made no window station");
            assert_ne!(SetProcessWindowStation(station), 0);
        }
        on_a_desk(|| {
            if pc_is_locked() {
                // Windows gives the clipboard to nobody then, and it was not wanted here.
                assert!(!copy(null_mut(), "First"));
                assert!(std::env::var_os("CI").is_none(), "this was not tried");
                return println!("This PC is locked: unlock it, and run this test again.");
            }
            assert!(copy(null_mut(), "First"));
            assert_eq!(read(), "First");
            assert!(copy(null_mut(), "One & two\nThree\r\nFo\0ur"));
            assert_eq!(read(), "One & two\r\nThree\r\nFour");
        });
    }
}
