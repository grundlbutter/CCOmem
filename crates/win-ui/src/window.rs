//! The Windows calls of the window: asking whether a window can be seen at all, getting the
//! task dialog, and showing it.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut, without_provenance};

use windows_sys::core::{BOOL, HRESULT, PCWSTR};
use windows_sys::Win32::Foundation::{FreeLibrary, HANDLE, INVALID_HANDLE_VALUE, S_OK};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    GetProcessWindowStation, GetUserObjectInformationW, HWINSTA, UOI_FLAGS, USEROBJECTFLAGS,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::UI::Controls::{TASKDIALOGCONFIG, TASKDIALOG_BUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::WSF_VISIBLE;

use crate::layout::{wide, Layout, Pressed};
use crate::UiError;

/// The library of Windows' common controls. Windows has it in several versions, and which one
/// a program gets under this name depends on the manifest that is in force.
const COMMON_CONTROLS: &str = "comctl32.dll";

/// The number of the manifest inside `shell32.dll` that names version 6 of the common
/// controls. The Windows shell shows its own windows with it. Windows does not promise this
/// number in writing. Where it is another, this crate gets no version 6 by itself: the window
/// is then shown only in a program whose own manifest names version 6, and anywhere else the
/// caller hears that no window was shown.
const SHELL_MANIFEST: usize = 124;

/// Whether this process has a desktop that a person can see, so that a window it shows can be
/// seen and answered.
///
/// A program that a person starts at their screen has one. A service has none, and neither
/// has a program that runs in a session without a screen. Where Windows does not say, the
/// answer is no.
pub fn can_show_window() -> bool {
    // SAFETY: the call takes nothing. The handle it gives belongs to the process and is not
    // to be closed.
    is_visible(unsafe { GetProcessWindowStation() })
}

/// Whether what is shown on this window station can be seen. Each session has one such
/// station, the one of its screen, keyboard and mouse. Where Windows does not say, as for a
/// handle that is no window station, the answer is no.
fn is_visible(station: HWINSTA) -> bool {
    let mut flags = USEROBJECTFLAGS::default();
    let mut needed = 0;
    // SAFETY: Windows checks the handle itself and refuses one it does not know. Asked for
    // `UOI_FLAGS`, it writes one `USEROBJECTFLAGS`: `flags` is one, and its size is passed.
    // `needed` is a place for a number.
    let told = unsafe {
        GetUserObjectInformationW(
            station,
            UOI_FLAGS,
            (&raw mut flags).cast(),
            size_of::<USEROBJECTFLAGS>() as u32,
            &mut needed,
        )
    };
    told != 0 && flags.dwFlags & WSF_VISIBLE as u32 != 0
}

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
struct Version6 {
    context: HANDLE,
    cookie: usize,
}

impl Version6 {
    /// Puts version 6 in force for this thread. `None` when Windows cannot do that; the
    /// thread is then as it was.
    fn activate() -> Option<Version6> {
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

/// The call of Windows that shows a task dialog and waits until it is closed.
type TaskDialogIndirect =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// Looks the task dialog up in a library of Windows, by the name of the library's file.
///
/// The library is looked for in Windows' own folders only. It is looked up now, when it is
/// needed, and not named among the things the program needs to start. So a program that
/// cannot have the task dialog still starts, and hears [`UiError::NoTaskDialog`] here.
fn task_dialog_in(library: &str) -> Result<TaskDialogIndirect, UiError> {
    let name = wide(library);
    // SAFETY: `name` ends with a zero and lives until the call returns.
    let module = unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(UiError::NoTaskDialog);
    }
    // SAFETY: `module` is the library just loaded, and the name is a text that ends with a
    // zero.
    let found = unsafe { GetProcAddress(module, c"TaskDialogIndirect".as_ptr().cast()) };
    let Some(function) = found else {
        // SAFETY: `module` was loaded above, and nothing of it is in use.
        unsafe { FreeLibrary(module) };
        return Err(UiError::NoTaskDialog);
    };
    // The library stays loaded on purpose, so the function is good for as long as the program
    // runs.
    //
    // SAFETY: one kind of function pointer becomes another, which changes nothing by itself.
    // Whether the function has this signature is for the one who calls it to say.
    Ok(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, TaskDialogIndirect>(function)
    })
}

/// The texts of a window as Windows reads them: each in UTF-16 and ended by a zero.
struct Wide {
    title: Vec<u16>,
    main_line: Vec<u16>,
    content: Vec<u16>,
    box_words: Vec<u16>,
    footer: Vec<u16>,
    buttons: [Vec<u16>; 2],
}

impl Wide {
    fn of(layout: &Layout) -> Wide {
        let [(_, agree), (_, cancel)] = &layout.buttons;
        Wide {
            title: wide(&layout.title),
            main_line: wide(&layout.main_line),
            content: wide(&layout.content),
            box_words: wide(&layout.box_words),
            footer: wide(&layout.footer),
            buttons: [wide(agree), wide(cancel)],
        }
    }
}

/// The two buttons as Windows takes them. They point into `wide`.
fn buttons(layout: &Layout, wide: &Wide) -> [TASKDIALOG_BUTTON; 2] {
    let [(agree, _), (cancel, _)] = &layout.buttons;
    let [agree_words, cancel_words] = &wide.buttons;
    [
        TASKDIALOG_BUTTON {
            nButtonID: *agree,
            pszButtonText: agree_words.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: *cancel,
            pszButtonText: cancel_words.as_ptr(),
        },
    ]
}

/// The whole request for the task dialog. It points into `wide` and `buttons`.
fn config(layout: &Layout, wide: &Wide, buttons: &[TASKDIALOG_BUTTON; 2]) -> TASKDIALOGCONFIG {
    TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: layout.flags,
        pszWindowTitle: wide.title.as_ptr(),
        pszMainInstruction: wide.main_line.as_ptr(),
        pszContent: wide.content.as_ptr(),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: layout.default_button,
        pszVerificationText: wide.box_words.as_ptr(),
        pszFooter: wide.footer.as_ptr(),
        cxWidth: layout.width,
        // All the rest stays empty: no owner, no button of Windows' own, no picture, no choice
        // among several, no part that folds away, and nothing of this program that Windows
        // calls while the window is open.
        ..TASKDIALOGCONFIG::default()
    }
}

