//! The two ways the reader runs for real: as a service that Windows started, and as a program
//! that a person started with administrator rights. Both run only from the folder that the
//! reader is installed in, and serve the pipes that other programs know.

use crate::run::{run, Ends, RunError, Setup};
use crate::say;
use crate::world::World;
use ccomem_win_read::{
    is_administrators_folder, is_elevated, is_local_system, machine_number, program_data,
    program_files, run_as_service, Owner, PipeError, Service, StopFlag, NOT_STARTED_AS_A_SERVICE,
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

/// The exit status when the reader refuses to run.
const REFUSED: u32 = 3;

/// The exit status when another reader runs already.
const TAKEN: u32 = 4;

/// Runs as the service, and gives back the program's exit status. With `on_demand` it ends by
/// itself when nobody asks it.
pub fn start(on_demand: bool) -> u32 {
    let body = if on_demand { on_demand_body } else { body };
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
    serve_as(service, None)
}

/// The same for the service that a person starts when they need it.
fn on_demand_body(service: &Service) -> u32 {
    serve_as(service, Some(Ends::ON_DEMAND))
}

fn serve_as(service: &Service, ends: Option<Ends>) -> u32 {
    // If Windows does not take the report that the service has started, it sees that for
    // itself, and stops the service.
    let ready = || {
        let _ = service.running();
    };
    let is_system = is_local_system() == Ok(true);
    serve_for_real(is_system, ends, service.stop_flag(), ready)
}

/// Runs without a service, for as long as somebody asks, and gives back the program's exit
/// status.
pub fn prompt() -> u32 {
    match StopFlag::new() {
        Ok(stop) => {
            let is_administrator = is_elevated() == Ok(true);
            serve_for_real(is_administrator, Some(Ends::ON_DEMAND), &stop, || ())
        }
        Err(error) => {
            say(&error.to_string());
            FAILED
        }
    }
}

/// Serves the pipes under the names that other programs know. `has_rights` says whether the
/// program has the rights that its way of running takes.
fn serve_for_real(
    has_rights: bool,
    ends: Option<Ends>,
    stop: &StopFlag,
    ready: impl FnOnce(),
) -> u32 {
    let folder = match own_data_folder(has_rights) {
        Ok(folder) => folder,
        Err(line) => {
            say(line);
            return REFUSED;
        }
    };
    let setup = Setup {
        world: World::new(),
        folder,
        data_pipe: DATA_PIPE.to_string(),
        raw_pipe: raw_is_on().then(|| RAW_PIPE.to_string()),
        owner: Owner::Administrators,
        ends,
    };
    match run(setup, stop, ready) {
        Ok(()) => 0,
        Err(error) => {
            say(&error.to_string());
            status_of(&error)
        }
    }
}

/// The exit status for a reader that could not run, or not go on.
fn status_of(error: &RunError) -> u32 {
    match error {
        RunError::Pipe(PipeError::NameTaken) => TAKEN,
        _ => FAILED,
    }
}

/// What is said to a reader without the rights, or one that is not where it belongs.
const NOT_HERE: &str = "the reader runs only as the system or with administrator rights, \
                        and only from its folder in Program Files";

/// What is said when the data folder is not to be trusted.
const NOT_OURS: &str = "the reader's data folder is missing, is a link, \
                        or does not belong to administrators";

/// The reader's data folder, if the reader may run at all: with the rights that it takes, and
/// from the folder it is installed in. An ordinary program can change nothing there. A
/// question that Windows does not answer counts as a no.
///
/// Any user can make a folder where the data folder belongs, before the program is installed.
/// So it is used only when it is a real folder that belongs to administrators or the system,
/// and so is the folder it lies in, whose owner could put another one in its place.
fn own_data_folder(has_rights: bool) -> Result<PathBuf, &'static str> {
    let installed = || {
        let program = std::env::current_exe().ok()?;
        Some(is_installed(&program, &program_files().ok()?))
    };
    if !has_rights || installed() != Some(true) {
        return Err(NOT_HERE);
    }
    let folder = data_folder(&program_data().map_err(|_| NOT_OURS)?);
    if is_trusted(&folder) {
        Ok(folder)
    } else {
        Err(NOT_OURS)
    }
}

/// Whether this folder and the one it lies in are real folders of administrators or the
/// system.
fn is_trusted(folder: &Path) -> bool {
    let ours = |folder: &Path| is_administrators_folder(folder) == Ok(true);
    folder.parent().is_some_and(ours) && ours(folder)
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
        for has_rights in [false, true] {
            assert_eq!(own_data_folder(has_rights), Err(NOT_HERE));
        }
    }

    #[test]
    fn a_data_folder_belongs_to_the_pc() {
        // The system has a folder of its own in this one, on every PC.
        let machine = program_data().unwrap();
        assert!(is_trusted(&machine.join("Microsoft")));
        // A link of the system, one that is not there, and one that anybody may make.
        assert!(!is_trusted(&machine.join("Application Data")));
        assert!(!is_trusted(&machine.join("no such folder")));
        assert!(!is_trusted(&machine.join("no such folder").join("reader")));
        if is_elevated() == Ok(false) {
            let own = std::env::temp_dir();
            let own = own.join(format!("ccomem-data-test-{}", std::process::id()));
            std::fs::create_dir_all(own.join("reader")).unwrap();
            let trusted = is_trusted(&own.join("reader"));
            std::fs::remove_dir_all(&own).unwrap();
            assert!(!trusted);
        }
    }

    #[test]
    fn a_second_reader_has_a_status_of_its_own() {
        assert_eq!(status_of(&RunError::Pipe(PipeError::NameTaken)), 4);
        assert_eq!(status_of(&RunError::Pipe(PipeError::OwnerRefused)), 1);
        let missing = std::io::ErrorKind::NotFound.into();
        assert_eq!(status_of(&RunError::Folder(missing)), 1);
    }

    #[test]
    fn the_names_are_those_of_the_document() {
        assert_eq!(NAME, "CCOmemReader");
        assert_eq!((DATA_PIPE, RAW_PIPE), ("ccomem-data", "ccomem-raw"));
        assert_eq!(SETTINGS, ("SOFTWARE\\CCOmem", "RawApi"));
    }
}
