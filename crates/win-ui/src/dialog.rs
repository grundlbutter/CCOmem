//! A task dialog of Windows for the two small windows of the setup program: the page with the
//! choices and the plain message. The notice has its own window, in `notice_window.rs`.
//!
//! What Windows is asked for is made by [`config`], which calls nothing, so tests hold all of
//! it without opening a window. As in the notice, links are switched off and no timer runs.
//! Nothing of this program is called while the window is open, but for one that is to stand in
//! front of all others: [`stay_in_front`] says so once.

use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::core::{BOOL, HRESULT};
use windows_sys::Win32::Foundation::{HWND, S_OK};
use windows_sys::Win32::UI::Controls::{
    TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDN_CREATED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
};

use crate::layout::{wide, LONGEST_WORD, WIDTH};
use crate::version6::{call_in, Call, Version6};
use crate::UiError;

/// The id of the button that goes on. Windows makes no button with this id itself, so it
/// comes back only when this button was pressed. Everything else that ends a window gives
/// [`CANCEL`](crate::layout::CANCEL).
pub(crate) const GO_ON: i32 = 100;

/// One window, as it will be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dialog {
    /// The words on the bar of the window.
    pub(crate) title: String,
    /// The large line at the top.
    pub(crate) main_line: String,
    /// The text below it. Empty is no text.
    pub(crate) content: String,
    /// The choices of which one is taken, from top to bottom: the id Windows gives back for
    /// each, and its words.
    pub(crate) choices: Vec<(i32, String)>,
    /// The id of the choice that is chosen at first. In a window without choices it says
    /// nothing.
    pub(crate) first_choice: i32,
    /// The words beside the box, which starts empty. Without words there is no box.
    pub(crate) box_words: Option<String>,
    /// The line at the foot of the window. Empty is no line.
    pub(crate) footer: String,
    /// The buttons from left to right.
    pub(crate) buttons: Vec<(i32, String)>,
    /// The id of the button that Enter presses.
    pub(crate) default_button: i32,
}

/// How a person ended the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ended {
    /// The id of the button, as Windows gave it back.
    pub(crate) button: i32,
    /// The id of the choice that was taken, or 0 in a window without choices.
    pub(crate) choice: i32,
    /// Whether the box was ticked at that moment.
    pub(crate) box_ticked: bool,
}

/// Shows `dialog` through `window`, when it can be seen and read.
///
/// `desktop` says whether this process has a desktop that a person can see. Without one no
/// window is tried, and neither is one with a word that Windows would cut short.
pub(crate) fn show_through(
    desktop: bool,
    window: impl FnOnce(&Dialog) -> Result<Ended, UiError>,
    dialog: &Dialog,
) -> Result<Ended, UiError> {
    if !desktop {
        return Err(UiError::NoDesktop);
    }
    let texts = [&dialog.main_line, &dialog.content, &dialog.footer]
        .into_iter()
        .chain(&dialog.box_words)
        .chain(dialog.choices.iter().map(|(_, words)| words));
    for text in texts {
        if text
            .split_whitespace()
            .any(|word| word.chars().count() > LONGEST_WORD)
        {
            return Err(UiError::WordTooLong);
        }
    }
    window(dialog)
}

/// The texts of a window as Windows reads them: each in UTF-16 and ended by a zero.
struct Wide {
    title: Vec<u16>,
    main_line: Vec<u16>,
    content: Option<Vec<u16>>,
    box_words: Option<Vec<u16>>,
    footer: Option<Vec<u16>>,
    choices: Vec<Vec<u16>>,
    buttons: Vec<Vec<u16>>,
}

impl Wide {
    fn of(dialog: &Dialog) -> Wide {
        let some = |text: &String| (!text.is_empty()).then(|| wide(text));
        let each = |list: &[(i32, String)]| list.iter().map(|(_, words)| wide(words)).collect();
        Wide {
            title: wide(&dialog.title),
            main_line: wide(&dialog.main_line),
            content: some(&dialog.content),
            box_words: dialog.box_words.as_ref().map(|words| wide(words)),
            footer: some(&dialog.footer),
            choices: each(&dialog.choices),
            buttons: each(&dialog.buttons),
        }
    }
}

