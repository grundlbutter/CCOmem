//! The three steps that setup takes with administrator rights: the install, the removal, and
//! the switch for raw access. Each is written over the trait [`Machine`], in a fixed order.
//!
//! Nothing comes in from outside but one of the fixed words. A step that is refused ends
//! there, and nothing after it is done. A service that setup stopped is started again only
//! when the programs cannot be replaced, or when a switch of raw access failed. Where a call
//! of Windows failed in an install or a switch, its number is given too. A removal goes on
//! after a failure, and says at its end only what is left.

#![forbid(unsafe_code)]

use ccomem_win_setup::{FolderOwner, Inspected, ServiceStart, ServiceState, WinError};

use crate::carried::{Carried, NAMES};
use crate::machine::{Machine, Outcome, Place};
use crate::names::{QUIET_APP_FILE, READER_FILE, SETUP_FILE, SHOW_WORD};
use crate::sha256::Sha256;
use crate::shortcut::shortcut;
use crate::status::{Ended, Left, Status};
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

    /// Whether the step itself ends with this status. With any other one it did not come to
    /// its end: something else ended its program, or it never had the rights.
    pub fn ends_with(self, status: Status) -> bool {
        match status {
            Status::Done => true,
            Status::ReaderNotStarted
            | Status::NotOnSearchPath
            | Status::NoStartEntry
            | Status::NoFiles
            | Status::ProgramFolder
            | Status::StillRunning
            | Status::BadFile
            | Status::DataFolder
            | Status::ServiceNotRegistered
            | Status::ServiceNotStopped
            | Status::NoEntry => matches!(self, Step::Install(_)),
            Status::NotAllRemoved | Status::Left(_) => self == Step::Uninstall,
            Status::RawNotSwitched | Status::RawAtNextStart => matches!(self, Step::Raw(_)),
            Status::Cancelled
            | Status::BadWords
            | Status::NotByItself
            | Status::NoDesktop
            | Status::NotToItsEnd
            | Status::NotStarted => false,
        }
    }
}

/// The status for a call of Windows that failed, with the number that it gave.
fn after(status: Status) -> impl Fn(WinError) -> Ended {
    move |error| Ended::after(status, error.code)
}

/// Takes one step.
pub fn take(machine: &mut dyn Machine, carried: &[Carried], step: Step) -> Ended {
    match step {
        Step::Install(service) => install(machine, carried, service),
        Step::Uninstall => uninstall(machine).into(),
        Step::Raw(switch) => raw(machine, switch == Switch::On),
    }
}

/// The install.
pub fn install(machine: &mut dyn Machine, carried: &[Carried], service: Service) -> Ended {
    match try_install(machine, carried, service) {
        Ok(()) => Status::Done.into(),
        Err(ended) => ended,
    }
}

fn try_install(
    machine: &mut dyn Machine,
    carried: &[Carried],
    service: Service,
) -> Result<(), Ended> {
    if carried.is_empty() {
        return Err(Status::NoFiles.into());
    }

    let not_stopped = after(Status::ServiceNotStopped);
    let service_before = machine.service_state().map_err(&not_stopped)?;
    look_first(machine, carried)?;
    if runs(service_before) {
        machine.stop_service().map_err(&not_stopped)?;
    }

    prepare(machine, Place::Install, Status::ProgramFolder)?;
    let size = match put_programs(machine, carried) {
        Ok(size) => size,
        Err(ended) => {
            if runs(service_before) {
                // The old programs are in their places. Whether the reader goes on with them or
                // not, the install ends with the same status.
                let _ = machine.start_service();
            }
            return Err(ended);
        }
    };

    prepare_data(machine, service_before != ServiceState::NotInstalled)?;

    // The entry is written also when the service cannot be registered. By it, or by the
    // service, the next install knows that the data folder is setup's own.
    let registered = register(machine, service);
    let entry = machine.write_entry(size);
    registered.map_err(after(Status::ServiceNotRegistered))?;

    // From here on CCOmem is installed. Each part is done also when one before it failed, and
    // the first failure in this order is the one to tell of.
    let started = match service {
        Service::Auto => machine.start_service(),
        Service::Manual | Service::NoService => Ok(()),
    };
    let on_search_path = machine.add_to_search_path();
    let in_start_menu = write_start_entry(machine);
    started.map_err(after(Status::ReaderNotStarted))?;
    entry.map_err(after(Status::NoEntry))?;
    on_search_path.map_err(after(Status::NotOnSearchPath))?;
    in_start_menu
}