/// Shows the window and waits until the person has ended it.
pub(crate) fn show(layout: &Layout) -> Result<Pressed, UiError> {
    let wide = Wide::of(layout);
    let buttons = buttons(layout, &wide);
    let config = config(layout, &wide, &buttons);
    // SAFETY: every pointer in `config` is null or points into `wide` or `buttons`, which
    // live until this function returns. Every text in `wide` ends with a zero, and the number
    // of buttons is the one `config` says. Windows is given nothing to call.
    unsafe { run(&config) }
}

/// Asks Windows for the task dialog that `config` describes, and waits until it is closed.
///
/// # Safety
///
/// Windows must be able to read `config` until this function returns. Each pointer in it is
/// null, or points to what a task dialog expects in that place: a text that ends with a zero,
/// or as many buttons as `config` says. A function it gives Windows to call must be one that
/// can be called on this thread while the window is open.
unsafe fn run(config: &TASKDIALOGCONFIG) -> Result<Pressed, UiError> {
    // Version 6 stays in force until the window is closed. If it could not be put in force,
    // the program may still have it by its own manifest, so the lookup decides.
    let _version_6 = Version6::activate();
    let task_dialog = task_dialog_in(COMMON_CONTROLS)?;
    let mut button = 0;
    let mut box_ticked: BOOL = 0;
    // SAFETY: the function was looked up under the name of the task dialog in the library of
    // the common controls, so it has this signature. The caller vouches for `config`. The two
    // places for answers live until the call returns. The place for a choice among several,
    // which this window does not offer, may be null.
    let result = unsafe { task_dialog(config, &mut button, null_mut(), &mut box_ticked) };
    if result != S_OK {
        return Err(UiError::Windows {
            code: result as u32,
        });
    }
    Ok(Pressed {
        button,
        box_ticked: box_ticked != 0,
    })
}

/// Shows the window as [`show`] does, and lets the dialog's own timer press Cancel once the
/// window has been open for `after_ms` milliseconds.
///
/// It exists only in tests, for the one test that opens the window. Cancel is all it can
/// press.
#[cfg(test)]
pub(crate) fn show_then_cancel(layout: &Layout, after_ms: u32) -> Result<Pressed, UiError> {
    use windows_sys::Win32::UI::Controls::TDF_CALLBACK_TIMER;

    let wide = Wide::of(layout);
    let buttons = buttons(layout, &wide);
    let mut config = config(layout, &wide, &buttons);
    config.dwFlags = layout.flags | TDF_CALLBACK_TIMER;
    config.pfCallback = Some(cancel_when_time_is_up);
    config.lpCallbackData = after_ms as isize;
    // SAFETY: as in `show`. The function that Windows is given to call does nothing but send
    // one message to the window it is called for.
    unsafe { run(&config) }
}