/// Buttons or choices as Windows takes them. They point into `words`.
fn rows(list: &[(i32, String)], words: &[Vec<u16>]) -> Vec<TASKDIALOG_BUTTON> {
    list.iter()
        .zip(words)
        .map(|((id, _), words)| TASKDIALOG_BUTTON {
            nButtonID: *id,
            pszButtonText: words.as_ptr(),
        })
        .collect()
}

/// The whole request for the task dialog. It points into `wide`, `buttons` and `choices`.
fn config(
    dialog: &Dialog,
    wide: &Wide,
    buttons: &[TASKDIALOG_BUTTON],
    choices: &[TASKDIALOG_BUTTON],
) -> TASKDIALOGCONFIG {
    let or_null = |text: &Option<Vec<u16>>| text.as_ref().map_or(null(), |text| text.as_ptr());
    TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        // The one switch lets the window be closed by its X, by Escape and by Alt+F4.
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: wide.title.as_ptr(),
        pszMainInstruction: wide.main_line.as_ptr(),
        pszContent: or_null(&wide.content),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: dialog.default_button,
        cRadioButtons: choices.len() as u32,
        pRadioButtons: if choices.is_empty() {
            null()
        } else {
            choices.as_ptr()
        },
        nDefaultRadioButton: if choices.is_empty() {
            0
        } else {
            dialog.first_choice
        },
        pszVerificationText: or_null(&wide.box_words),
        pszFooter: or_null(&wide.footer),
        cxWidth: WIDTH,
        // All the rest stays empty: no owner, no button of Windows' own, no picture, no part
        // that folds away, and nothing of this program that Windows calls while the window is
        // open.
        ..TASKDIALOGCONFIG::default()
    }
}

/// Shows the window and waits until the person has ended it.
pub(crate) fn show(dialog: &Dialog) -> Result<Ended, UiError> {
    show_over(null_mut(), dialog)
}

/// Shows the window over `owner`, which takes no click and no key until it is closed. The
/// owner is a window of this thread, or null for none.
pub(crate) fn show_over(owner: HWND, dialog: &Dialog) -> Result<Ended, UiError> {
    show_with(dialog, |config| config.hwndParent = owner)
}

/// Shows the window in front of all others, and it stays there. It does not take the keyboard
/// from the window that has it.
///
/// Windows brings no window to the front for a program that somebody else's program started in
/// the background: it opens behind the others, and only its button on the taskbar flashes.
pub(crate) fn show_in_front(dialog: &Dialog) -> Result<Ended, UiError> {
    show_with(dialog, |config| config.pfCallback = Some(stay_in_front))
}

/// What Windows calls for the window of [`show_in_front`]. It does its work once, before the
/// window is seen.
unsafe extern "system" fn stay_in_front(
    window: HWND,
    message: u32,
    _: usize,
    _: isize,
    _: isize,
) -> HRESULT {
    if message == TDN_CREATED as u32 {
        let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: `window` is the dialog that Windows is calling for, which is there during
        // this call. If Windows refuses, the window stands where it would have stood.
        unsafe { SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, how) };
    }
    S_OK
}

/// Shows the window with this one change to what Windows is asked for.
fn show_with(
    dialog: &Dialog,
    change: impl FnOnce(&mut TASKDIALOGCONFIG),
) -> Result<Ended, UiError> {
    let wide = Wide::of(dialog);
    let buttons = rows(&dialog.buttons, &wide.buttons);
    let choices = rows(&dialog.choices, &wide.choices);
    let mut config = config(dialog, &wide, &buttons, &choices);
    change(&mut config);
    // SAFETY: every pointer in `config` is null or points into `wide`, `buttons` or
    // `choices`, which live until this function returns. Every text ends with a zero, and
    // each number of rows is the one `config` says. The changes made above are an owner, and
    // a function that only moves the window it is called for.
    unsafe { run(&config) }
}

