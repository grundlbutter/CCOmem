//! What the steps with administrator rights need of a PC, one method for each step: the
//! trait [`Machine`]. The steps themselves, and their order, are in [`crate::elevated`].
//!
//! [`WindowsMachine`] is the real one. It works in the [`Places`] it is given: the program
//! gives it the places of this PC, which it asks Windows for, and a test gives it folders and
//! registry keys of its own.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use ccomem_win_setup as win;
use ccomem_win_setup::{
    HeldFile, Inspected, Limits, NewOwner, Root, ServiceConfig, ServiceStart, ServiceState,
    UninstallEntry, Who, WinError, NO_NUMBER,
};

use crate::carried::NAMES;
use crate::names::{
    quoted_folder, reader_command, uninstall_command, FolderPath, ENTRY, SERVICE, SETUP_FILE,
    START_MENU_FILE,
};
use crate::plan::{Facts, Seen, ServiceSeen, StartType};
use crate::sentences::{
    INSTALLED_PROGRAM_NAME, PUBLISHER, SERVICE_DESCRIPTION, SERVICE_DISPLAY_NAME,
};

/// The longest wait for the service to stop, and for it to be gone.
pub const LONGEST_WAIT: Duration = Duration::from_secs(15);

/// The longest wait for the service to run. Windows itself gives a service 30 seconds to say
/// its first word.
const LONGEST_START: Duration = Duration::from_secs(35);

/// The longest wait for a program that has just ended to let go of its file.
const LONGEST_IN_USE: Duration = Duration::from_secs(3);

/// The largest file that is read back or copied. Setup itself is the largest: three files of
/// less than 32 MiB each, and its own code.
const LARGEST_FILE: u64 = 128 * 1024 * 1024;

/// The largest file of an entry in the Start menu that is read back.
const LARGEST_START_ENTRY: u64 = 64 * 1024;

/// What a step gives back. The error names the Windows call that failed and its number.
pub type Outcome<T> = Result<T, WinError>;

/// One of the folders that setup owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// CCOmem's folder in the machine's program folder.
    Install,
    /// CCOmem's folder in the machine's program-data folder.
    Data,
    /// The reader's folder in it.
    Reader,
}

/// A PC, as the steps with administrator rights see it.
///
/// A file is named by its name in the install folder: one of the three programs, or the copy
/// of setup. Its "new file" lies beside it, with `.new` after the name. So does a copy of
/// the old file while files are put in place, with `.old`, and a file that was set aside
/// until the next restart, with `.gone`.
pub trait Machine {
    /// The state of the reader's service.
    fn service_state(&mut self) -> Outcome<ServiceState>;
    /// Stops the service and waits until its process has ended.
    fn stop_service(&mut self) -> Outcome<()>;
    /// Starts the service and waits until it runs.
    fn start_service(&mut self) -> Outcome<()>;
    /// Makes the service, or changes the one that is there.
    fn register_service(&mut self, start: ServiceStart) -> Outcome<()>;
    /// Removes the service, when there is one, and waits until it is gone.
    fn remove_service(&mut self) -> Outcome<()>;

    /// What is in the place of a folder.
    fn inspect(&mut self, place: Place) -> Outcome<Inspected>;
    /// Makes a folder, with its access list and administrators as its owner.
    fn make_folder(&mut self, place: Place) -> Outcome<()>;
    /// Sets the access list of a folder that is there.
    fn put_access_list(&mut self, place: Place) -> Outcome<()>;

    /// Whether a file in the install folder is in use, and stays so for a few seconds.
    fn in_use(&mut self, file: &str) -> Outcome<bool>;
    /// Removes the new file beside a file, when there is one.
    fn remove_new(&mut self, file: &str) -> Outcome<()>;
    /// Writes the new file beside a file, and flushes it.
    fn write_new(&mut self, file: &str, bytes: &[u8]) -> Outcome<()>;
    /// Reads the new file back.
    fn read_new(&mut self, file: &str) -> Outcome<Vec<u8>>;
    /// Puts the new file in the place of the file.
    fn put_in_place(&mut self, file: &str) -> Outcome<()>;

