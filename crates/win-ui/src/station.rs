//! Whether a window can be seen at all.

use std::mem::size_of;

use windows_sys::Win32::System::StationsAndDesktops::{
    GetProcessWindowStation, GetUserObjectInformationW, HWINSTA, UOI_FLAGS, USEROBJECTFLAGS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::WSF_VISIBLE;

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

#[cfg(test)]
mod tests {
    use std::mem::size_of_val;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseWindowStation, CreateWindowStationW, GetProcessWindowStation,
        GetUserObjectInformationW, UOI_NAME,
    };

    use super::{can_show_window, is_visible};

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
}
