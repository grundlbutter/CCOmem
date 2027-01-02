//! This project's other programs and the reader's service, as the app asks
//! for them. The trait stands between the logic and everything that starts
//! something, so a test can see what would be started.

use crate::reader::{installed_reader, FOLDER};
use ccomem_win_user::{
    others_may_read, program_files, service_state, set_sign_in, sign_in_entry, start_in_background,
    start_reader_with_prompt, start_service, start_setup, starts_with_windows, Error, Line,
    ServiceState, SetupStep, SignIn,
};
use std::fs::symlink_metadata;

/// The name of the reader's service.
const SERVICE: &str = "CCOmemReader";

/// What became of a step that the installed setup program was to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setup {
    /// There is no such program.
    NotThere,
    /// It runs now, in windows of its own, and nobody waits for its end. Before it replaces or
    /// removes the files of CCOmem it ends the app, and only after the person's yes.
    Opened,
    /// It ended with this number.
    Ended(u32),
}

/// What the app may ask about, and what it may start. It stops nothing.
pub trait Programs {
    /// Whether the reader's program file is there.
    fn reader_there(&self) -> bool;
    /// How it stands with the reader's service.
    fn service(&self) -> ServiceState;
    /// Whether Windows starts that service with the PC. `None`: there is no
    /// service, or Windows did not say.
    fn with_windows(&self) -> Option<bool>;
    fn start_service(&self) -> Result<(), Error>;
    /// Starts the reader without a service. Windows asks the person for
    /// administrator rights: `false` when they said no.
    fn ask_for_reader(&self) -> Result<bool, Error>;
    /// Starts the app without a console window. It goes on by itself.
    fn start_app(&self) -> Result<(), Error>;
    /// Has the installed setup program do a step, for a program in a console: an install and a
    /// removal are only started.
    fn setup(&self, step: SetupStep) -> Result<Setup, Error>;
    /// Has it do a step and waits for its end, or until `stop` says that nobody waits any more.
    /// This gives [`Setup::Opened`] then.
    fn setup_unless(&self, step: SetupStep, _stop: &dyn Fn() -> bool) -> Result<Setup, Error> {
        self.setup(step)
    }
    /// Whether the app starts when this person signs in to Windows. `None` when Windows did
    /// not say.
    fn sign_in(&self) -> Option<SignIn> {
        None
    }
    /// Whether the person let other programs of this PC read the game through the reader.
    /// `None` when Windows did not say.
    fn others_read(&self) -> Option<bool> {
        None
    }
    /// Writes the entry for the sign-in, or removes it.
    fn set_sign_in(&self, _on: bool) -> Result<(), Error> {
        Err(Error::Input {
            call: "the entry for the sign-in",
        })
    }
}

/// The programs that are installed on this PC.
#[derive(Default)]
pub struct InstalledPrograms {
    /// The number of the window that a question of Windows stands in front of, or 0.
    pub window: usize,
}

impl Programs for InstalledPrograms {
    fn reader_there(&self) -> bool {
        let file = program_files().map(|folder| installed_reader(&folder));
        let about = file.map(symlink_metadata);
        matches!(about, Ok(Ok(about)) if about.is_file())
    }

    fn service(&self) -> ServiceState {
        // Where Windows does not say, there is nothing to start either.
        service_state(SERVICE).unwrap_or(ServiceState::Other)
    }

    fn with_windows(&self) -> Option<bool> {
        starts_with_windows(SERVICE).ok().flatten()
    }

    fn start_service(&self) -> Result<(), Error> {
        start_service(SERVICE)
    }

    fn ask_for_reader(&self) -> Result<bool, Error> {
        start_reader_with_prompt(&program_files()?, self.window)
    }

    fn start_app(&self) -> Result<(), Error> {
        let own = std::env::current_exe().ok();
        let folder = own.as_deref().and_then(std::path::Path::parent);
        start_in_background(folder.ok_or(Error::Answer {
            call: "GetModuleFileNameW",
        })?)
    }

    fn setup(&self, step: SetupStep) -> Result<Setup, Error> {
        // These two replace or remove the file of a console program that is used for this, so it
        // has to end.
        let nobody_waits = matches!(step, SetupStep::Install | SetupStep::Uninstall);
        self.setup_unless(step, &|| nobody_waits)
    }

    fn setup_unless(&self, step: SetupStep, stop: &dyn Fn() -> bool) -> Result<Setup, Error> {
        let files = program_files()?;
        if !Line::setup(&files, step)?.is_there() {
            return Ok(Setup::NotThere);
        }
        Ok(start_setup(&files, step, stop)?.map_or(Setup::Opened, Setup::Ended))
    }

    fn sign_in(&self) -> Option<SignIn> {
        sign_in_entry().ok()
    }

    fn others_read(&self) -> Option<bool> {
        others_may_read().ok()
    }

    fn set_sign_in(&self, on: bool) -> Result<(), Error> {
        if !on {
            return set_sign_in(None);
        }
        // The installed one, wherever this one was started from: the same entry as setup's.
        let app = Line::background(&program_files()?.join(FOLDER))?;
        match app.is_there() {
            true => set_sign_in(Some(&app.text())),
            false => Err(Error::Input {
                call: "the entry for the sign-in",
            }),
        }
    }
}