    /// Keeps a copy of a file beside it, over a copy that was left. Gives whether there was
    /// a file to keep.
    fn keep_old(&mut self, file: &str) -> Outcome<bool>;
    /// Puts the copy back in the place of the file, or removes the file when there was no
    /// old one.
    fn put_back(&mut self, file: &str, had_old: bool) -> Outcome<()>;
    /// Removes that copy, when there is one.
    fn remove_old(&mut self, file: &str) -> Outcome<()>;

    /// Whether this setup program runs from the install folder.
    fn runs_from_install_folder(&mut self) -> Outcome<bool>;
    /// The bytes of this setup program.
    fn own_bytes(&mut self) -> Outcome<Vec<u8>>;

    /// Writes the entry in Windows' list of installed programs, with the size in bytes.
    fn write_entry(&mut self, size: u64) -> Outcome<()>;
    /// Whether that entry is there. Only somebody with administrator rights can write it, so
    /// it shows that setup was here.
    fn has_entry(&mut self) -> Outcome<bool>;
    /// Removes that entry.
    fn remove_entry(&mut self) -> Outcome<()>;
    /// Adds the install folder to the machine's search path, unless it is in it already.
    fn add_to_search_path(&mut self) -> Outcome<()>;
    /// Takes the install folder out of it.
    fn remove_from_search_path(&mut self) -> Outcome<()>;
    /// The install folder, as Windows names it.
    fn install_folder(&self) -> FolderPath;
    /// Writes the file of CCOmem's entry in everybody's Start menu: beside its place first, and
    /// into it when it reads back as it was written. An entry that is there already is replaced.
    fn write_start_entry(&mut self, bytes: &[u8]) -> Outcome<()>;
    /// Removes that entry, when there is one. The folder is Windows' own, and stays.
    fn remove_start_entry(&mut self) -> Outcome<()>;
    /// Writes the value that switches raw access on, or removes it.
    fn set_raw(&mut self, on: bool) -> Outcome<()>;
    /// Removes CCOmem's own key of the machine.
    fn remove_raw_key(&mut self) -> Outcome<()>;

    /// Removes the data folder when nothing is in it, or nothing but an empty folder in the
    /// place of the reader's. Anything else in it is an error.
    fn remove_empty_data(&mut self) -> Outcome<()>;
    /// Removes the data folder with all that is in it. Gives whether nothing is left.
    fn remove_data(&mut self) -> Outcome<bool>;
    /// Removes a file from the install folder.
    fn remove_file(&mut self, file: &str) -> Outcome<()>;
    /// Gives a file another name and has Windows remove it at the next restart. This works
    /// with a program that is running, and a later install can use the name again.
    fn set_aside(&mut self, file: &str) -> Outcome<()>;
    /// Removes a file that was set aside, when there is one.
    fn remove_aside(&mut self, file: &str) -> Outcome<()>;
    /// Whether the install folder holds nothing but the copy of setup and files that were
    /// set aside.
    fn only_setup_is_left(&mut self) -> Outcome<bool>;
    /// Removes the install folder, which is empty.
    fn remove_install_folder(&mut self) -> Outcome<()>;
    /// Has Windows remove the install folder at the next restart, after what was set aside.
    /// Windows leaves it when something is in it by then.
    fn install_folder_goes_at_restart(&mut self) -> Outcome<()>;
}

/// All that Windows is told about the reader's service.
///
/// Its access list is the one that Windows gives every service, with one right more for the
/// people who are signed in at the PC (`IU`): `RP`, to start it. They can ask about it
/// (`CC`, `LC`, `SW`, `LO`, `CR`, `RC`), as they can with every service, and they can neither
/// stop it (`WP`) nor change it (`DC`, `WD`, `WO`). `SY` is the system, `BA` the
/// administrators, and `SU` other services.
pub fn service_config(install_folder: &FolderPath, start: ServiceStart) -> ServiceConfig {
    ServiceConfig {
        display_name: SERVICE_DISPLAY_NAME.to_string(),
        description: SERVICE_DESCRIPTION.to_string(),
        command: reader_command(install_folder, start == ServiceStart::OnDemand),
        account: "LocalSystem".to_string(),
        start,
        access_list: "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)\
                      (A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)\
                      (A;;CCLCSWRPLOCRRC;;;IU)\
                      (A;;CCLCSWLOCRRC;;;SU)"
            .to_string(),
    }
}

