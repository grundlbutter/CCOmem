//! The window with pages and the icon beside the clock, as another program or another thread
//! sees them. Nothing of it is drawn yet: each function says so, and nothing calls one.
//! Package A puts the real ones in their place.

#![forbid(unsafe_code)]

use crate::{Pages, UiError};

/// The way from any thread to the window of [`run_pages`]. It is the number that Windows gave
/// the window, and no more: it can be copied, and it may outlive the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wake(usize);

impl Wake {
    /// The way to no window, for tests and for a program that runs without one. Nothing happens
    /// when it is used.
    pub const fn nobody() -> Wake {
        Wake(0)
    }

    /// Lets the window hear [`Event::Woken`](crate::Event::Woken) and show what is new. It does
    /// not wait for that.
    pub fn redraw(&self) {}

    /// Takes the icon away and closes the window, also while a question stands in front of it.
    /// It does not wait for that.
    pub fn end(&self) {}

    /// The number of the window, for a question of Windows that is to stand in front of it. 0
    /// where there is none.
    pub fn window(&self) -> usize {
        self.0
    }
}

/// What came of [`bring_to_front`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Front {
    /// The window of the program that runs already was asked to open and to come to the front.
    Shown,
    /// This Windows account has no such window in this session.
    NoWindow,
}

/// Shows the icon beside the clock and, with `open`, the window, and stays until one of the two
/// ways to end it was used: [`Ui::end`](crate::Ui::end) and [`Wake::end`].
///
/// `make` is called once, when the window is there and before anything is shown of it. It is
/// given the way to the window, which the other threads of the program need, and gives back what
/// the window shows.
///
/// An error means that there was no window. Where only the icon cannot be shown, the window goes
/// on without it.
pub fn run_pages<'a>(
    open: bool,
    make: impl FnOnce(Wake) -> Box<dyn Pages + 'a>,
) -> Result<(), UiError> {
    let _package_a = (open, make);
    Err(UiError::NotThereYet)
}

/// Opens the window of the program that runs already for this Windows account, for a second
/// start. It may take a moment, as the first one may still be starting.
pub fn bring_to_front() -> Front {
    Front::NoWindow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_woken_without_a_window() {
        let wake = Wake::nobody();
        wake.redraw();
        wake.end();
        assert_eq!(wake.window(), 0);
    }

    /// The other threads of the program are given one.
    #[test]
    fn it_goes_to_any_thread() {
        fn any_thread<T: Send + Sync + Copy + 'static>(_: T) {}
        any_thread(Wake::nobody());
    }
}
