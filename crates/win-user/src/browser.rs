//! Opening the person's own browser.

use crate::{last_error, Error, Result};
use std::ptr::null;
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const CALL: &str = "ShellExecuteExW";

/// The most characters of an address that is opened. The program's own are
/// far shorter.
const LONGEST: usize = 2048;

/// Windows' COM library, ready for this thread. Dropping this lets go of it.
pub(crate) struct Com(bool);

impl Com {
    pub(crate) fn start() -> Com {
        // SAFETY: the first argument must be null, and a success is balanced by the one call in `drop`, on the same thread.
        let status = unsafe {
            CoInitializeEx(
                null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        // A refusal means that the thread has it ready in another way already.
        Com(status >= 0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: the start on this thread succeeded, and this ends it once.
            unsafe { CoUninitialize() };
        }
    }
}

/// Whether a text is a web address that may be given to Windows' "open",
/// which would start a program just as well: it begins with `https://`, or
/// with `http://` and a name of this PC, and holds only the characters that
/// an address is written with.
fn is_web_address(address: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-._~:/?#[]&=%".contains(&byte);
    let on_this_pc = ["127.0.0.1", "[::1]", "localhost"].iter().any(|host| {
        address
            .strip_prefix("http://")
            .and_then(|rest| rest.strip_prefix(host))
            .is_some_and(|rest| rest.starts_with([':', '/']))
    });
    let secure = address.strip_prefix("https://").is_some_and(|rest| {
        rest.starts_with(|first: char| first.is_ascii_alphanumeric() || first == '[')
    });
    (secure || on_this_pc) && address.len() <= LONGEST && address.bytes().all(plain)
}

/// Opens an address of a site in the person's usual browser, as a click on a
/// link does. Windows shows no window of its own when it cannot.
///
/// Anything that is not plainly a web address is refused before Windows is
/// asked. No error holds the address.
pub fn open_browser(address: &str) -> Result<()> {
    if !is_web_address(address) {
        return Err(Error::Input { call: CALL });
    }
    open(address)
}

/// Opens the page of Windows' own settings where a person sets the clock.
pub fn open_time_settings() -> Result<()> {
    open("ms-settings:dateandtime")
}

/// Has Windows open this. Only what the two above give it gets here.
fn open(address: &str) -> Result<()> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
    let (verb, file) = (wide("open"), wide(address));
    let _com = Com::start();
    let mut order = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: `order` has its own size in it, both texts end with a zero and live until after the call, and every other pointer is null.
    if unsafe { ShellExecuteExW(&mut order) } == 0 {
        return Err(last_error(CALL));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_web_address, open_browser, CALL};
    use crate::Error;

    // No test opens a browser, so only the check before the call is tested.

    #[test]
    fn web_addresses_are_taken() {
        for address in [
            "https://example.com/link#v=1&key=a-b_c&state=d&port=50123&path=e&name=My%20PC",
            "https://example.com:8443/cco/link/back#v=1&key=a&back=b",
            "https://[::1]:8443/link",
            "http://127.0.0.1:8080/link#v=1",
            "http://localhost/link",
            "http://[::1]:8080/link",
        ] {
            assert!(is_web_address(address), "{address}");
        }
    }

    #[test]
    fn everything_else_is_refused() {
        let long = format!("https://example.com/{}", "a".repeat(2048));
        for address in [
            "",
            "notepad.exe",
            "file:///a.exe",
            "\\\\example.com\\a.exe",
            "HTTPS://example.com",
            "https://",
            "https:///a",
            "http://example.com",
            "http://127.0.0.1.example.com",
            "http://localhostile.example.com/",
            "http://127.0.0.1@example.com/",
            "https://example.com/a b",
            "https://example.com/\"a",
            "https://example.com/\0",
            "https://example.com/\u{e9}",
            "https://example.com\\a",
            long.as_str(),
        ] {
            assert_eq!(
                open_browser(address),
                Err(Error::Input { call: CALL }),
                "{address:?}"
            );
        }
    }
}