/// The call of Windows that shows a task dialog and waits until it is closed.
type TaskDialogIndirect =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// Looks the task dialog up in the common controls that are in force for this thread.
fn task_dialog() -> Result<TaskDialogIndirect, UiError> {
    let found = call_in("comctl32.dll", c"TaskDialogIndirect").ok_or(UiError::NoTaskDialog)?;
    // SAFETY: the function was looked up under the name of the task dialog in the library of
    // the common controls, so it has this signature.
    Ok(unsafe { std::mem::transmute::<Call, TaskDialogIndirect>(found) })
}

/// Asks Windows for the task dialog that `config` describes, and waits until it is closed.
///
/// # Safety
///
/// Windows must be able to read `config` until this function returns. Each pointer in it is
/// null, or points to what a task dialog expects in that place: a text that ends with a zero,
/// or as many rows as `config` says. A function it gives Windows to call must be one that can
/// be called on this thread while the window is open.
unsafe fn run(config: &TASKDIALOGCONFIG) -> Result<Ended, UiError> {
    // If version 6 could not be put in force, the program may still have it by its own
    // manifest, so the lookup decides.
    let _version_6 = Version6::activate();
    let task_dialog = task_dialog()?;
    let (mut button, mut choice) = (0, 0);
    let mut box_ticked: BOOL = 0;
    // SAFETY: the caller vouches for `config`, and the three places for answers live until
    // the call returns.
    let result = unsafe { task_dialog(config, &mut button, &mut choice, &mut box_ticked) };
    if result != S_OK {
        return Err(UiError::Windows {
            code: result as u32,
        });
    }
    Ok(Ended {
        button,
        choice,
        box_ticked: box_ticked != 0,
    })
}

/// Shows the window as [`show`] does, and lets the dialog's own timer press Cancel once the
/// window has been open for `after_ms` milliseconds. It exists only in tests, for the one test
/// that opens the window. Cancel is all it can press.
#[cfg(test)]
pub(crate) fn show_then_cancel(dialog: &Dialog, after_ms: u32) -> Result<Ended, UiError> {
    use windows_sys::Win32::UI::Controls::TDF_CALLBACK_TIMER;

    let wide = Wide::of(dialog);
    let buttons = rows(&dialog.buttons, &wide.buttons);
    let choices = rows(&dialog.choices, &wide.choices);
    let mut config = config(dialog, &wide, &buttons, &choices);
    config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER;
    config.pfCallback = Some(cancel_when_time_is_up);
    config.lpCallbackData = after_ms as isize;
    // SAFETY: as in `show`. The function that Windows is given to call does nothing but send
    // one message to the window it is called for.
    unsafe { run(&config) }
}