/// What Windows calls while the window of [`show_then_cancel`] is open. About five times a
/// second it is told for how long the window has been open, and once that is long enough it
/// presses Cancel.
#[cfg(test)]
unsafe extern "system" fn cancel_when_time_is_up(
    window: windows_sys::Win32::Foundation::HWND,
    message: u32,
    open_for_ms: usize,
    _: isize,
    after_ms: isize,
) -> HRESULT {
    use windows_sys::Win32::UI::Controls::{TDM_CLICK_BUTTON, TDN_TIMER};
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

    if message == TDN_TIMER as u32 && open_for_ms as isize >= after_ms {
        // SAFETY: `window` is the dialog that Windows is calling for, which is open during
        // this call.
        unsafe {
            SendMessageW(
                window,
                TDM_CLICK_BUTTON as u32,
                crate::layout::CANCEL as usize,
                0,
            )
        };
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of, size_of_val};
    use std::ptr::{null, null_mut};

    use ccomem_notice::notice;
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseWindowStation, CreateWindowStationW, GetProcessWindowStation,
        GetUserObjectInformationW, UOI_NAME,
    };
    use windows_sys::Win32::UI::Controls::TASKDIALOGCONFIG;

    use super::{
        buttons, can_show_window, config, is_visible, run, task_dialog_in, ActCtx, Version6, Wide,
        COMMON_CONTROLS,
    };
    use crate::layout::{layout, Layout};
    use crate::UiError;

    /// Every way the box and the word "again" can be set.
    const BOX_AND_AGAIN: [(bool, bool); 4] =
        [(false, false), (false, true), (true, false), (true, true)];

    fn window(share_now: bool, again: bool) -> Layout {
        let notice = notice("example.com").expect("a good name for a site");
        layout(&notice, share_now, again).expect("a notice the window can show")
    }

    /// The name of the window station of this process, asked from Windows in another way
    /// than `can_show_window` asks.
    fn station_name() -> String {
        let mut name = [0u16; 256];
        let mut needed = 0u32;
        // SAFETY: the first call takes nothing, and its handle is not to be closed. The second
        // writes at most the given number of bytes into `name`, and a number into `needed`.
        let told = unsafe {
            GetUserObjectInformationW(
                GetProcessWindowStation(),
                UOI_NAME,
                name.as_mut_ptr().cast(),
                size_of_val(&name) as u32,
                &mut needed,
            )
        };
        assert_ne!(
            told, 0,
            "Windows did not tell the name of the window station"
        );
        let end = name
            .iter()
            .position(|unit| *unit == 0)
            .expect("a name ends with a zero");
        String::from_utf16_lossy(&name[..end])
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

    #[test]
    fn windows_gets_each_text_whole() {
        for (share_now, again) in BOX_AND_AGAIN {
            let layout = window(share_now, again);
            let wide = Wide::of(&layout);
            let pairs = [
                (&wide.title, &layout.title),
                (&wide.main_line, &layout.main_line),
                (&wide.content, &layout.content),
                (&wide.box_words, &layout.box_words),
                (&wide.footer, &layout.footer),
                (&wide.buttons[0], &layout.buttons[0].1),
                (&wide.buttons[1], &layout.buttons[1].1),
            ];

            for (units, text) in pairs {
                let (zero, rest) = units.split_last().expect("at least the ending zero");
                assert_eq!(*zero, 0, "{text:?}");
                assert!(!rest.contains(&0), "{text:?}");
                assert_eq!(
                    String::from_utf16(rest).ok().as_deref(),
                    Some(text.as_str())
                );
            }
        }
    }

    #[test]
    fn windows_gets_the_two_buttons() {
        let layout = window(false, false);
        let wide = Wide::of(&layout);

        let buttons = buttons(&layout, &wide);

        assert_eq!({ buttons[0].nButtonID }, 100);
        assert_eq!({ buttons[0].pszButtonText }, wide.buttons[0].as_ptr());
        assert_eq!({ buttons[1].nButtonID }, 2);
        assert_eq!({ buttons[1].pszButtonText }, wide.buttons[1].as_ptr());
    }

    #[test]
    fn windows_gets_what_the_layout_says() {
        for (share_now, again) in BOX_AND_AGAIN {
            let layout = window(share_now, again);
            let wide = Wide::of(&layout);
            let buttons = buttons(&layout, &wide);

            let config = config(&layout, &wide, &buttons);

            assert_eq!({ config.cbSize } as usize, size_of::<TASKDIALOGCONFIG>());
            assert_eq!({ config.dwFlags }, layout.flags);
            assert_eq!({ config.pszWindowTitle }, wide.title.as_ptr());
            assert_eq!({ config.pszMainInstruction }, wide.main_line.as_ptr());
            assert_eq!({ config.pszContent }, wide.content.as_ptr());
            assert_eq!({ config.pszVerificationText }, wide.box_words.as_ptr());
            assert_eq!({ config.pszFooter }, wide.footer.as_ptr());
            assert_eq!({ config.cButtons }, 2);
            assert_eq!({ config.pButtons }, buttons.as_ptr());
            assert_eq!({ config.nDefaultButton }, 2);
            assert_eq!({ config.cxWidth }, 240);
        }
    }

    /// The ticked box is the only thing that differs in what Windows is asked.
    #[test]
    fn windows_is_asked_for_these_switches() {
        let asked = |share_now, again| {
            let layout = window(share_now, again);
            let wide = Wide::of(&layout);
            let buttons = buttons(&layout, &wide);
            config(&layout, &wide, &buttons).dwFlags
        };

        assert_eq!(asked(false, false), 0x8);
        assert_eq!(asked(true, false), 0x8);
        assert_eq!(asked(false, true), 0x8);
        assert_eq!(asked(true, true), 0x108);
    }

    /// No owner, no button of Windows' own, no picture, no choice among several, no part that
    /// folds away, and nothing of the program that Windows calls while the window is open: so
    /// no timer and nothing else can answer for the person.
    #[test]
    fn windows_gets_nothing_else() {
        for (share_now, again) in BOX_AND_AGAIN {
            let layout = window(share_now, again);
            let wide = Wide::of(&layout);
            let buttons = buttons(&layout, &wide);

            let config = config(&layout, &wide, &buttons);

            assert!({ config.hwndParent }.is_null());
            assert!({ config.hInstance }.is_null());
            assert_eq!({ config.dwCommonButtons }, 0);
            // SAFETY: both readings of this part are one number of the size of a pointer, so
            // it can be read as either.
            assert!(unsafe { config.Anonymous1.pszMainIcon }.is_null());
            assert_eq!({ config.cRadioButtons }, 0);
            assert!({ config.pRadioButtons }.is_null());
            assert_eq!({ config.nDefaultRadioButton }, 0);
            assert!({ config.pszExpandedInformation }.is_null());
            assert!({ config.pszExpandedControlText }.is_null());
            assert!({ config.pszCollapsedControlText }.is_null());
            // SAFETY: as above.
            assert!(unsafe { config.Anonymous2.pszFooterIcon }.is_null());
            assert!({ config.pfCallback }.is_none());
            assert_eq!({ config.lpCallbackData }, 0);
        }
    }

    /// The request has the size Windows knows it by: 160 bytes in a 64-bit program, 96 in a
    /// 32-bit one.
    #[test]
    fn the_request_has_the_size_windows_knows() {
        let layout = window(false, false);
        let wide = Wide::of(&layout);
        let buttons = buttons(&layout, &wide);

        let config = config(&layout, &wide, &buttons);

        let expected = if cfg!(target_pointer_width = "64") {
            160
        } else {
            96
        };
        assert_eq!({ config.cbSize }, expected);
    }

    /// A window can be seen only on the window station of the screen, keyboard and mouse,
    /// which Windows always names WinSta0.
    #[test]
    fn yes_only_on_the_station_of_the_screen() {
        let of_the_screen = station_name().eq_ignore_ascii_case("WinSta0");

        assert_eq!(can_show_window(), of_the_screen);
    }

    #[test]
    fn asking_twice_gives_the_same() {
        assert_eq!(can_show_window(), can_show_window());
    }

    /// A window station that a program makes for itself is not the one of the screen: nothing
    /// on it can be seen. Making one changes nothing for the program, which stays on its own.
    #[test]
    fn a_made_station_is_not_one_to_show_on() {
        // The right to ask about the station is all that is asked for.
        const TO_ASK_ABOUT_IT: u32 = 0x2;
        // SAFETY: no name and no rules of access are given, which Windows allows.
        let made = unsafe { CreateWindowStationW(null(), 0, TO_ASK_ABOUT_IT, null()) };
        assert!(!made.is_null(), "Windows made no window station");

        let visible = is_visible(made);

        // SAFETY: the handle was made above and is used nowhere else.
        unsafe { CloseWindowStation(made) };
        assert!(!visible);
    }

    /// Where Windows does not say, the answer is no.
    #[test]
    fn no_station_is_not_one_to_show_on() {
        assert!(!is_visible(null_mut()));
    }

    #[test]
    fn a_library_that_is_not_there_is_an_error() {
        for library in [
            "ccomem-no-such-library.dll",
            "",
            "\0",
            "no such\\folder\\x.dll",
        ] {
            assert_eq!(
                task_dialog_in(library).err(),
                Some(UiError::NoTaskDialog),
                "{library:?}"
            );
        }
    }

    /// A library that is there, but has no task dialog, is the same error and no crash.
    #[test]
    fn a_library_without_it_is_an_error() {
        for library in ["kernel32.dll", "user32.dll"] {
            assert_eq!(
                task_dialog_in(library).err(),
                Some(UiError::NoTaskDialog),
                "{library}"
            );
        }
    }

    /// A request that Windows refuses is an error value with the code Windows gave, and no
    /// crash. Windows refuses a request that says a wrong size for itself at once, before it
    /// shows anything. The call goes the whole way of a real one: version 6, the lookup, and
    /// the task dialog.
    #[test]
    fn a_request_windows_refuses_is_an_error() {
        let layout = window(false, false);
        let wide = Wide::of(&layout);
        let buttons = buttons(&layout, &wide);
        let mut config = config(&layout, &wide, &buttons);
        config.cbSize = 0;

        // SAFETY: every pointer in the request is null or points into `wide` or `buttons`,
        // which live until the end of this test, and Windows is given nothing to call.
        let ended = unsafe { run(&config) };

        // The code of Windows for a call with something wrong in what it was given.
        assert_eq!(ended, Err(UiError::Windows { code: 0x8007_0057 }));
    }

    /// This test program has no manifest, so Windows gives it the old common controls, which
    /// have no task dialog. That is an error value: nothing fails when the program starts,
    /// and nothing crashes when it asks.
    #[test]
    fn without_version_6_there_is_none() {
        assert_eq!(
            task_dialog_in(COMMON_CONTROLS).err(),
            Some(UiError::NoTaskDialog)
        );
    }

    #[test]
    fn with_version_6_it_is_there() {
        let version_6 = Version6::activate();

        assert!(version_6.is_some(), "Windows gave no version 6");
        assert!(task_dialog_in(COMMON_CONTROLS).is_ok());
    }

    /// Version 6 is on only until its value is dropped: afterwards the thread is as it was.
    #[test]
    fn version_6_ends_when_it_is_let_go() {
        for _ in 0..3 {
            {
                let version_6 = Version6::activate();
                assert!(version_6.is_some());
                assert!(task_dialog_in(COMMON_CONTROLS).is_ok());
            }
            assert!(task_dialog_in(COMMON_CONTROLS).is_err());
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
            assert!(task_dialog_in(COMMON_CONTROLS).is_ok());
        }
        assert!(task_dialog_in(COMMON_CONTROLS).is_ok());
        drop(outer);
        assert!(task_dialog_in(COMMON_CONTROLS).is_err());
    }

    /// Version 6 is in force for one thread. A thread that was running already does not get
    /// it. (A thread that is started while it is in force would start with it: Windows hands
    /// that on. So the other thread of this test is started first.)
    #[test]
    fn version_6_is_for_its_own_thread_only() {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            let told = wait.recv();
            told.is_ok() && task_dialog_in(COMMON_CONTROLS).is_ok()
        });

        let version_6 = Version6::activate();
        assert!(version_6.is_some());
        go.send(()).expect("the other thread is waiting");
        let elsewhere = other.join().expect("the other thread ended well");

        assert!(!elsewhere);
        assert!(task_dialog_in(COMMON_CONTROLS).is_ok());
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
