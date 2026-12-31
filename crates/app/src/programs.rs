//! This project's other programs and the reader's service, as the app asks
//! for them. The trait stands between the logic and everything that starts
//! something, so a test can see what would be started.

use crate::reader::installed_reader;
use ccomem_win_user::{
    program_files, run_setup, service_state, start_in_background, start_reader_with_prompt,
    start_service, starts_with_windows, Error, Line, ServiceState, SetupStep,
};
use std::fs::symlink_metadata;

/// The name of the reader's service.
const SERVICE: &str = "CCOmemReader";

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
    /// Runs the installed setup program to its end, and gives its status.
    /// `None` when it is not there.
    fn setup(&self, step: SetupStep) -> Result<Option<u32>, Error>;
}

/// The programs that are installed on this PC.
pub struct InstalledPrograms;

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
        start_reader_with_prompt(&program_files()?)
    }

    fn start_app(&self) -> Result<(), Error> {
        let own = std::env::current_exe().ok();
        let folder = own.as_deref().and_then(std::path::Path::parent);
        start_in_background(folder.ok_or(Error::Answer {
            call: "GetModuleFileNameW",
        })?)
    }

    fn setup(&self, step: SetupStep) -> Result<Option<u32>, Error> {
        let files = program_files()?;
        match Line::setup(&files, step)?.is_there() {
            true => run_setup(&files, step).map(Some),
            false => Ok(None),
        }
    }
}