/// What Windows calls while the window of [`show_then_cancel`] is open: about five times a
/// second it is told for how long the window has been open.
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
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::thread::sleep;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Controls::{TASKDIALOGCONFIG, TDM_CLICK_BUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowLongPtrW, IsWindowVisible, SendMessageW, GWL_EXSTYLE, WS_EX_TOPMOST,
    };

    use super::{config, rows, run, show, show_in_front, show_through, Dialog, Ended, Wide, GO_ON};
    use crate::desk::{helper, on_a_desk};
    use crate::layout::{wide, CANCEL};
    use crate::UiError;

    /// A window with every part.
    fn full() -> Dialog {
        Dialog {
            title: "A title".to_string(),
            main_line: "A question?".to_string(),
            content: "A text.\n\nAnother.".to_string(),
            choices: vec![(201, "One".to_string()), (202, "Two".to_string())],
            first_choice: 202,
            box_words: Some("A box".to_string()),
            footer: "A foot.".to_string(),
            buttons: vec![(GO_ON, "Go on".to_string()), (CANCEL, "Cancel".to_string())],
            default_button: CANCEL,
        }
    }

    /// A window with nothing but a title, a line and a button.
    fn bare() -> Dialog {
        Dialog {
            content: String::new(),
            choices: Vec::new(),
            box_words: None,
            footer: String::new(),
            buttons: vec![(GO_ON, "Close".to_string())],
            default_button: GO_ON,
            ..full()
        }
    }

    const ENDED: Ended = Ended {
        button: CANCEL,
        choice: 0,
        box_ticked: false,
    };

    #[test]
    fn the_button_that_goes_on_has_its_own_id() {
        assert_eq!(GO_ON, 100);
        assert!(!(0..=11).contains(&GO_ON));
        assert_eq!(CANCEL, 2);
    }

    #[test]
    fn windows_gets_every_part() {
        let dialog = full();
        let wide = Wide::of(&dialog);
        let buttons = rows(&dialog.buttons, &wide.buttons);
        let choices = rows(&dialog.choices, &wide.choices);

        let config = config(&dialog, &wide, &buttons, &choices);

        assert_eq!({ config.cbSize } as usize, size_of::<TASKDIALOGCONFIG>());
        assert_eq!({ config.pszWindowTitle }, wide.title.as_ptr());
        assert_eq!({ config.pszMainInstruction }, wide.main_line.as_ptr());
        let or_none = |text: &Option<Vec<u16>>| text.as_ref().map(|text| text.as_ptr());
        assert_eq!(Some(config.pszContent), or_none(&wide.content));
        assert_eq!(Some(config.pszVerificationText), or_none(&wide.box_words));
        assert_eq!(Some(config.pszFooter), or_none(&wide.footer));
        assert_eq!({ config.cButtons }, 2);
        assert_eq!({ config.pButtons }, buttons.as_ptr());
        assert_eq!({ config.nDefaultButton }, 2);
        assert_eq!({ config.cRadioButtons }, 2);
        assert_eq!({ config.pRadioButtons }, choices.as_ptr());
        assert_eq!({ config.nDefaultRadioButton }, 202);
        assert_eq!({ config.cxWidth }, 240);
        for (row, id, words) in [
            (&buttons[0], 100, &wide.buttons[0]),
            (&buttons[1], 2, &wide.buttons[1]),
            (&choices[0], 201, &wide.choices[0]),
            (&choices[1], 202, &wide.choices[1]),
        ] {
            assert_eq!({ row.nButtonID }, id);
            assert_eq!({ row.pszButtonText }, words.as_ptr());
        }
        assert_eq!(wide.choices[1], [84, 119, 111, 0]);
    }

    /// A part that a window does not have is no part at all, and not an empty one.
    #[test]
    fn a_missing_part_is_not_an_empty_one() {
        let dialog = bare();
        let wide = Wide::of(&dialog);
        let buttons = rows(&dialog.buttons, &wide.buttons);
        let choices = rows(&dialog.choices, &wide.choices);

        let config = config(&dialog, &wide, &buttons, &choices);

        assert!({ config.pszContent }.is_null());
        assert!({ config.pszVerificationText }.is_null());
        assert!({ config.pszFooter }.is_null());
        assert_eq!({ config.cRadioButtons }, 0);
        assert!({ config.pRadioButtons }.is_null());
        assert_eq!({ config.nDefaultRadioButton }, 0);
        assert_eq!({ config.cButtons }, 1);
        assert_eq!({ config.nDefaultButton }, 100);
    }

    /// The one switch is the number 8: the window can be closed by its X, by Escape and by
    /// Alt+F4. So no link, no timer, and no box that is ticked for the person. And there is
    /// no owner, no button of Windows' own, no picture and nothing to call.
    #[test]
    fn windows_gets_nothing_else() {
        for dialog in [full(), bare()] {
            let wide = Wide::of(&dialog);
            let buttons = rows(&dialog.buttons, &wide.buttons);
            let choices = rows(&dialog.choices, &wide.choices);

            let config = config(&dialog, &wide, &buttons, &choices);

            assert_eq!({ config.dwFlags }, 0x8);
            assert!({ config.hwndParent }.is_null());
            assert!({ config.hInstance }.is_null());
            assert_eq!({ config.dwCommonButtons }, 0);
            // SAFETY: both readings of this part are one number of the size of a pointer.
            assert!(unsafe { config.Anonymous1.pszMainIcon }.is_null());
            assert!({ config.pszExpandedInformation }.is_null());
            assert!({ config.pszExpandedControlText }.is_null());
            assert!({ config.pszCollapsedControlText }.is_null());
            // SAFETY: as above.
            assert!(unsafe { config.Anonymous2.pszFooterIcon }.is_null());
            assert!({ config.pfCallback }.is_none());
            assert_eq!({ config.lpCallbackData }, 0);
        }
    }

    /// Shows a window on a desktop that nobody sees, and gives whether it stands in front of all
    /// others. Then Cancel is pressed in it.
    fn stands_in_front(show: fn(&Dialog) -> Result<Ended, UiError>) -> bool {
        on_a_desk(move || {
            let looks = helper(|| {
                let title = wide("A title");
                let mut window: HWND = null_mut();
                while window.is_null() {
                    sleep(Duration::from_millis(20));
                    // SAFETY: the title ends with a zero and lives during the call.
                    window = unsafe { FindWindowW(null(), title.as_ptr()) };
                }
                // It is put in front before it is seen.
                // SAFETY: the calls take a window and numbers.
                unsafe {
                    while IsWindowVisible(window) == 0 {
                        sleep(Duration::from_millis(20));
                    }
                    let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
                    SendMessageW(window, TDM_CLICK_BUTTON as u32, CANCEL as usize, 0);
                    style & WS_EX_TOPMOST != 0
                }
            });
            let ended = show(&full()).expect("the window could not be shown");
            assert_eq!(ended.button, CANCEL);
            looks.join().expect("the window was not found")
        })
    }

    #[test]
    fn one_window_stands_in_front_of_all() {
        assert!(stands_in_front(show_in_front));
        assert!(!stands_in_front(show));
    }

    #[test]
    fn without_a_desktop_no_window_is_tried() {
        let mut tried = 0;
        let window = |_: &Dialog| {
            tried += 1;
            Ok(ENDED)
        };

        assert_eq!(
            show_through(false, window, &full()),
            Err(UiError::NoDesktop)
        );
        assert_eq!(tried, 0);
    }

    /// Windows cuts a word that is longer than a line. Such a window is not shown.
    #[test]
    fn a_word_too_long_opens_no_window() {
        let long = "a".repeat(37);
        let changes: [fn(&mut Dialog, String); 5] = [
            |dialog, word| dialog.main_line = word,
            |dialog, word| dialog.content = word,
            |dialog, word| dialog.footer = word,
            |dialog, word| dialog.box_words = Some(word),
            |dialog, word| dialog.choices[1].1 = word,
        ];

        for change in changes {
            let mut dialog = full();
            change(&mut dialog, format!("so {long} it"));
            assert_eq!(
                show_through(true, |_| Ok(ENDED), &dialog),
                Err(UiError::WordTooLong)
            );
            change(&mut dialog, "a".repeat(36));
            assert_eq!(show_through(true, |_| Ok(ENDED), &dialog), Ok(ENDED));
        }
    }

    /// Windows refuses a request that says a wrong size for itself before it shows anything.
    /// The call goes the whole way of a real one: version 6, the lookup, and the task dialog.
    #[test]
    fn a_request_windows_refuses_is_an_error() {
        let dialog = full();
        let wide = Wide::of(&dialog);
        let buttons = rows(&dialog.buttons, &wide.buttons);
        let choices = rows(&dialog.choices, &wide.choices);
        let mut config = config(&dialog, &wide, &buttons, &choices);
        config.cbSize = 0;

        // SAFETY: every pointer in the request is null or points into values that live until
        // the end of this test, and Windows is given nothing to call.
        let ended = unsafe { run(&config) };

        assert_eq!(ended, Err(UiError::Windows { code: 0x8007_0057 }));
    }
}
