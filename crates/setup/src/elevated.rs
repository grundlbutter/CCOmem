//! The three steps that setup takes with administrator rights: the install, the removal, and
//! the switch for raw access. Each is written over the trait [`Machine`], in a fixed order.
//!
//! Nothing comes in from outside but one of the fixed words. A step that is refused ends
//! there, and nothing after it is done. A removal goes on after a failure, and says at its
//! end that something is left.

#![forbid(unsafe_code)]

use ccomem_win_setup::{FolderOwner, Inspected, ServiceStart, ServiceState};

use crate::carried::{Carried, NAMES};
use crate::machine::{Machine, Outcome, Place};
use crate::names::SETUP_FILE;
use crate::sha256::Sha256;
use crate::status::Status;
use crate::words::{Service, Switch};

/// One of the steps, as the words name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// `elevated install service=...`
    Install(Service),
    /// `elevated uninstall`
    Uninstall,
    /// `elevated raw on` or `elevated raw off`
    Raw(Switch),
}

impl Step {
    /// The words that setup starts itself with for this step.
    pub fn words(self) -> &'static [&'static str] {
        match self {
            Step::Install(Service::Auto) => &["elevated", "install", "service=auto"],
            Step::Install(Service::Manual) => &["elevated", "install", "service=manual"],
            Step::Install(Service::NoService) => &["elevated", "install", "service=none"],
            Step::Uninstall => &["elevated", "uninstall"],
            Step::Raw(Switch::On) => &["elevated", "raw", "on"],
            Step::Raw(Switch::Off) => &["elevated", "raw", "off"],
        }
    }

    /// How the step ends when Windows does not name the folders that setup works in. Nothing
    /// was done then.
    pub fn without_places(self) -> Status {
        match self {
            Step::Install(_) => Status::ProgramFolder,
            Step::Uninstall => Status::NotAllRemoved,
            Step::Raw(_) => Status::RawNotSwitched,
        }
    }
}

/// Takes one step.
pub fn take(machine: &mut dyn Machine, carried: &[Carried], step: Step) -> Status {
    match step {
        Step::Install(service) => install(machine, carried, service),
        Step::Uninstall => uninstall(machine),
        Step::Raw(switch) => raw(machine, switch == Switch::On),
    }
}

/// The install.
pub fn install(machine: &mut dyn Machine, carried: &[Carried], service: Service) -> Status {
    match try_install(machine, carried, service) {
        Ok(()) => Status::Done,
        Err(status) => status,
    }
}

fn try_install(
    machine: &mut dyn Machine,
    carried: &[Carried],
    service: Service,
) -> Result<(), Status> {
    if carried.is_empty() {
        return Err(Status::NoFiles);
    }

    let not_stopped = |_| Status::ServiceNotStopped;
    if runs(machine.service_state().map_err(not_stopped)?) {
        machine.stop_service().map_err(not_stopped)?;
    }

    prepare(machine, Place::Install, Status::ProgramFolder)?;
    let mut size = put_programs(machine, carried)?;
    size += put_setup(machine)?;

    prepare(machine, Place::Data, Status::DataFolder)?;
    prepare(machine, Place::Reader, Status::DataFolder)?;

    register(machine, service).map_err(|_| Status::ServiceNotRegistered)?;
    machine.write_entry(size).map_err(|_| Status::NoEntry)
}

/// Whether a service in this state has to be stopped before its file is replaced. One that
/// is on its way up or down counts as one that runs.
fn runs(state: ServiceState) -> bool {
    matches!(state, ServiceState::Running | ServiceState::Other)
}

/// Makes a folder of setup, or takes the one that is there: a real folder that only somebody
/// with administrator rights can have made. Anything else in its place ends the install.
fn prepare(machine: &mut dyn Machine, place: Place, refused: Status) -> Result<(), Status> {
    match machine.inspect(place).map_err(|_| refused)? {
        Inspected::Missing => machine.make_folder(place),
        found if is_ours(place, found) => machine.put_access_list(place),
        _ => return Err(refused),
    }
    .map_err(|_| refused)
}

/// Whether what is in the place of a folder is a real folder with an owner that setup goes on
/// with. Windows' own installer is one only where programs are installed.
fn is_ours(place: Place, found: Inspected) -> bool {
    let Inspected::Folder {
        is_link: false,
        owner,
    } = found
    else {
        return false;
    };
    match owner {
        FolderOwner::Administrators | FolderOwner::System => true,
        FolderOwner::Installer => place == Place::Install,
        FolderOwner::Other => false,
    }
}

/// Puts the carried programs into the install folder, and gives their size in bytes. First
/// all are written beside their places and read back. Only when every one of them is as it
/// should be is the first one put in its place.
pub fn put_programs(machine: &mut dyn Machine, carried: &[Carried]) -> Result<u64, Status> {
    for file in carried {
        refuse_in_use(machine, file.name)?;
    }
    let from_the_folder = machine
        .runs_from_install_folder()
        .map_err(|_| Status::BadFile)?;
    if !from_the_folder {
        // The copy of setup is replaced after the programs, so it is looked at now.
        refuse_in_use(machine, SETUP_FILE)?;
    }

    let files: Vec<(&str, &[u8], [u8; 32])> = carried
        .iter()
        .map(|file| (file.name, file.bytes, file.sha256))
        .collect();
    put_files(machine, &files)
}