/// The entry in Windows' list of installed programs, for an install of this size in bytes.
pub fn uninstall_entry(install_folder: &FolderPath, size: u64) -> UninstallEntry {
    UninstallEntry {
        key: ENTRY.to_string(),
        display_name: INSTALLED_PROGRAM_NAME.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        publisher: PUBLISHER.to_string(),
        install_folder: quoted_folder(install_folder),
        uninstall_command: uninstall_command(install_folder),
        size_in_kib: u32::try_from(size.div_ceil(1024)).unwrap_or(u32::MAX),
    }
}

/// Where a [`WindowsMachine`] works.
#[derive(Debug, Clone)]
pub struct Places {
    /// CCOmem's folder in the machine's program folder.
    pub install_folder: FolderPath,
    /// CCOmem's folder in the machine's program-data folder.
    pub data_folder: FolderPath,
    /// The folder of everybody's Start menu. It is Windows' own.
    pub start_menu: FolderPath,
    /// The file of this program.
    pub own_file: PathBuf,
    /// The machine's half of the registry.
    pub registry: Root,
    /// The name of the reader's service.
    pub service: String,
    /// Whose the folders are that are made.
    pub owner: NewOwner,
}

impl Places {
    /// The places of this PC, as Windows names them.
    pub fn of_this_pc() -> Option<Places> {
        let program_data = taken(win::program_data_folder())?;
        Some(Places {
            install_folder: taken(win::program_folder())?.ccomem(),
            data_folder: program_data.ccomem(),
            start_menu: program_data.start_menu(),
            own_file: win::own_file().ok()?,
            registry: Root::machine(),
            service: SERVICE.to_string(),
            owner: NewOwner::Administrators,
        })
    }
}

/// A folder that Windows named, when its path is one that setup takes.
pub(crate) fn taken(folder: Outcome<PathBuf>) -> Option<FolderPath> {
    FolderPath::new(folder.ok()?.to_str()?)
}

/// A real PC, seen through the calls of Windows.
#[derive(Debug)]
pub struct WindowsMachine {
    places: Places,
    /// The file of this program, held from the start. What is copied into the install
    /// folder is then the program that runs, and not one that was put in its place since.
    own: Outcome<Option<HeldFile>>,
}

impl WindowsMachine {
    /// A PC on which setup works in these places.
    pub fn new(places: Places) -> WindowsMachine {
        let own = hold_own_file(&places.own_file, &places.install_folder);
        WindowsMachine { places, own }
    }

    fn folder(&self, place: Place) -> PathBuf {
        PathBuf::from(match place {
            Place::Install => self.places.install_folder.as_str().to_string(),
            Place::Data => self.places.data_folder.as_str().to_string(),
            Place::Reader => self.places.data_folder.reader().as_str().to_string(),
        })
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder(Place::Install).join(name)
    }

    fn new_file(&self, name: &str) -> PathBuf {
        self.file(&format!("{name}.new"))
    }

    fn old_file(&self, name: &str) -> PathBuf {
        self.file(&format!("{name}.old"))
    }

    fn aside(&self, name: &str) -> PathBuf {
        self.file(&aside_name(name))
    }

    /// The file of the entry in the Start menu, and the new one beside it.
    fn start_entry(&self) -> (PathBuf, PathBuf) {
        let file = Path::new(self.places.start_menu.as_str()).join(START_MENU_FILE);
        let new = file.with_extension("lnk.new");
        (file, new)
    }
}

/// The name of a file that was set aside.
fn aside_name(name: &str) -> String {
    format!("{name}.gone")
}

/// Holds the file of this program, so that nobody can put another one in its place. In the
/// install folder only administrators could, and setup must be able to rename itself there,
/// so then nothing is held.
pub(crate) fn hold_own_file(own: &Path, install_folder: &FolderPath) -> Outcome<Option<HeldFile>> {
    let installed = Path::new(install_folder.as_str()).join(SETUP_FILE);
    if win::same_file(own, &installed)? {
        return Ok(None);
    }
    HeldFile::hold(own).map(Some)
}

/// Who may do what in a folder of setup.
fn who(place: Place) -> Who {
    match place {
        Place::Install => Who::EveryoneReads,
        Place::Data | Place::Reader => Who::AdminsOnly,
    }
}

impl Machine for WindowsMachine {
    fn service_state(&mut self) -> Outcome<ServiceState> {
        win::service_state(&self.places.service)
    }

