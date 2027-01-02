//! The size of text that a person set in Windows, under Accessibility, Text size.
//!
//! The documented way to it is the property `TextScaleFactor` of the class `UISettings`. That
//! class belongs to the newer half of Windows, so its table of calls is written out here as
//! far as it is used. Where anything is missing, the size is the ordinary one.

use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::{null, null_mut};

use windows_sys::core::{GUID, HRESULT};

use crate::version6::{call_in, Call};

/// The library that makes the classes of the newer half of Windows.
const LIBRARY: &str = "combase.dll";

/// The class with the settings of the person's windows.
const SETTINGS: &str = "Windows.UI.ViewManagement.UISettings";

/// The name of its interface `IUISettings2`, which has the size of text.
const SECOND: GUID = GUID::from_u128(0xbad82401_2721_44f9_bb91_2bb228be442f);

/// The first calls of every class: these three, and then three more that are not used here.
#[repr(C)]
struct Every {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    _add: Call,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _others: [Call; 3],
}

/// The calls of `IUISettings2`, as far as they are used.
#[repr(C)]
struct Settings2 {
    _every: Every,
    text_scale: unsafe extern "system" fn(*mut c_void, *mut f64) -> HRESULT,
}

/// The size of text in percent, from 100 to 225.
pub(crate) fn percent() -> u32 {
    factor().map_or(100, in_percent)
}

/// A factor of Windows in percent. What is no size that a person can set is the ordinary one
/// or the largest.
fn in_percent(factor: f64) -> u32 {
    if factor.is_finite() {
        (factor.clamp(1.0, 2.25) * 100.0).round() as u32
    } else {
        100
    }
}

/// The factor as Windows gives it.
fn factor() -> Option<f64> {
    // SAFETY: each call is looked up under its own name in the library that has it, and given
    // the signature that Windows' documents name.
    let (start, end, text, free, make) = unsafe {
        (
            transmute::<Call, unsafe extern "system" fn(i32) -> HRESULT>(call_in(
                LIBRARY,
                c"RoInitialize",
            )?),
            transmute::<Call, unsafe extern "system" fn()>(call_in(LIBRARY, c"RoUninitialize")?),
            transmute::<
                Call,
                unsafe extern "system" fn(*const u16, u32, *mut *mut c_void) -> HRESULT,
            >(call_in(LIBRARY, c"WindowsCreateString")?),
            transmute::<Call, unsafe extern "system" fn(*mut c_void) -> HRESULT>(call_in(
                LIBRARY,
                c"WindowsDeleteString",
            )?),
            transmute::<Call, unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT>(
                call_in(LIBRARY, c"RoActivateInstance")?,
            ),
        )
    };
    let name: Vec<u16> = SETTINGS.encode_utf16().collect();
    // SAFETY: the thread is made ready for windows, as it is, and let go again only if this
    // call was what made it ready. The text lives until it is deleted, and what was made is
    // released before the thread is let go.
    unsafe {
        let ready = start(0) >= 0;
        let mut class = null_mut();
        let mut made = null_mut();
        let factor = if text(name.as_ptr(), name.len() as u32, &mut class) >= 0 {
            let told = make(class, &mut made);
            free(class);
            (told >= 0 && !made.is_null())
                .then(|| asked(made))
                .flatten()
        } else {
            None
        };
        if ready {
            end();
        }
        factor
    }
}

/// Asks the settings for the factor, and releases them.
///
/// # Safety
///
/// `settings` is an instance of a class of Windows that nobody else holds.
unsafe fn asked(settings: *mut c_void) -> Option<f64> {
    let mut second: *mut c_void = null_mut();
    let mut factor = 0.0;
    // SAFETY: an instance begins with a pointer to the table of its calls, and each table
    // begins with the calls of `Every`. `second` is used only when the instance gave the
    // interface of that name, which has the calls of `Settings2`.
    unsafe {
        let every = *settings.cast::<*const Every>();
        let told = ((*every).query)(settings, &SECOND, &mut second);
        ((*every).release)(settings);
        if told < 0 || second.cast_const() == null() {
            return None;
        }
        let calls = *second.cast::<*const Settings2>();
        let told = ((*calls).text_scale)(second, &mut factor);
        ((*calls)._every.release)(second);
        (told >= 0).then_some(factor)
    }
}

#[cfg(test)]
mod tests {
    use super::{factor, in_percent, percent};

    #[test]
    fn a_factor_in_percent() {
        for (factor, expected) in [
            (1.0, 100),
            (1.5, 150),
            (2.25, 225),
            (0.1, 100),
            (9.0, 225),
            (f64::NAN, 100),
            (f64::INFINITY, 100),
        ] {
            assert_eq!(in_percent(factor), expected, "{factor}");
        }
    }

    /// Windows itself answers, also on a thread that was never made ready for it, and twice
    /// in a row.
    #[test]
    fn windows_tells_the_size_of_text() {
        for _ in 0..2 {
            let factor = factor().expect("Windows told no size of text");
            assert!((1.0..=2.25).contains(&factor), "{factor}");
        }
        assert!((100..=225).contains(&percent()));
    }
}
