//! The flows of [`crate::flows`] on a real PC: the real windows, the real question of Windows
//! for administrator rights, and this person's own settings, sign-in entry and folder.
//!
//! This is the only place that asks Windows for administrator rights. Nothing here decides
//! anything.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ccomem_notice::{Answer, Notice};
use ccomem_ports::{Clock, Store, StoreError};
use ccomem_settings::FileStore;
use ccomem_win_setup as win;
use ccomem_win_setup::{ElevateError, HeldFile, Limits, Root, Window, Working};
use ccomem_win_ui as ui;
use ccomem_win_ui::{Choices, ChoicesWords, DefaultButton, Message, MessageAnswer, UiError};
use serde_json::Value;

use crate::carried::{carried, Carried};
use crate::elevated::{self, Step};
use crate::flows::{self, Flow, OwnFolder, Ports, Rights, SignIn, Starter, Windows};
use crate::machine::{hold_own_file, taken, Outcome, Places, WindowsMachine};
use crate::names::{FolderPath, ENTRY, RUNNING_FILE, SETTINGS_FILE, SETUP_FILE};
use crate::sentences::{CLOSE_BUTTON, WINDOW_TITLE};
use crate::status::{Ended, Status};

/// Whether this process has administrator rights. If Windows does not say, it counts as
/// having none: the steps that need them are then refused, or Windows is asked for them.
pub fn has_rights() -> bool {
    win::is_elevated().unwrap_or(false)
}

/// Takes a step with the rights of this process, in the places of this PC.
pub fn take(step: Step, carried: &[Carried]) -> Ended {
    match Places::of_this_pc() {
        Some(places) => elevated::take(&mut WindowsMachine::new(places), carried, step),
        None => step.without_places().into(),
    }
}

/// Goes through a flow on this PC. When Windows does not name the machine's program folder
/// nothing can be done, and the person is told so.
pub fn go(flow: Flow) -> Status {
    let Some(install_folder) = taken(win::program_folder()).map(|folder| folder.ccomem()) else {
        let no_folder = match flow {
            Flow::Install { .. } => Status::ProgramFolder,
            Flow::Uninstall => Status::NotAllRemoved,
            Flow::Raw(_) => Status::RawNotSwitched,
        };
        // If this window cannot be shown either, the status still says it.
        let _ = ui::show_message(&Message {
            title: WINDOW_TITLE,
            main: no_folder.sentence(),
            text: "",
            yes: CLOSE_BUTTON,
            no: None,
            box_text: None,
            default: DefaultButton::Yes,
        });
        return no_folder;
    };
    let own_folder = taken(win::local_app_data_folder()).map(|folder| folder.ccomem());
    let installed_setup = Path::new(install_folder.as_str()).join(SETUP_FILE);
    let own_file = win::own_file();
    // From before Windows is asked until the end, nobody can put another program in the
    // place of this one. So what the person says yes to is what then runs.
    let own = own_file
        .clone()
        .and_then(|own| hold_own_file(&own, &install_folder));
    // When nobody knows where setup runs from, the step with administrator rights takes the
    // way over the restart, and so the person is told of the restart.
    let from_install_folder = own_file
        .and_then(|own| win::same_file(&own, &installed_setup))
        .unwrap_or(true);

    let mut ports = Ports {
        windows: &mut RealWindows::default(),
        rights: &mut RealRights(own),
        store: &mut OwnSettings::in_folder(own_folder.as_ref()),
        sign_in: &mut SignInOf(Root::this_account()),
        starter: &mut InstalledPrograms(PathBuf::from(install_folder.as_str())),
        own_folder: &mut FolderOf(own_folder.map(|folder| PathBuf::from(folder.as_str()))),
        clock: &PcClock,
        install_folder: &install_folder,
        from_install_folder,
    };
    flows::go(&mut ports, flow)
}

/// The windows of `ccomem-win-ui`, and the one that stands there while setup is at work.
#[derive(Default)]
struct RealWindows(Option<Working>);

impl Windows for RealWindows {
    fn can_show(&self) -> bool {
        ui::can_show_window()
    }

    fn notice(&mut self, notice: &Notice, share: bool, again: bool) -> Result<Answer, UiError> {
        match again {
            true => ui::show_notice(notice, share, true),
            false => ui::show_new_notice(notice, share),
        }
    }

    fn choices(
        &mut self,
        words: &ChoicesWords<'_>,
        with_service: bool,
    ) -> Result<Option<Choices>, UiError> {
        ui::show_choices(words, with_service)
    }

    fn message(&mut self, message: &Message<'_>) -> Result<MessageAnswer, UiError> {
        ui::show_message(message)
    }