    fn stop_service(&mut self) -> Outcome<()> {
        win::stop_and_wait(&self.places.service, LONGEST_WAIT)
    }

    fn start_service(&mut self) -> Outcome<()> {
        win::start_and_wait(&self.places.service, LONGEST_START)
    }

    fn register_service(&mut self, start: ServiceStart) -> Outcome<()> {
        let config = service_config(&self.places.install_folder, start);
        win::create_or_change(&self.places.service, &config)
    }

    fn remove_service(&mut self) -> Outcome<()> {
        win::remove(&self.places.service, LONGEST_WAIT)
    }

    fn inspect(&mut self, place: Place) -> Outcome<Inspected> {
        win::inspect(&self.folder(place))
    }

    fn make_folder(&mut self, place: Place) -> Outcome<()> {
        win::make_protected_folder(&self.folder(place), who(place), self.places.owner)
    }

    fn put_access_list(&mut self, place: Place) -> Outcome<()> {
        win::put_access_list(&self.folder(place), who(place))
    }

    fn in_use(&mut self, file: &str) -> Outcome<bool> {
        win::stays_in_use(&self.file(file), LONGEST_IN_USE)
    }

    fn remove_new(&mut self, file: &str) -> Outcome<()> {
        win::remove_file(&self.new_file(file))
    }

    fn write_new(&mut self, file: &str, bytes: &[u8]) -> Outcome<()> {
        win::write_new(&self.new_file(file), bytes)
    }

    fn read_new(&mut self, file: &str) -> Outcome<Vec<u8>> {
        win::read_whole(&self.new_file(file), LARGEST_FILE)
    }

    fn put_in_place(&mut self, file: &str) -> Outcome<()> {
        win::replace(&self.new_file(file), &self.file(file))
    }

    fn keep_old(&mut self, file: &str) -> Outcome<bool> {
        self.remove_old(file)?;
        if !win::exists(&self.file(file))? {
            return Ok(false);
        }
        let bytes = win::read_whole(&self.file(file), LARGEST_FILE)?;
        win::write_new(&self.old_file(file), &bytes).map(|()| true)
    }

    fn put_back(&mut self, file: &str, had_old: bool) -> Outcome<()> {
        let back = |machine: &WindowsMachine| match had_old {
            true => win::replace(&machine.old_file(file), &machine.file(file)),
            false => win::remove_file(&machine.file(file)),
        };
        // Somebody may have started the new file already. Then it is moved away first.
        back(self).or_else(|_| {
            self.set_aside(file)?;
            back(self)
        })
    }

    fn remove_old(&mut self, file: &str) -> Outcome<()> {
        win::remove_file(&self.old_file(file))
    }

    fn runs_from_install_folder(&mut self) -> Outcome<bool> {
        win::same_file(&self.places.own_file, &self.file(SETUP_FILE))
    }

    fn own_bytes(&mut self) -> Outcome<Vec<u8>> {
        match &self.own {
            Ok(Some(held)) => held.read_whole(LARGEST_FILE),
            Ok(None) => win::read_whole(&self.places.own_file, LARGEST_FILE),
            Err(error) => Err(*error),
        }
    }

    fn write_entry(&mut self, size: u64) -> Outcome<()> {
        let entry = uninstall_entry(&self.places.install_folder, size);
        win::write_uninstall_entry(&self.places.registry, &entry)
    }

    fn has_entry(&mut self) -> Outcome<bool> {
        win::has_uninstall_entry(&self.places.registry, ENTRY)
    }

    fn remove_entry(&mut self) -> Outcome<()> {
        win::remove_uninstall_entry(&self.places.registry, ENTRY)
    }

    fn add_to_search_path(&mut self) -> Outcome<()> {
        let folder = self.places.install_folder.as_str();
        win::add_to_search_path(&self.places.registry, folder)
    }

    fn remove_from_search_path(&mut self) -> Outcome<()> {
        let folder = self.places.install_folder.as_str();
        win::remove_from_search_path(&self.places.registry, folder)
    }

    fn install_folder(&self) -> FolderPath {
        self.places.install_folder.clone()
    }

