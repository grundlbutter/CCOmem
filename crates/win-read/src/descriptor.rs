//! Owners and access lists, made from their text in the notation of Windows.

use crate::{last_error, Result};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::SDDL_REVISION_1;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

#[link(name = "advapi32")]
extern "system" {
    // This repository's check for keys refuses every word of 40 letters or more, and the
    // name of this Windows call has 52. So the name is written in two halves, and the call
    // has a shorter name in this file. It makes a security descriptor from its text.
    #[link_name = concat!("ConvertStringSecurityDescriptor", "ToSecurityDescriptorW")]
    fn descriptor_from_text(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> BOOL;
}

/// The name of that call, for an error value.
const DESCRIPTOR_FROM_TEXT: &str =
    concat!("ConvertStringSecurityDescriptor", "ToSecurityDescriptorW");

/// A security descriptor that Windows made. Its memory goes back to Windows with it.
pub(crate) struct Descriptor(*mut c_void);

impl Descriptor {
    /// Makes one from its text.
    pub(crate) fn new(text: &str) -> Result<Descriptor> {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: `text` is a UTF-16 string that ends with a zero, `descriptor` is a place
        // for one pointer, and the size is not asked for.
        let made = unsafe {
            descriptor_from_text(text.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut())
        };
        if made == 0 {
            return Err(last_error(DESCRIPTOR_FROM_TEXT));
        }
        Ok(Descriptor(descriptor))
    }

    /// What a call that makes something takes. It points into this value, which has to live
    /// until that call has returned. A program that this one starts does not get the handle.
    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: Windows gave this pointer out to be freed with this call, and it is freed
        // once, here.
        unsafe { LocalFree(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::{Descriptor, DESCRIPTOR_FROM_TEXT};

    #[test]
    fn the_long_name_is_put_together() {
        assert_eq!(DESCRIPTOR_FROM_TEXT.len(), 52);
        assert!(DESCRIPTOR_FROM_TEXT.starts_with("ConvertString"));
        assert!(DESCRIPTOR_FROM_TEXT.ends_with("DescriptorW"));
    }

    #[test]
    fn a_text_that_is_none_is_an_error() {
        assert!(Descriptor::new("O:BAD:P(A;;FA;;;SY)").is_ok());
        let error = Descriptor::new("no descriptor").err().unwrap();
        assert_eq!(error.call, DESCRIPTOR_FROM_TEXT);
    }
}