    fn question_in_front(&mut self, question: &Message<'_>) -> Result<MessageAnswer, UiError> {
        ui::show_message_in_front(question)
    }

    fn at_work(&mut self, text: &str) {
        self.0 = Some(Working::show(WINDOW_TITLE, text));
    }

    fn work_is_done(&mut self) {
        self.0 = None;
    }
}

/// The rights of this process, and Windows' question for more. It keeps hold of the file of
/// this program. Without that Windows is not asked.
struct RealRights(Outcome<Option<HeldFile>>);

impl Rights for RealRights {
    fn is_elevated(&self) -> bool {
        has_rights()
    }

    fn ask_windows(&mut self, words: &[&str]) -> Result<u32, ElevateError> {
        match &self.0 {
            Ok(_) => win::run_elevated(words),
            Err(error) => Err(ElevateError::Failed(error.code)),
        }
    }

    fn take_here(&mut self, step: Step) -> Ended {
        take(step, carried())
    }
}

/// The settings of the person who runs setup. Without a file that can be used nothing is
/// kept there, nothing can be written, and a damaged file stays as it is.
struct OwnSettings(Option<FileStore>);

impl OwnSettings {
    fn in_folder(folder: Option<&FolderPath>) -> OwnSettings {
        let file = folder.map(|folder| Path::new(folder.as_str()).join(SETTINGS_FILE));
        OwnSettings(file.and_then(|file| FileStore::open(&file).ok()))
    }
}

impl Store for OwnSettings {
    fn get(&self, key: &str) -> Option<Value> {
        self.0.as_ref()?.get(key)
    }

    fn set(&mut self, key: &str, value: Option<Value>) -> Result<(), StoreError> {
        match &mut self.0 {
            Some(file) => file.set(key, value),
            None => Err(StoreError::CouldNotWrite),
        }
    }
}

/// The sign-in entry in this half of the registry.
struct SignInOf(Root);

impl SignIn for SignInOf {
    fn set(&mut self, command: Option<&str>) -> Outcome<()> {
        win::set_sign_in_entry(&self.0, ENTRY, command)
    }
}

/// The programs in this folder.
struct InstalledPrograms(PathBuf);

impl Starter for InstalledPrograms {
    fn start(&mut self, file: &str, words: &[&str], window: Window) -> Outcome<()> {
        win::start_program(&self.0.join(file), words, window).map(drop)
    }

    fn run(
        &mut self,
        file: &str,
        words: &[&str],
        window: Window,
        limit: Option<Duration>,
    ) -> Outcome<Option<u32>> {
        win::start_program(&self.0.join(file), words, window)?.wait(limit)
    }
}

/// The person's own folder. When Windows does not name it, it cannot be removed.
struct FolderOf(Option<PathBuf>);

impl OwnFolder for FolderOf {
    fn has_running_app(&self) -> bool {
        // Where Windows does not say, none is started again that may not have run.
        let file = self.0.as_ref().map(|folder| folder.join(RUNNING_FILE));
        file.is_some_and(|file| win::is_held(&file).unwrap_or(false))
    }

    fn remove(&mut self) -> bool {
        self.0.as_ref().is_some_and(|folder| {
            win::remove_tree(folder, Limits::USUAL).is_ok_and(|removed| removed.left.is_empty())
        })
    }
}

/// The clock of this PC.
struct PcClock;