    fn write_start_entry(&mut self, bytes: &[u8]) -> Outcome<()> {
        let (file, new) = self.start_entry();
        // One that was left when the PC went off in between.
        win::remove_file(&new)?;
        let placed = win::write_new(&new, bytes)
            .and_then(|()| win::read_whole(&new, LARGEST_START_ENTRY))
            .and_then(|read| match read == bytes {
                true => win::replace(&new, &file),
                false => Err(WinError {
                    call: "an entry that is not as it was written",
                    code: NO_NUMBER,
                }),
            });
        if placed.is_err() {
            // The first failure is the one to tell of.
            let _ = win::remove_file(&new);
        }
        placed
    }

    fn remove_start_entry(&mut self) -> Outcome<()> {
        let (file, new) = self.start_entry();
        let removed = win::remove_file(&new);
        win::remove_file(&file).and(removed)
    }

    fn set_raw(&mut self, on: bool) -> Outcome<()> {
        win::set_raw(&self.places.registry, on)
    }

    fn remove_raw_key(&mut self) -> Outcome<()> {
        win::remove_raw_key(&self.places.registry)
    }

    fn remove_empty_data(&mut self) -> Outcome<()> {
        win::remove_empty_folder(&self.folder(Place::Reader))?;
        win::remove_empty_folder(&self.folder(Place::Data))
    }

    fn remove_data(&mut self) -> Outcome<bool> {
        let removed = win::remove_tree(&self.folder(Place::Data), Limits::USUAL)?;
        Ok(removed.left.is_empty())
    }

    fn remove_file(&mut self, file: &str) -> Outcome<()> {
        let file = self.file(file);
        // A program that was ended a moment ago may still have it.
        win::remove_file(&file).or_else(|error| match win::stays_in_use(&file, LONGEST_IN_USE) {
            Ok(false) => win::remove_file(&file),
            _ => Err(error),
        })
    }

    fn only_setup_is_left(&mut self) -> Outcome<bool> {
        let [reader, app, quiet_app] = NAMES.map(aside_name);
        let setup = aside_name(SETUP_FILE);
        let ours = [SETUP_FILE, &setup, &reader, &app, &quiet_app];
        win::holds_only(&self.folder(Place::Install), &ours)
    }

    fn remove_install_folder(&mut self) -> Outcome<()> {
        win::remove_empty_folder(&self.folder(Place::Install))
    }

    fn set_aside(&mut self, file: &str) -> Outcome<()> {
        let (file, aside) = (self.file(file), self.aside(file));
        win::replace(&file, &aside)?;
        win::mark_for_removal_at_restart(&aside).inspect_err(|_| {
            // Under its own name it is at least where the next removal looks for it.
            let _ = win::replace(&aside, &file);
        })
    }

    fn remove_aside(&mut self, file: &str) -> Outcome<()> {
        win::remove_file(&self.aside(file))
    }

    fn install_folder_goes_at_restart(&mut self) -> Outcome<()> {
        win::mark_for_removal_at_restart(&self.folder(Place::Install))
    }
}

/// What the word `plan` has to know about this PC. It is only looked at: nothing is changed,
/// and no administrator rights are needed.
pub fn facts_of_this_pc() -> Facts {
    let program_folder = taken(win::program_folder());
    let program_data_folder = taken(win::program_data_folder());
    let local_data_folder = taken(win::local_app_data_folder());
    let install = program_folder.as_ref().map(FolderPath::ccomem);
    let data = program_data_folder.as_ref().map(FolderPath::ccomem);

    let folder = |folder: Option<FolderPath>| {
        folder.map_or(Seen::NotLookedAt, |folder| seen(folder.as_str().as_ref()))
    };
    let file = |name: &str| {
        install.as_ref().map_or(Seen::NotLookedAt, |install| {
            seen(&Path::new(install.as_str()).join(name))
        })
    };
    Facts {
        install_folder: folder(install.clone()),
        programs: NAMES.map(file),
        setup_copy: file(SETUP_FILE),
        reader_folder: folder(data.as_ref().map(FolderPath::reader)),
        data_folder: folder(data),
        settings_folder: folder(local_data_folder.as_ref().map(FolderPath::ccomem)),
        service: service_seen(win::service_start(SERVICE)),
        program_folder,
        program_data_folder,
        local_data_folder,
    }
}