/// Copies this setup program into the install folder in the same way, unless it runs from
/// there. Gives its size in bytes.
fn put_setup(machine: &mut dyn Machine) -> Result<u64, Status> {
    let bad = |_| Status::BadFile;
    let from_the_folder = machine.runs_from_install_folder().map_err(bad)?;
    let bytes = machine.own_bytes().map_err(bad)?;
    if from_the_folder {
        return Ok(bytes.len() as u64);
    }
    put_files(machine, &[(SETUP_FILE, &bytes, sha256(&bytes))])
}

/// Ends the install when a file is in use.
fn refuse_in_use(machine: &mut dyn Machine, file: &str) -> Result<(), Status> {
    match machine.in_use(file) {
        Ok(false) => Ok(()),
        Ok(true) => Err(Status::StillRunning),
        Err(_) => Err(Status::BadFile),
    }
}

/// Writes files beside their places, reads them back, and puts them in place. When one is
/// not as it should be, every new file is removed again.
fn put_files(machine: &mut dyn Machine, files: &[(&str, &[u8], [u8; 32])]) -> Result<u64, Status> {
    let mut all_put = || -> Outcome<bool> {
        for (name, bytes, _) in files {
            machine.remove_new(name)?;
            machine.write_new(name, bytes)?;
        }
        for (name, _, expected) in files {
            if sha256(&machine.read_new(name)?) != *expected {
                return Ok(false);
            }
        }
        for (name, _, _) in files {
            machine.put_in_place(name)?;
        }
        Ok(true)
    };
    if matches!(all_put(), Ok(true)) {
        return Ok(files.iter().map(|(_, bytes, _)| bytes.len() as u64).sum());
    }
    for (name, _, _) in files {
        // Whether this works or not, the install ends with the same status.
        let _ = machine.remove_new(name);
    }
    Err(Status::BadFile)
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut sha256 = Sha256::new();
    sha256.update(bytes);
    sha256.finish()
}

/// Makes the service as it was chosen, or removes it.
fn register(machine: &mut dyn Machine, service: Service) -> Outcome<()> {
    match service {
        Service::NoService => machine.remove_service(),
        Service::Manual => machine.register_service(ServiceStart::OnDemand),
        Service::Auto => {
            machine.register_service(ServiceStart::Automatic)?;
            machine.start_service()
        }
    }
}

/// The removal. Each part is done also when one before it failed.
pub fn uninstall(machine: &mut dyn Machine) -> Status {
    let parts = [
        remove_service(machine),
        machine.set_raw(false).is_ok(),
        machine.remove_raw_key().is_ok(),
        machine.remove_entry().is_ok(),
        remove_data(machine),
        remove_programs(machine),
    ];
    if parts.into_iter().all(|removed| removed) {
        Status::Done
    } else {
        Status::NotAllRemoved
    }
}

/// Stops the service and removes it. Gives whether both worked.
fn remove_service(machine: &mut dyn Machine) -> bool {
    let stopped = match machine.service_state() {
        Ok(ServiceState::NotInstalled) => return true,
        Ok(ServiceState::Stopped) => true,
        // Also when nobody knows its state: stopping one that does not run is no failure.
        Ok(_) | Err(_) => machine.stop_service().is_ok(),
    };
    let removed = machine.remove_service().is_ok();
    stopped && removed
}

/// Removes the data folder. One that setup would not have gone on with is not setup's to
/// remove, and stays.
fn remove_data(machine: &mut dyn Machine) -> bool {
    match machine.inspect(Place::Data) {
        Ok(Inspected::Missing) => true,
        Ok(found) if is_ours(Place::Data, found) => machine.remove_data().unwrap_or(false),
        _ => false,
    }
}

/// Removes the programs, the copy of setup and the install folder. When setup runs from that
/// folder, its own file and then the folder go at the next restart.
fn remove_programs(machine: &mut dyn Machine) -> bool {
    match machine.inspect(Place::Install) {
        Ok(Inspected::Missing) => return true,
        Ok(found) if is_ours(Place::Install, found) => {}
        _ => return false,
    }

    let mut all = true;
    for file in NAMES {
        all &= machine.remove_file(file).is_ok();
    }
    for file in NAMES.into_iter().chain([SETUP_FILE]) {
        all &= machine.remove_new(file).is_ok();
    }
    // Something else in the folder is not setup's to remove. Then the folder stays.
    let nothing_else = machine.only_setup_is_left().unwrap_or(false);
    // When nobody knows where setup runs from, the restart is the way that always works.
    if machine.runs_from_install_folder().unwrap_or(true) {
        all &= machine.setup_goes_at_restart().is_ok();
        all && nothing_else && machine.install_folder_goes_at_restart().is_ok()
    } else {
        all &= machine.remove_file(SETUP_FILE).is_ok();
        all && nothing_else && machine.remove_install_folder().is_ok()
    }
}

/// The switch for raw access. The reader reads it when it starts, so a service that runs is
/// started again.
pub fn raw(machine: &mut dyn Machine, on: bool) -> Status {
    let mut switch = || -> Outcome<()> {
        machine.set_raw(on)?;
        if runs(machine.service_state()?) {
            machine.stop_service()?;
            machine.start_service()?;
        }
        Ok(())
    };
    match switch() {
        Ok(()) => Status::Done,
        Err(_) => Status::RawNotSwitched,
    }
}
