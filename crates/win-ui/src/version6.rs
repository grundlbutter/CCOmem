//! Version 6 of Windows' common controls for a while, and calls of Windows that are looked up
//! when they are needed.

use std::ffi::{c_void, CStr};
use std::mem::size_of;
use std::ptr::{null, null_mut, without_provenance};

use windows_sys::core::{BOOL, PCWSTR};
use windows_sys::Win32::Foundation::{FreeLibrary, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

use crate::layout::wide;

/// The number of the manifest inside `shell32.dll` that names version 6 of the common
/// controls. The Windows shell shows its own windows with it. Windows does not promise this
/// number in writing. Where it is another, this crate gets no version 6 by itself: the window
/// is then shown only in a program whose own manifest names version 6, and anywhere else the
/// caller hears that no window was shown.
const SHELL_MANIFEST: usize = 124;

/// Where Windows finds a manifest, as its call `CreateActCtxW` takes it (its `ACTCTXW`).
#[repr(C)]
struct ActCtx {
    /// The size of this value, in bytes.
    size: u32,
    /// Which of the parts below are filled in.
    flags: u32,
    /// The file that holds the manifest.
    source: PCWSTR,
    processor: u16,
    language: u16,
    assembly_folder: PCWSTR,
    /// Which of the file's resources is the manifest.
    resource: PCWSTR,
    application: PCWSTR,
    module: *mut c_void,
}

/// In [`ActCtx::flags`]: `resource` is filled in.
const RESOURCE_GIVEN: u32 = 0x8;

// Four calls of Windows' kernel32. They are written out here because `windows-sys` has them
// only together with all the calls of Windows Installer, which this crate has no use for.
#[link(name = "kernel32")]
unsafe extern "system" {
    /// Reads a manifest and gives a handle to what it says, or `INVALID_HANDLE_VALUE`.
    fn CreateActCtxW(request: *const ActCtx) -> HANDLE;
    /// Puts a manifest in force for the calling thread, and gives a cookie to end that with.
    fn ActivateActCtx(context: HANDLE, cookie: *mut usize) -> BOOL;
    /// Ends what the cookie stands for, on the thread that began it.
    fn DeactivateActCtx(flags: u32, cookie: usize) -> BOOL;
    /// Gives a handle of `CreateActCtxW` back.
    fn ReleaseActCtx(context: HANDLE);
}

/// The folder of Windows' own libraries, in UTF-16 without an ending zero.
fn system_folder() -> Option<Vec<u16>> {
    let mut folder = [0u16; 260];
    // SAFETY: the call writes at most the given number of units into `folder`.
    let length = unsafe { GetSystemDirectoryW(folder.as_mut_ptr(), folder.len() as u32) };
    // Zero means that the call failed, and a length that does not fit means that the name
    // was not written.
    match length as usize {
        0 => None,
        length => folder.get(..length).map(<[u16]>::to_vec),
    }
}

/// Version 6 of Windows' common controls, in force for the thread that made this value until
/// the value is dropped.
///
/// A program usually gets version 6 by naming it in its manifest. This does the same for one
/// thread and for a while, with the manifest that Windows itself keeps in `shell32.dll`.
pub(crate) struct Version6 {
    context: HANDLE,
    cookie: usize,
}

impl Version6 {
    /// Puts version 6 in force for this thread. `None` when Windows cannot do that; the
    /// thread is then as it was.
    pub(crate) fn activate() -> Option<Version6> {
        // The file is named with its whole path, so Windows looks for it nowhere else.
        let mut source = system_folder()?;
        source.extend(wide("\\shell32.dll"));
        let request = ActCtx {
            size: size_of::<ActCtx>() as u32,
            flags: RESOURCE_GIVEN,
            source: source.as_ptr(),
            processor: 0,
            language: 0,
            assembly_folder: null(),
            // In the place of a name, Windows takes a small number as the number of a
            // resource.
            resource: without_provenance(SHELL_MANIFEST),
            application: null(),
            module: null_mut(),
        };
        // SAFETY: `request` is a whole `ACTCTXW` and says its size. The text it points to
        // ends with a zero and lives until the call returns.
        let context = unsafe { CreateActCtxW(&request) };
        if context == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut cookie = 0;
        // SAFETY: `context` was just made, and `cookie` is a place for a number.
        if unsafe { ActivateActCtx(context, &mut cookie) } == 0 {
            // SAFETY: `context` was made above and is not in force anywhere.
            unsafe { ReleaseActCtx(context) };
            return None;
        }
        Some(Version6 { context, cookie })
    }
}

impl Drop for Version6 {
    fn drop(&mut self) {
        // SAFETY: the cookie is the one Windows gave when this value put version 6 in force,
        // on this same thread: the value holds a pointer, so it cannot go to another thread.
        // Whatever was put in force after it has ended by now: Windows ends its own before a
        // call returns, and this module lets these values go in the reverse order of their
        // making. Once ended, the handle is not in force anywhere and can be given back.
        unsafe {
            DeactivateActCtx(0, self.cookie);
            ReleaseActCtx(self.context);
        }
    }
}

/// A call of Windows, of which nothing is known yet but that it is there.
pub(crate) type Call = unsafe extern "system" fn() -> isize;

/// Looks a call up in a library of Windows, by the name of the library's file.
///
/// The library is looked for in Windows' own folders only. It is looked up now, when it is
/// needed, and not named among the things the program needs to start. So a program that cannot
/// have it still starts. The library stays loaded on purpose, so the call is good for as long
/// as the program runs.
pub(crate) fn call_in(library: &str, call: &CStr) -> Option<Call> {
    let name = wide(library);
    // SAFETY: `name` ends with a zero and lives until the call returns.
    let module = unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return None;
    }
    // SAFETY: `module` is the library just loaded, and the name is a text that ends with a
    // zero.
    let found = unsafe { GetProcAddress(module, call.as_ptr().cast()) };
    if found.is_none() {
        // SAFETY: `module` was loaded above, and nothing of it is in use.
        unsafe { FreeLibrary(module) };
    }
    found
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use super::{call_in, ActCtx, Version6};

    /// Whether the thread has the common controls that bring a task dialog.
    fn has_task_dialog() -> bool {
        call_in("comctl32.dll", c"TaskDialogIndirect").is_some()
    }

    #[test]
    fn what_is_not_there_is_not_found() {
        for library in [
            "ccomem-no-such-library.dll",
            "",
            "\0",
            "no such\\folder\\x.dll",
            "kernel32.dll",
            "user32.dll",
        ] {
            assert!(
                call_in(library, c"TaskDialogIndirect").is_none(),
                "{library:?}"
            );
        }
    }

    /// This test program has no manifest, so Windows gives it the old common controls, which
    /// have no task dialog.
    #[test]
    fn without_version_6_there_is_none() {
        assert!(!has_task_dialog());
    }

    /// Version 6 is on only until its value is dropped: afterwards the thread is as it was.
    #[test]
    fn version_6_ends_when_it_is_let_go() {
        for _ in 0..3 {
            {
                let version_6 = Version6::activate();
                assert!(version_6.is_some());
                assert!(has_task_dialog());
            }
            assert!(!has_task_dialog());
        }
    }

    /// One inside another: the outer one is still on when the inner one has ended.
    #[test]
    fn version_6_twice_at_once_ends_in_order() {
        let outer = Version6::activate();
        assert!(outer.is_some());
        {
            let inner = Version6::activate();
            assert!(inner.is_some());
            assert!(has_task_dialog());
        }
        assert!(has_task_dialog());
        drop(outer);
        assert!(!has_task_dialog());
    }

    /// Version 6 is in force for one thread. A thread that was running already does not get
    /// it. (A thread that is started while it is in force would start with it: Windows hands
    /// that on. So the other thread of this test is started first.)
    #[test]
    fn version_6_is_for_its_own_thread_only() {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            let told = wait.recv();
            told.is_ok() && has_task_dialog()
        });

        let version_6 = Version6::activate();
        assert!(version_6.is_some());
        go.send(()).expect("the other thread is waiting");
        let elsewhere = other.join().expect("the other thread ended well");

        assert!(!elsewhere);
        assert!(has_task_dialog());
    }

    /// The request for a manifest is laid out as Windows reads it (its `ACTCTXW`).
    #[test]
    fn the_request_is_as_windows_reads_it() {
        let pointer = size_of::<usize>();

        assert_eq!(offset_of!(ActCtx, size), 0);
        assert_eq!(offset_of!(ActCtx, flags), 4);
        assert_eq!(offset_of!(ActCtx, source), 8);
        assert_eq!(offset_of!(ActCtx, processor), 8 + pointer);
        assert_eq!(offset_of!(ActCtx, language), 10 + pointer);
        assert_eq!(offset_of!(ActCtx, assembly_folder), 8 + 2 * pointer);
        assert_eq!(offset_of!(ActCtx, resource), 8 + 3 * pointer);
        assert_eq!(offset_of!(ActCtx, application), 8 + 4 * pointer);
        assert_eq!(offset_of!(ActCtx, module), 8 + 5 * pointer);
        assert_eq!(size_of::<ActCtx>(), 8 + 6 * pointer);
    }

    /// The names of the libraries that a program needs before it can start, read from the
    /// table of imports in its file.
    fn libraries_needed_to_start(program: &[u8]) -> Vec<String> {
        let number = |at: usize, bytes: usize| -> usize {
            let mut value = 0;
            for (place, byte) in program[at..at + bytes].iter().enumerate() {
                value |= usize::from(*byte) << (8 * place);
            }
            value
        };
        let header = number(0x3c, 4);
        assert_eq!(&program[header..header + 4], b"PE\0\0");
        let sections = number(header + 6, 2);
        let optional = header + 24;
        let directories = match number(optional, 2) {
            0x20b => optional + 112,
            0x10b => optional + 96,
            other => panic!("not a program for Windows: {other:#x}"),
        };
        let section_table = optional + number(header + 20, 2);
        // Where in the file the byte stands that will be at this address in memory.
        let in_file = |address: usize| -> usize {
            for section in 0..sections {
                let row = section_table + 40 * section;
                let (in_memory, size) = (number(row + 12, 4), number(row + 8, 4));
                if (in_memory..in_memory + size).contains(&address) {
                    return number(row + 20, 4) + address - in_memory;
                }
            }
            panic!("the address {address:#x} is in no section");
        };

        let mut names = Vec::new();
        let mut entry = in_file(number(directories + 8, 4));
        loop {
            let name = number(entry + 12, 4);
            if name == 0 {
                break;
            }
            let start = in_file(name);
            let length = program[start..]
                .iter()
                .position(|byte| *byte == 0)
                .expect("a name ends with a zero");
            names.push(String::from_utf8_lossy(&program[start..start + length]).to_lowercase());
            entry += 20;
        }
        names
    }

    /// A program that named the task dialog among the things it needs to start would not
    /// start at all where version 6 is missing. This test program, which holds all of this
    /// crate, needs nothing of the common controls to start.
    #[test]
    fn this_program_starts_without_version_6() {
        let file = std::env::current_exe().expect("this program has a file");
        let program = std::fs::read(file).expect("the file can be read");

        let needed = libraries_needed_to_start(&program);

        assert!(needed.contains(&"kernel32.dll".to_string()), "{needed:?}");
        assert!(needed.contains(&"user32.dll".to_string()), "{needed:?}");
        assert!(!needed.contains(&"comctl32.dll".to_string()), "{needed:?}");
        assert!(needed.iter().all(|name| !name.contains("comctl")));
    }
}
