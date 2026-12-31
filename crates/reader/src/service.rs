//! The way the reader runs for real: as a service that Windows started.

use crate::run::{run, Setup};
use crate::say;
use crate::world::World;
use ccomem_win_read::{
    is_local_system, machine_number, program_data, program_files, run_as_service, Owner, Service,
    NOT_STARTED_AS_A_SERVICE,
};
use std::path::{Path, PathBuf};

/// The name of the service.
pub const NAME: &str = "CCOmemReader";

/// The name of the data pipe.
pub const DATA_PIPE: &str = "ccomem-data";

/// The name of the raw pipe.
pub const RAW_PIPE: &str = "ccomem-raw";

/// The folder that the program is installed in, inside the machine's program files folder.
/// The reader's data folder is in one of the same name.
const FOLDER: &str = "CCOmem";

/// Where the registry says whether the raw pipe is served, and under which name.
const SETTINGS: (&str, &str) = (r"SOFTWARE\CCOmem", "RawApi");

/// The exit status when something failed.
const FAILED: u32 = 1;

/// The exit status when Windows did not start the program as a service.
const NOT_A_SERVICE: u32 = 2;

/// The exit status when the service refuses to run.
const REFUSED: u32 = 3;

/// Runs as the service, and gives back the program's exit status.
pub fn start() -> u32 {
    match run_as_service(NAME, body) {
        Ok(status) => status,
        Err(error) => {
            if error.code == NOT_STARTED_AS_A_SERVICE {
                say("this is started by Windows as a service");
            } else {
                say(&error.to_string());
            }
            NOT_A_SERVICE
        }
    }
}

/// What the service does from its start to its end.
fn body(service: &Service) -> u32 {
    let Some(folder) = own_data_folder() else {
        say("the reader runs only as the system, and only from its folder in Program Files");
        return REFUSED;
    };
    let setup = Setup {
        world: World::new(),
        folder,
        data_pipe: DATA_PIPE.to_string(),
        raw_pipe: raw_is_on().then(|| RAW_PIPE.to_string()),
        owner: Owner::Administrators,
    };
    // If Windows does not take the report that the service has started, it sees that for
    // itself, and stops the service.
    let ready = || {
        let _ = service.running();
    };
    match run(setup, service.stop_flag(), ready) {
        Ok(()) => 0,
        Err(error) => {
            say(&error.to_string());
            FAILED
        }
    }
}

/// The reader's data folder, if the reader may run at all: as the system, and from the
/// folder it is installed in. An ordinary program can change nothing there. A question that
/// Windows does not answer counts as a no.
///
/// The step that installs the program makes the data folder, for administrators and the
/// system only, and has to refuse one that is there already. This does not check it again.
fn own_data_folder() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let may_run = is_local_system().ok()? && is_installed(&program, &program_files().ok()?);
    may_run.then_some(data_folder(&program_data().ok()?))
}

/// Whether a program file lies in the folder CCOmem directly inside the program files
/// folder. Windows does not tell large letters from small ones in a path, and neither does
/// this.
fn is_installed(program: &Path, program_files: &Path) -> bool {
    program.parent().is_some_and(|folder| {
        folder
            .as_os_str()
            .eq_ignore_ascii_case(program_files.join(FOLDER))
    })
}

/// Where the reader keeps its files, inside the machine's program data folder.
fn data_folder(program_data: &Path) -> PathBuf {
    program_data.join(FOLDER).join("reader")
}

/// Whether an administrator switched the raw pipe on.
fn raw_is_on() -> bool {
    let (key, value) = SETTINGS;
    machine_number(key, value) == Ok(Some(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_folder_will_do() {
        let files = Path::new(r"X:\Programs");
        let installed = |program: &str| is_installed(Path::new(program), files);
        assert!(installed(r"X:\Programs\CCOmem\ccomem-reader.exe"));
        assert!(installed(r"x:\programs\ccomem\CCOMEM-READER.EXE"));
        for elsewhere in [
            r"X:\Programs\ccomem-reader.exe",
            r"X:\Programs\CCOmem\more\ccomem-reader.exe",
            r"X:\Programs\CCOmem2\ccomem-reader.exe",
            r"X:\Programs\More\CCOmem\ccomem-reader.exe",
            r"X:\CCOmem\ccomem-reader.exe",
            r"Y:\Programs\CCOmem\ccomem-reader.exe",
            r"X:\Programs\CCOmem\..\ccomem-reader.exe",
            r"CCOmem\ccomem-reader.exe",
            "ccomem-reader.exe",
            "",
        ] {
            assert!(!installed(elsewhere), "{elsewhere:?}");
        }
    }

    #[test]
    fn the_data_folder_is_the_machines() {
        let folder = data_folder(Path::new(r"X:\Data"));
        assert_eq!(folder, Path::new(r"X:\Data\CCOmem\reader"));
    }

    #[test]
    fn a_test_may_not_run_as_the_reader() {
        assert_eq!(own_data_folder(), None);
    }

    #[test]
    fn the_names_are_those_of_the_document() {
        assert_eq!(NAME, "CCOmemReader");
        assert_eq!((DATA_PIPE, RAW_PIPE), ("ccomem-data", "ccomem-raw"));
        assert_eq!(SETTINGS, ("SOFTWARE\\CCOmem", "RawApi"));
    }
}