/// Whether there is something in this place. Where Windows does not say, nobody looked.
fn seen(path: &Path) -> Seen {
    match win::exists(path) {
        Ok(true) => Seen::Present,
        Ok(false) => Seen::Absent,
        Err(_) => Seen::NotLookedAt,
    }
}

/// The same for the service.
fn service_seen(start: Outcome<Option<ServiceStart>>) -> ServiceSeen {
    match start {
        Ok(None) => ServiceSeen::Absent,
        Ok(Some(start)) => ServiceSeen::Present(match start {
            ServiceStart::Automatic => StartType::Automatic,
            ServiceStart::OnDemand => StartType::OnDemand,
            ServiceStart::Disabled => StartType::Disabled,
            ServiceStart::Other => StartType::Other,
        }),
        Err(_) => ServiceSeen::NotLookedAt,
    }
}

#[cfg(test)]
mod tests {
    use super::{service_config, service_seen, uninstall_entry, ServiceStart, WinError};
    use crate::names::FolderPath;
    use crate::plan::{ServiceSeen, StartType};

    fn install_folder() -> FolderPath {
        FolderPath::new("X:\\Program Files")
            .expect("a folder")
            .ccomem()
    }

    #[test]
    fn the_service_is_described_like_this() {
        let auto = service_config(&install_folder(), ServiceStart::Automatic);

        assert_eq!(
            auto.command,
            "\"X:\\Program Files\\CCOmem\\ccomem-reader.exe\" service"
        );
        assert_eq!(auto.account, "LocalSystem");
        assert_eq!(auto.start, ServiceStart::Automatic);
        assert_eq!(auto.display_name, "CCO Memory Service (reader)");
        assert_eq!(
            auto.description,
            "Reads this PC's own game characters for CCOmem. Read-only. It has no network code."
        );

        // On demand, only the command and the start type are others.
        let manual = service_config(&install_folder(), ServiceStart::OnDemand);
        assert_eq!(
            manual.command,
            "\"X:\\Program Files\\CCOmem\\ccomem-reader.exe\" service --on-demand"
        );
        let mut same = manual.clone();
        same.command.clone_from(&auto.command);
        same.start = auto.start;
        assert_eq!(same, auto);
    }

    /// People who are signed in at the PC can start the service and ask about it.
    #[test]
    fn people_can_start_it_and_no_more() {
        let list = service_config(&install_folder(), ServiceStart::Automatic).access_list;

        assert_eq!(
            list,
            "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)\
             (A;;CCLCSWRPLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)"
        );
        let entry = list
            .split(['(', ')'])
            .find(|entry| entry.ends_with(";IU"))
            .expect("an entry for them");
        let rights = entry.split(';').nth(2).expect("the rights").as_bytes();
        let rights: Vec<&[u8]> = rights.chunks(2).collect();
        assert!(rights.contains(&&b"RP"[..]), "they can start it");
        for not in [b"DC", b"WP", b"DT", b"SD", b"WD", b"WO"] {
            assert!(!rights.contains(&&not[..]), "{not:?}");
        }
    }

    #[test]
    fn the_entry_is_told_to_windows_like_this() {
        let entry = uninstall_entry(&install_folder(), 1025);

        assert_eq!(entry.key, "CCOmem");
        assert_eq!(entry.display_name, "CCOmem (CCO Memory Service)");
        assert_eq!(entry.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(entry.publisher, "CCOmem contributors");
        assert_eq!(entry.install_folder, "\"X:\\Program Files\\CCOmem\"");
        assert_eq!(
            entry.uninstall_command,
            "\"X:\\Program Files\\CCOmem\\ccomem-setup.exe\" uninstall"
        );
        assert_eq!(entry.size_in_kib, 2);
        assert_eq!(
            uninstall_entry(&install_folder(), u64::MAX).size_in_kib,
            u32::MAX
        );
    }

    #[test]
    fn a_service_not_asked_about_is_not_seen() {
        let call = "OpenServiceW";
        assert_eq!(
            service_seen(Err(WinError { call, code: 5 })),
            ServiceSeen::NotLookedAt
        );
        assert_eq!(service_seen(Ok(None)), ServiceSeen::Absent);
        assert_eq!(
            service_seen(Ok(Some(ServiceStart::OnDemand))),
            ServiceSeen::Present(StartType::OnDemand)
        );
    }
}