/// Makes the entry in the Start menu. Where the path of the programs is not plain English text
/// there is none, and then no call of Windows failed.
fn write_start_entry(machine: &mut dyn Machine) -> Result<(), Ended> {
    let bytes = shortcut(&machine.install_folder(), QUIET_APP_FILE, SHOW_WORD)
        .ok_or(Status::NoStartEntry)?;
    machine
        .write_start_entry(&bytes)
        .map_err(after(Status::NoStartEntry))
}

/// Ends the install before anything is changed when it could not go on later: with a folder
/// that setup does not trust, or with a program that a person still runs. The reader's own file
/// is in use for as long as its service runs, so it is looked at after the stop, as all of this
/// is once more.
fn look_first(machine: &mut dyn Machine, carried: &[Carried]) -> Result<(), Ended> {
    let refused = Status::ProgramFolder;
    match machine.inspect(Place::Install).map_err(after(refused))? {
        Inspected::Missing => return Ok(()),
        found if is_ours(Place::Install, found) => {}
        _ => return Err(refused.into()),
    }
    for file in carried.iter().filter(|file| file.name != READER_FILE) {
        refuse_in_use(machine, file.name)?;
    }
    refuse_another_setup(machine).map(|_| ())
}

/// Whether a service in this state has to be stopped before its file is replaced. One that
/// is on its way up or down counts as one that runs.
fn runs(state: ServiceState) -> bool {
    matches!(state, ServiceState::Running | ServiceState::Other)
}

/// Makes a folder of setup, or takes the one that is there: a real folder that only somebody
/// with administrator rights can have made. Anything else in its place ends the install.
fn prepare(machine: &mut dyn Machine, place: Place, refused: Status) -> Result<(), Ended> {
    match machine.inspect(place).map_err(after(refused))? {
        Inspected::Missing => machine.make_folder(place),
        found if is_ours(place, found) => machine.put_access_list(place),
        _ => return Err(refused.into()),
    }
    .map_err(after(refused))
}