impl Clock for PcClock {
    fn now(&self) -> u64 {
        // A clock that stands before 1970 counts as 1970.
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use ccomem_ports::{Clock, Store, StoreError};
    use ccomem_win_setup::Window;
    use serde_json::json;

    use super::{FolderOf, InstalledPrograms, OwnFolder, OwnSettings, PcClock, Starter};
    use crate::names::FolderPath;
    use crate::status::Status;
    use crate::words::{parse, Command, Switch};

    /// A new folder of the test's own under the system's temporary folder. It is removed
    /// when the test ends, also when the test fails.
    struct TestFolder(PathBuf);

    impl TestFolder {
        fn new() -> TestFolder {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("CCOmem-test-wiring-{}-{count}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir(&folder).expect("a new folder for the test");
            TestFolder(folder)
        }

        /// CCOmem's folder in it. It is not made.
        fn ccomem(&self) -> FolderPath {
            FolderPath::new(self.0.to_str().expect("plain text"))
                .expect("a folder")
                .ccomem()
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The first install makes the person's folder and their settings file.
    #[test]
    fn settings_are_kept_in_the_persons_folder() {
        let test = TestFolder::new();
        let folder = test.ccomem();

        let mut settings = OwnSettings::in_folder(Some(&folder));
        assert_eq!(settings.get("start"), None);
        assert!(!PathBuf::from(folder.as_str()).exists());
        assert_eq!(settings.set("start", Some(json!("ask"))), Ok(()));

        assert_eq!(settings.get("start"), Some(json!("ask")));
        let file = fs::read(test.0.join("CCOmem").join("settings.json")).expect("the file");
        let kept: serde_json::Value = serde_json::from_slice(&file).expect("it is JSON");
        assert_eq!(kept, json!({"start": "ask"}));
    }

    /// A damaged file gives nothing, takes nothing, and stays as it is.
    #[test]
    fn a_damaged_file_is_left_alone() {
        let test = TestFolder::new();
        let file = test.0.join("CCOmem").join("settings.json");
        fs::create_dir(test.0.join("CCOmem")).expect("a folder");
        fs::write(&file, "{\"site\": ").expect("a damaged file");

        for mut settings in [
            OwnSettings::in_folder(Some(&test.ccomem())),
            OwnSettings::in_folder(None),
        ] {
            assert_eq!(settings.get("site"), None);
            let kept = settings.set("start", Some(json!("ask")));
            assert_eq!(kept, Err(StoreError::CouldNotWrite));
        }
        assert_eq!(fs::read(&file).expect("the file"), b"{\"site\": ");
    }

    #[test]
    fn the_persons_folder_is_removed_whole() {
        let test = TestFolder::new();
        let folder = test.0.join("CCOmem");
        fs::create_dir(&folder).expect("a folder");
        fs::write(folder.join("settings.json"), "{}").expect("a file");
        fs::write(test.0.join("other.txt"), "stays").expect("a file");

        assert!(FolderOf(Some(folder.clone())).remove());
        assert!(!folder.exists());
        assert!(test.0.join("other.txt").exists());
        // One that is not there is no failure, and one that nobody can name is.
        assert!(FolderOf(Some(folder)).remove());
        assert!(!FolderOf(None).remove());
    }

    /// A CCOmem that runs holds a file, as `crates/app/src/state.rs` has it: the one in the
    /// background lets others read it, and the one in a console does not. A command that only
    /// keeps CCOmem from starting for a moment lets others write, and is none.
    #[test]
    fn a_running_app_is_seen_by_its_file() {
        let test = TestFolder::new();
        let folder = FolderOf(Some(test.0.clone()));
        assert!(!folder.has_running_app());
        assert!(!FolderOf(None).has_running_app());

        for (share, runs) in [(0, true), (1, true), (2, false)] {
            let held = fs::File::options()
                .write(true)
                .create_new(true)
                .share_mode(share)
                .open(test.0.join("run.lock"))
                .expect("a file");
            assert_eq!(folder.has_running_app(), runs, "{share}");
            drop(held);
            assert!(!folder.has_running_app(), "a file that was left is no app");
            fs::remove_file(test.0.join("run.lock")).expect("removed");
        }
        let app = include_str!("../../app/src/state.rs");
        assert!(app.contains("\"run.lock\""));
    }

    /// CCOmem's window starts setup with these words, and knows two of its numbers.
    #[test]
    fn the_app_knows_the_words_and_the_numbers() {
        let app = include_str!("../../win-user/src/programs.rs");
        for (words, command) in [
            ("uninstall", Command::Uninstall),
            ("raw on", Command::Raw(Switch::On)),
            ("raw off", Command::Raw(Switch::Off)),
        ] {
            assert!(app.contains(&format!(" => \"{words}\",")), "{words}");
            let words: Vec<&str> = words.split(' ').collect();
            assert_eq!(parse(&words), Ok(command));
        }
        let app = include_str!("../../app/src/window/outcome.rs");
        for (name, status) in [
            ("CANCELLED", Status::Cancelled),
            ("AT_NEXT_START", Status::RawAtNextStart),
        ] {
            let line = format!("const {name}: u32 = {};", status.code());
            assert!(app.contains(&line), "{line}");
        }
    }

    #[test]
    fn a_program_that_is_not_there_is_an_error() {
        let test = TestFolder::new();
        let mut programs = InstalledPrograms(test.0.clone());

        assert!(programs
            .start("ccomemw.exe", &["run"], Window::Detached)
            .is_err());
        assert!(programs
            .run("ccomem.exe", &["unlink"], Window::Hidden, None)
            .is_err());
    }

    /// The clock counts in seconds since 1970: later than the first second of 2026.
    #[test]
    fn the_clock_tells_the_time() {
        assert!(PcClock.now() > 1_767_225_600);
    }
}
