//! The window of the program: its pages and their words. It calls no Windows and waits for
//! nothing: it asks [`Supervisor::shown`] how everything stands, and [`Jobs`] to do what the
//! person wants.
//!
//! Nothing of it is there yet, and nothing calls it. Package D puts the real one in its place.

use crate::jobs::Jobs;
use crate::shown::Shown;
use crate::supervisor::Supervisor;
use ccomem_win_ui::{Button, Event, IconState, Mark, MenuRow, Page, Pages, Ui};
use std::sync::Arc;

/// The first thing that is in the way, or that all is well: what stands at the top of the page
/// "Status".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Headline {
    pub mark: Mark,
    pub text: String,
    /// The line under it.
    pub line: String,
    /// What solves it, when one click can.
    pub button: Option<Button>,
}

/// The one headline that fits how everything stands.
pub fn headline(shown: &Shown) -> Headline {
    let _package_d = shown;
    Headline::default()
}

/// What the window shows, and what its buttons do.
pub struct MainWindow {
    /// What it asks, for package D. Until then nobody reads it.
    _parts: (Arc<Supervisor>, Arc<Jobs>),
}

impl MainWindow {
    pub fn new(loops: Arc<Supervisor>, jobs: Arc<Jobs>) -> MainWindow {
        MainWindow {
            _parts: (loops, jobs),
        }
    }
}

impl Pages for MainWindow {
    fn names(&self) -> Vec<String> {
        Vec::new()
    }

    fn page(&self, _which: usize) -> Page {
        Page::default()
    }

    fn icon(&self) -> IconState {
        IconState::default()
    }

    fn menu(&self) -> Vec<MenuRow> {
        Vec::new()
    }

    fn heard(&mut self, _event: Event, _ui: &dyn Ui) {}
}