/// The data folder, and the reader's folder in it.
///
/// Any account can put a folder where the data folder goes before CCOmem is installed, also
/// one that belongs to the system: a folder that is moved keeps its owner. Files may be in it
/// already, and a handle that is open on it keeps the right to change its access list. So
/// setup goes on with a folder that is there only when Windows lists CCOmem as installed, or
/// when the service was there before this install. Only somebody with administrator rights can
/// have made either, and setup makes both after the folder. The service counts too because the
/// entry can be missing: only the reader puts anything into the folder, and it runs as that
/// service. Without both, an empty folder is removed, and both folders are made new.
fn prepare_data(machine: &mut dyn Machine, had_service: bool) -> Result<(), Ended> {
    let refused = after(Status::DataFolder);
    if machine.has_entry().map_err(&refused)? || had_service {
        prepare(machine, Place::Data, Status::DataFolder)?;
        return prepare(machine, Place::Reader, Status::DataFolder);
    }
    match machine.inspect(Place::Data).map_err(&refused)? {
        Inspected::Missing => {}
        found if is_ours(Place::Data, found) => machine.remove_empty_data().map_err(&refused)?,
        _ => return Err(Status::DataFolder.into()),
    }
    // Neither is looked at again: one that somebody put there meanwhile is an error.
    machine.make_folder(Place::Data).map_err(&refused)?;
    machine.make_folder(Place::Reader).map_err(&refused)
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

/// Puts the carried programs into the install folder, with a copy of this setup program
/// unless it runs from there, and gives their size in bytes. First all are written beside
/// their places and read back. Only when every one of them is as it should be is the first
/// one put in its place.
pub fn put_programs(machine: &mut dyn Machine, carried: &[Carried]) -> Result<u64, Ended> {
    let bad = after(Status::BadFile);
    for file in carried {
        refuse_in_use(machine, file.name)?;
    }
    let from_the_folder = refuse_another_setup(machine)?;

    let setup = machine.own_bytes().map_err(&bad)?;
    let mut files: Vec<New<'_>> = carried
        .iter()
        .map(|file| (file.name, file.bytes, file.sha256))
        .collect();
    if !from_the_folder {
        files.push((SETUP_FILE, &setup, sha256(&setup)));
    }
    put_files(machine, &files)?;

    let programs: u64 = carried.iter().map(|file| file.bytes.len() as u64).sum();
    Ok(programs + setup.len() as u64)
}

/// Ends the install when the copy of setup in the install folder runs and is not this program.
/// Gives whether it is.
fn refuse_another_setup(machine: &mut dyn Machine) -> Result<bool, Ended> {
    let from_the_folder = machine.runs_from_install_folder();
    let from_the_folder = from_the_folder.map_err(after(Status::BadFile))?;
    if !from_the_folder {
        refuse_in_use(machine, SETUP_FILE)?;
    }
    Ok(from_the_folder)
}

/// Ends the install when a file is in use.
fn refuse_in_use(machine: &mut dyn Machine, file: &str) -> Result<(), Ended> {
    match machine.in_use(file).map_err(after(Status::BadFile))? {
        false => Ok(()),
        true => Err(Status::StillRunning.into()),
    }
}

/// A file to put into the install folder: its name, its bytes, and their SHA-256.
type New<'a> = (&'a str, &'a [u8], [u8; 32]);

/// Writes files beside their places, reads them back, and puts them in place. When one is
/// not as it should be, or cannot be put in place, every new file is removed again and the
/// old ones are back.
fn put_files(machine: &mut dyn Machine, files: &[New<'_>]) -> Result<(), Ended> {
    // Each file that is in its place, and whether there was an old one.
    let mut placed: Vec<(&str, bool)> = Vec::new();
    let done = write_new_files(machine, files).and_then(|good| {
        if good {
            place_files(machine, files, &mut placed)?;
        }
        Ok(good)
    });
    let failed: Ended = match done {
        Ok(true) => {
            for (name, _, _) in files {
                // The install stands. An old file that is left is removed by the next one.
                let _ = machine.remove_old(name);
            }
            return Ok(());
        }
        Ok(false) => Status::BadFile.into(),
        Err(error) => after(Status::BadFile)(error),
    };

    // Whether this works or not, the install ends with the same status.
    for (name, had_old) in placed.into_iter().rev() {
        let _ = machine.put_back(name, had_old);
    }
    for (name, _, _) in files {
        let _ = machine.remove_new(name);
        let _ = machine.remove_old(name);
    }
    Err(failed)
}

/// Writes every new file and reads it back. Gives whether all are what they should be.
fn write_new_files(machine: &mut dyn Machine, files: &[New<'_>]) -> Outcome<bool> {
    for (name, bytes, _) in files {
        machine.remove_new(name)?;
        machine.write_new(name, bytes)?;
    }
    for (name, _, expected) in files {
        if sha256(&machine.read_new(name)?) != *expected {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Keeps a copy of every old file, and then puts each new one in its place.
fn place_files<'a>(
    machine: &mut dyn Machine,
    files: &[New<'a>],
    placed: &mut Vec<(&'a str, bool)>,
) -> Outcome<()> {
    let mut kept = Vec::new();
    for (name, _, _) in files {
        kept.push((*name, machine.keep_old(name)?));
    }
    for (name, had_old) in kept {
        machine.put_in_place(name)?;
        placed.push((name, had_old));
    }
    Ok(())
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
        Service::Auto => machine.register_service(ServiceStart::Automatic),
    }
}

/// The removal. Each part is done also when one before it failed. The status names every
/// part that is left.
pub fn uninstall(machine: &mut dyn Machine) -> Status {
    let unless = |removed: bool, part: Left| if removed { Left::NOTHING } else { part };
    let parts = [
        unless(remove_service(machine), Left::SERVICE),
        unless(machine.set_raw(false).is_ok(), Left::ENTRY),
        unless(machine.remove_raw_key().is_ok(), Left::ENTRY),
        unless(machine.remove_from_search_path().is_ok(), Left::ENTRY),
        unless(machine.remove_entry().is_ok(), Left::ENTRY),
        unless(machine.remove_start_entry().is_ok(), Left::ENTRY),
        unless(remove_data(machine), Left::DATA),
        remove_programs(machine),
    ];
    match parts.into_iter().fold(Left::NOTHING, Left::and) {
        Left::NOTHING => Status::Done,
        left => Status::Left(left),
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

/// Removes the programs, the copy of setup and the install folder. A program that is still
/// in use, which the setup that runs from that folder is itself, is set aside: it and then
/// the folder go at the next restart. Gives what is left.
fn remove_programs(machine: &mut dyn Machine) -> Left {
    match machine.inspect(Place::Install) {
        Ok(Inspected::Missing) => return Left::NOTHING,
        Ok(found) if is_ours(Place::Install, found) => {}
        _ => return Left::PROGRAM_FOLDER,
    }

    let mut left = Left::NOTHING;
    // Something waits for the restart, and something cannot go even then.
    let (mut later, mut stuck) = (false, false);
    for file in NAMES.into_iter().chain([SETUP_FILE]) {
        // One that an earlier removal set aside may still run. It is marked already.
        later |= machine.remove_aside(file).is_err();
        stuck |= machine.remove_new(file).is_err();
        stuck |= machine.remove_old(file).is_err();
    }
    for file in NAMES {
        if machine.remove_file(file).is_err() && set_aside(machine, file, &mut later, &mut stuck) {
            left = left.and(Left::PROGRAM_IN_USE);
        }
    }
    // When nobody knows where setup runs from, the restart is the way that always works.
    if machine.runs_from_install_folder().unwrap_or(true) {
        set_aside(machine, SETUP_FILE, &mut later, &mut stuck);
    } else if machine.remove_file(SETUP_FILE).is_err()
        && set_aside(machine, SETUP_FILE, &mut later, &mut stuck)
    {
        left = left.and(Left::PROGRAM_IN_USE);
    }

    // Something else in the folder is not setup's to remove. Then the folder stays.
    if stuck || !machine.only_setup_is_left().unwrap_or(false) {
        return left.and(Left::PROGRAM_FOLDER);
    }
    let folder = if later {
        machine.install_folder_goes_at_restart()
    } else {
        machine.remove_install_folder()
    };
    match folder {
        Ok(_) => left,
        Err(_) => left.and(Left::PROGRAM_FOLDER),
    }
}

/// Has a file that cannot be removed now go at the next restart. Gives whether it will.
fn set_aside(machine: &mut dyn Machine, file: &str, later: &mut bool, stuck: &mut bool) -> bool {
    let goes = machine.set_aside(file).is_ok();
    *(if goes { later } else { stuck }) = true;
    goes
}

/// The switch for raw access. The reader reads it when it starts, so a service that runs is
/// started again. When that fails, raw access is not left switched on, and the service that
/// ran is stopped and started once more. If both work then, raw access is off: who asked for
/// that has it.
///
/// Without a service the person starts the reader themselves, and nobody can start that one
/// again for them. So the end says that it may go on as before.
pub fn raw(machine: &mut dyn Machine, on: bool) -> Ended {
    let mut ran = false;
    let mut switch = || -> Outcome<Status> {
        machine.set_raw(on)?;
        let state = machine.service_state()?;
        ran = runs(state);
        if ran {
            machine.stop_service()?;
            machine.start_service()?;
        }
        Ok(match state {
            ServiceState::NotInstalled => Status::RawAtNextStart,
            _ => Status::Done,
        })
    };
    let error = match switch() {
        Ok(status) => return status.into(),
        Err(error) => error,
    };
    if on {
        // Whether this works or not, the status is the same.
        let _ = machine.set_raw(false);
    }
    if ran {
        let stopped = machine.stop_service();
        let started = machine.start_service();
        if !on && stopped.is_ok() && started.is_ok() {
            return Status::Done.into();
        }
    }
    after(Status::RawNotSwitched)(error)
}
