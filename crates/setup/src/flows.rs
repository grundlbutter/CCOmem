//! What a person goes through when they install CCOmem, remove it, or switch raw access: the
//! windows, the one question of Windows for administrator rights, and what is done as the
//! person afterwards.
//!
//! The flows run without administrator rights. Everything they need from outside is one of
//! the small traits in [`Ports`], so every way through them is tested without a window, a
//! question of Windows, or a change on a PC. The real ones are in [`crate::wiring`].

#![forbid(unsafe_code)]

use std::time::Duration;

use ccomem_notice::{notice, Answer, Decision, Notice, CONSENT_KEY, NOTICE_VERSION};
use ccomem_ports::{Clock, Store};
use ccomem_win_setup::{ElevateError, Window};
use ccomem_win_ui::{Choices, ChoicesWords, DefaultButton, Message, MessageAnswer, Start, UiError};

use crate::elevated::Step;
use crate::machine::Outcome;
use crate::names::{
    sign_in_command, typed_command, FolderPath, APP_FILE, LINK_WORD, QUIET_APP_FILE, RUN_WORD,
    START_KEY, START_WORD, STATUS_WORD, STOP_WORD, UNLINK_WORD,
};
use crate::sentences as say;
use crate::status::{Ended, Left, Status};
use crate::words::{Choice, Switch};

/// The site that CCOmem sends to when the person's settings name no other.
pub const USUAL_SITE: &str = "cco.ccoverwatch.com";

/// The key of the settings under which a person's own site is kept.
const SITE_KEY: &str = "site";

/// The longest wait for a running CCOmem to end.
pub const LONGEST_STOP: Duration = Duration::from_secs(30);

/// The longest wait for the unlinking of this PC before a removal goes on.
pub const LONGEST_UNLINK: Duration = Duration::from_secs(30);

/// One of the three flows, as the words of the program name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// No words, or `--no-service`.
    Install {
        /// The reader becomes a service.
        with_service: bool,
    },
    /// `uninstall`
    Uninstall,
    /// `raw on` or `raw off`
    Raw(Switch),
}

/// Goes through a flow with the person.
pub fn go(ports: &mut Ports<'_>, flow: Flow) -> Status {
    match flow {
        Flow::Install { with_service } => install(ports, with_service),
        Flow::Uninstall => uninstall(ports),
        Flow::Raw(switch) => raw(ports, switch),
    }
}

/// The windows that a person sees.
pub trait Windows {
    /// Whether there is a desktop that a person can see a window on.
    fn can_show(&self) -> bool;
    /// Shows the notice about the person's data and waits for the answer.
    fn notice(&mut self, notice: &Notice, share: bool, again: bool) -> Result<Answer, UiError>;
    /// Shows the page with the choices. `None` is a cancel.
    fn choices(
        &mut self,
        words: &ChoicesWords<'_>,
        with_service: bool,
    ) -> Result<Option<Choices>, UiError>;
    /// Shows a message or a question.
    fn message(&mut self, message: &Message<'_>) -> Result<MessageAnswer, UiError>;
}

/// Administrator rights, and the steps that need them.
pub trait Rights {
    /// Whether this process has them already.
    fn is_elevated(&self) -> bool;
    /// Has Windows ask the person for them, runs setup with them and these words, waits for
    /// its end, and gives the number it ended with.
    fn ask_windows(&mut self, words: &[&str]) -> Result<u32, ElevateError>;
    /// Takes the step in this process, which has the rights.
    fn take_here(&mut self, step: Step) -> Ended;
}

/// The entry among the programs that start when this person signs in.
pub trait SignIn {
    /// Writes the entry with this command, or removes it.
    fn set(&mut self, command: Option<&str>) -> Outcome<()>;
}

/// Starting the installed programs of CCOmem.
pub trait Starter {
    /// Starts a program file of the install folder and does not wait for it.
    fn start(&mut self, file: &str, words: &[&str], window: Window) -> Outcome<()>;
    /// Starts one, waits until it has ended, and gives the number it ended with. Gives
    /// nothing when it still runs after `limit`.
    fn run(
        &mut self,
        file: &str,
        words: &[&str],
        window: Window,
        limit: Option<Duration>,
    ) -> Outcome<Option<u32>>;
}

/// The folder with the person's own files of CCOmem.
pub trait OwnFolder {
    /// Removes it with all that is in it. Gives whether nothing is left.
    fn remove(&mut self) -> bool;
}

/// All that a flow needs from outside.
pub struct Ports<'a> {
    /// The windows.
    pub windows: &'a mut dyn Windows,
    /// The rights, and the steps that need them.
    pub rights: &'a mut dyn Rights,
    /// The person's settings.
    pub store: &'a mut dyn Store,
    /// Their sign-in entry.
    pub sign_in: &'a mut dyn SignIn,
    /// The installed programs.
    pub starter: &'a mut dyn Starter,
    /// Their own files.
    pub own_folder: &'a mut dyn OwnFolder,
    /// The time.
    pub clock: &'a dyn Clock,
    /// CCOmem's folder in the machine's program folder.
    pub install_folder: &'a FolderPath,
    /// This setup program runs from that folder.
    pub from_install_folder: bool,
}

impl Ports<'_> {
    /// Shows a window that only tells something. If it cannot be shown there is no other way
    /// to tell the person, and the status that setup ends with still says it.
    fn tell(&mut self, main: &str, text: &str) {
        let _ = self.windows.message(&Message {
            title: say::WINDOW_TITLE,
            main,
            text,
            yes: say::CLOSE_BUTTON,
            no: None,
            box_text: None,
            default: DefaultButton::Yes,
        });
    }

    /// Takes a step with administrator rights: here when this process has them, and else by
    /// having Windows ask. A number that the step never ends with stands for one that did not
    /// come to its end.
    fn with_rights(&mut self, step: Step) -> Result<Ended, ElevateError> {
        if self.rights.is_elevated() {
            return Ok(self.rights.take_here(step));
        }
        let code = self.rights.ask_windows(step.words())?;
        Ok(match Ended::from_code(code) {
            Some(ended) if step.ends_with(ended.status) => ended,
            // One of setup's own: the step did not begin with the rights, or not at all.
            Some(_) => Status::NotToItsEnd.into(),
            None => Ended::after(Status::NotToItsEnd, code),
        })
    }

    /// Ends the app that runs for this Windows account, so that its files are not in use.
    /// Gives whether the app says that none is running now. When this process has
    /// administrator rights nothing is done: the app must not run with them.
    fn stop_app(&mut self) -> bool {
        !self.rights.is_elevated() && ends_well(self.starter, STOP_WORD, LONGEST_STOP)
    }

    /// Starts the app without a window, and does not wait for it. Gives whether it started.
    fn start_app(&mut self) -> bool {
        self.starter
            .start(QUIET_APP_FILE, &[RUN_WORD], Window::Detached)
            .is_ok()
    }
}

/// The host name of the site that this Windows account sends to: the one in the person's
/// settings when a notice can name it, and else the usual one.
///
/// The settings keep an address such as `https://example.com/games`. Only its host is taken,
/// and only [`notice`] decides whether it is one to show.
fn site_of(store: &dyn Store) -> String {
    let kept = store.get(SITE_KEY);
    let host = kept.as_ref().and_then(|site| host_of(site.as_str()?));
    match host {
        Some(host) if notice(host).is_ok() => host.to_ascii_lowercase(),
        _ => USUAL_SITE.to_string(),
    }
}

/// The host in an address, without the port.
fn host_of(address: &str) -> Option<&str> {
    let rest = match address.split_once("://") {
        Some(("https" | "http", rest)) => rest,
        Some(_) => return None,
        None => address,
    };
    let host_and_port = rest.split(['/', '?', '#']).next()?;
    match host_and_port.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => Some(host),
        _ => Some(host_and_port),
    }
}

/// The install. Without `with_service` the reader is not made a service.
pub fn install(ports: &mut Ports<'_>, with_service: bool) -> Status {
    if !ports.windows.can_show() {
        return Status::NoDesktop;
    }

    // The notice. The box about other players is empty, whatever was chosen before.
    let site = site_of(ports.store);
    let answered = match notice(&site) {
        Ok(notice) => ports.windows.notice(&notice, false, false).ok(),
        Err(_) => None,
    };
    let Some(answered) = answered else {
        ports.tell(say::NOTICE_NOT_SHOWN, "");
        return Status::NoDesktop;
    };
    if !answered.agreed {
        return Status::Cancelled;
    }
    let decision = Decision {
        agreed: true,
        share: answered.share,
        version: NOTICE_VERSION,
        at: ports.clock.now(),
        site: Some(site),
    };

    // The choices. The way to start that was chosen before is chosen at first. With
    // administrator rights nobody keeps the answer in the person's own folder, so none is asked
    // from there either, and the usual way is the first.
    let before = if ports.rights.is_elevated() {
        Start::Windows
    } else {
        start_before(ports.store)
    };
    let explains = if with_service {
        [say::WHAT_THE_CHOICES_MEAN, say::AT_YOUR_OWN_RISK].join("\n\n")
    } else {
        say::AT_YOUR_OWN_RISK.to_string()
    };
    let words = choices_words(with_service, before, &explains);
    let chosen = match ports.windows.choices(&words, with_service) {
        Ok(Some(chosen)) => chosen,
        Ok(None) => return Status::Cancelled,
        Err(_) => {
            ports.tell(say::NOTHING_INSTALLED, "");
            return Status::NoDesktop;
        }
    };
    let choice = match (with_service, chosen.start) {
        (false, _) => Choice::NoService,
        (true, Start::Windows) => Choice::StartWithWindows,
        (true, Start::Ask) => Choice::StartWhenAsked,
    };

    // An app of an earlier install that starts with Windows is ended, and started again when
    // nothing comes of this install.
    let started_with_windows =
        ports.store.get(START_KEY) == Some(Choice::StartWithWindows.start().into());
    let stopped = ports.stop_app();
    let start_again = stopped && started_with_windows;

    // The part with administrator rights.
    let answer = ports.with_rights(Step::Install(choice.service()));
    let installed = answer.is_ok_and(|ended| ended.status.is_installed());
    if start_again && !installed {
        // It was not asked for, so a failure is not worth a window.
        ports.start_app();
    }
    // Said where nothing came of this install. Nobody knows whether an earlier one could put the
    // folder into the search path, so the command names the whole path.
    let to_start = (stopped && !start_again).then(|| {
        let command = typed_command(ports.install_folder, false, &[START_WORD]);
        say::start_it_yourself(&command)
    });
    let to_start = to_start.as_deref();
    let ended = match answer {
        Ok(ended) => ended,
        Err(ElevateError::Declined) => {
            ports.tell(say::NOTHING_INSTALLED, to_start.unwrap_or_default());
            return Status::Cancelled;
        }
        Err(ElevateError::Failed(number)) => {
            ports.tell(
                &say::with_windows_error(Status::NotStarted.sentence(), number),
                to_start.unwrap_or_default(),
            );
            return Status::NotStarted;
        }
    };
    let status = ended.status;
    let sentence = ended.sentence();
    if !installed {
        let to_end = typed_command(ports.install_folder, false, &[STOP_WORD]);
        let to_end = say::end_it_first(&to_end);
        let not_running = to_start.map(|_| say::NOT_RUNNING_NOW);
        let mut said = Vec::new();
        match status {
            // That none runs now would contradict the sentence.
            Status::StillRunning => said.extend([&*to_end, say::THEN_SETUP_AGAIN]),
            // The earlier install stands as it was.
            Status::NoFiles | Status::BadFile | Status::ServiceNotStopped => said.extend(to_start),
            Status::DataFolder | Status::ServiceNotRegistered => {
                said.push(say::PROGRAMS_ARE_THERE);
                said.extend(not_running);
            }
            Status::NotToItsEnd => {
                said.push(say::NOT_KNOWN_HOW_FAR);
                said.extend(not_running);
            }
            _ => said.extend(not_running),
        }
        ports.tell(&sentence, &said.join("\n\n"));
        return status;
    }

    // Setup tells of one thing that is missing, and the folder may be another. So a console is
    // sure to find the app by its name only when all was done.
    let typed = |words: &[&str]| typed_command(ports.install_folder, status == Status::Done, words);
    let the_command = say::the_command(&typed(&[STATUS_WORD]));
    let to_start = say::not_running_to_start(&typed(&[START_WORD]));
    let to_link = say::app_not_started_with_rights(&typed(&[LINK_WORD]));

    // As the person. A failure here is said, and the install stands.
    let mut main = say::INSTALLED;
    let mut said = Vec::new();
    if status == Status::ReaderNotStarted {
        // Nothing works before this is cured, so it comes first.
        main = &sentence;
        said.push(say::RESTART_FOR_THE_READER);
    }
    said.push(say::SENT_WHILE_LINKED);
    if matches!(status, Status::NoEntry | Status::NotOnSearchPath) {
        said.push(&sentence);
    }
    // In the person's own folder any program of theirs can put a link that leads somewhere
    // else. So nothing is written there with administrator rights, and CCOmem asks again: a
    // missing answer is no yes.
    let elevated = ports.rights.is_elevated();
    if !elevated && !keep(ports.store, &decision, choice) {
        said.push(say::CHOICES_NOT_KEPT);
    }
    let with_windows = choice == Choice::StartWithWindows;
    let command = with_windows.then(|| sign_in_command(ports.install_folder));
    let sign_in_set = ports.sign_in.set(command.as_deref()).is_ok();
    if !sign_in_set {
        said.push(if with_windows {
            say::SIGN_IN_NOT_SET
        } else {
            say::SIGN_IN_NOT_REMOVED
        });
    }

    // The app talks to a site, and nothing that does may have administrator rights. A
    // program that this process starts would have them too.
    if elevated {
        said.push(&to_link);
        said.push(say::NOTHING_KEPT_WITH_RIGHTS);
        if with_windows && sign_in_set {
            said.push(say::STARTS_AT_NEXT_SIGN_IN);
        }
        ports.tell(main, &said.join("\n\n"));
        return status;
    }

    said.push(&the_command);
    if stopped && !with_windows {
        said.push(&to_start);
    }
    let link = ports.windows.message(&Message {
        title: say::WINDOW_TITLE,
        main,
        text: &said.join("\n\n"),
        yes: say::LINK_NOW_BUTTON,
        no: Some(say::CLOSE_BUTTON),
        box_text: None,
        default: DefaultButton::No,
    });

    let mut all_started = true;
    if link.is_ok_and(|answer| answer.yes) {
        all_started = run_in_a_console(ports.starter, &[LINK_WORD]);
    }
    if with_windows {
        all_started &= ports.start_app();
    }
    if !all_started {
        ports.tell(say::APP_NOT_STARTED, "");
    }
    status
}

/// The way to start that the person chose before, as their settings keep it. Who chose none
/// gets the usual one.
fn start_before(store: &dyn Store) -> Start {
    if store.get(START_KEY) == Some(Choice::StartWhenAsked.start().into()) {
        Start::Ask
    } else {
        Start::Windows
    }
}

/// The words of the page with the choices.
fn choices_words(with_service: bool, chosen: Start, explains: &str) -> ChoicesWords<'_> {
    let (main, text) = if with_service {
        (say::HOW_TO_START, "")
    } else {
        (say::INSTALL_QUESTION, say::NO_SERVICE_NOTE)
    };
    ChoicesWords {
        title: say::WINDOW_TITLE,
        main,
        text,
        start_with_windows: say::START_WITH_WINDOWS,
        start_when_asked: say::START_WHEN_ASKED,
        chosen,
        explains,
        foot: say::BEFORE_WINDOWS_ASKS,
        install: say::INSTALL_BUTTON,
        cancel: say::CANCEL_BUTTON,
    }
}

/// Keeps the answer to the notice and the choice of start. Gives whether both are kept.
fn keep(store: &mut dyn Store, decision: &Decision, choice: Choice) -> bool {
    let answer = store.set(CONSENT_KEY, Some(decision.to_json()));
    let start = store.set(START_KEY, Some(choice.start().into()));
    answer.is_ok() && start.is_ok()
}

/// Runs the app in a console window of its own until the person is done with it. Gives
/// whether it was started. How it ended, it has said in its window itself.
fn run_in_a_console(starter: &mut dyn Starter, words: &[&str]) -> bool {
    starter
        .run(APP_FILE, words, Window::OwnConsole, None)
        .is_ok()
}

/// The removal.
pub fn uninstall(ports: &mut Ports<'_>) -> Status {
    if !ports.windows.can_show() {
        return Status::NoDesktop;
    }
    // Unlinking is the app's work, and the person's own folder is one where any program of
    // theirs can put things. Neither is for a process with administrator rights.
    let elevated = ports.rights.is_elevated();
    let with_rights = [say::WHAT_IS_REMOVED, say::NO_UNLINK_WITH_RIGHTS].join("\n\n");
    let asked = ports.windows.message(&Message {
        title: say::WINDOW_TITLE,
        main: say::REMOVE_QUESTION,
        text: if elevated {
            &with_rights
        } else {
            say::WHAT_IS_REMOVED
        },
        yes: say::REMOVE_BUTTON,
        no: Some(say::CANCEL_BUTTON),
        box_text: (!elevated).then_some(say::ALSO_UNLINK_BOX),
        default: DefaultButton::No,
    });
    let own_files_too = match asked {
        Ok(answer) if answer.yes => answer.box_ticked && !elevated,
        Ok(_) => return Status::Cancelled,
        Err(_) => return Status::NoDesktop,
    };

    // As the person, while the programs are still there.
    let stopped = ports.stop_app();
    let unlinked = own_files_too && ends_well(ports.starter, UNLINK_WORD, LONGEST_UNLINK);
    let no_entry = ports.sign_in.set(None).is_ok();
    let mut said = Vec::new();
    if own_files_too && !unlinked {
        said.push(say::NOT_UNLINKED);
    }
    if !no_entry {
        said.push(say::SIGN_IN_NOT_REMOVED);
    }

    let (main, status) = match ports.with_rights(Step::Uninstall) {
        Ok(Ended {
            status: status @ (Status::Done | Status::NotAllRemoved | Status::Left(_)),
            ..
        }) => {
            let own_files = match (own_files_too, unlinked) {
                (false, _) => OwnFiles::NotAskedFor,
                (true, false) => OwnFiles::StillLinked,
                (true, true) => OwnFiles::Go,
            };
            return after_the_removal(ports, status, own_files, said);
        }
        Ok(ended) => (ended.sentence(), ended.status),
        // "Nothing was changed" would not be true any more.
        Err(ElevateError::Declined) => (say::NOT_REMOVED.to_string(), Status::NotAllRemoved),
        Err(ElevateError::Failed(number)) => (
            say::with_windows_error(Status::NotStarted.sentence(), number),
            Status::NotStarted,
        ),
    };

    // The programs are still there, so what was done before is said as well.
    if unlinked {
        said.push(say::ALREADY_UNLINKED);
    }
    if stopped {
        said.push(say::NOT_RUNNING_NOW);
    }
    if no_entry {
        said.push(say::NO_LONGER_AT_SIGN_IN);
    }
    ports.tell(&main, &said.join("\n\n"));
    status
}

/// What becomes of the person's own files in a removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OwnFiles {
    /// The box was not ticked: they stay.
    NotAskedFor,
    /// This PC could not be unlinked. The key is still there, and only the files say which
    /// one it is, so they stay.
    StillLinked,
    /// They are removed.
    Go,
}

/// The end of a removal whose part with administrator rights was done, whether that part
/// could remove everything or not.
fn after_the_removal(
    ports: &mut Ports<'_>,
    status: Status,
    own_files: OwnFiles,
    failed: Vec<&'static str>,
) -> Status {
    let mut said = vec![say::WHAT_STAYS];
    if own_files == OwnFiles::NotAskedFor {
        said.push(say::OWN_FILES_STAY);
    }
    if ports.from_install_folder && status != Status::NotAllRemoved {
        said.push(say::SETUP_FILE_GOES_LATER);
    }
    said.extend(what_is_left(status));
    let sign_in_left = failed.contains(&say::SIGN_IN_NOT_REMOVED);
    said.extend(failed);
    let own_files_left = match own_files {
        OwnFiles::NotAskedFor => None,
        OwnFiles::StillLinked => Some(say::OWN_FILES_AND_KEY_LEFT),
        OwnFiles::Go => (!ports.own_folder.remove()).then_some(say::OWN_FILES_NOT_REMOVED),
    };
    said.extend(own_files_left);

    let (main, status) = if status == Status::Done && own_files_left.is_none() && !sign_in_left {
        (say::REMOVED, Status::Done)
    } else {
        let status = Status::NotAllRemoved;
        (status.sentence(), status)
    };
    ports.tell(main, &said.join("\n\n"));
    status
}

/// What the part with administrator rights left behind, and why.
fn what_is_left(status: Status) -> Vec<&'static str> {
    let left = match status {
        Status::Left(left) => left,
        // Then the step did nothing.
        Status::NotAllRemoved => return vec![say::FOLDERS_NOT_NAMED],
        _ => Left::NOTHING,
    };
    let sentences = [
        (Left::PROGRAM_IN_USE, say::IN_USE_GOES_LATER),
        (Left::DATA, say::DATA_LEFT),
        (Left::SERVICE, say::SERVICE_LEFT),
        (Left::ENTRY, say::ENTRY_LEFT),
        (Left::PROGRAM_FOLDER, say::PROGRAM_FOLDER_LEFT),
    ];
    let of_these = sentences.into_iter().filter(|(part, _)| left.has(*part));
    of_these.map(|(_, sentence)| sentence).collect()
}

/// Runs the app with one word and without a window. Gives whether the app says, within the
/// limit, that it is done.
fn ends_well(starter: &mut dyn Starter, word: &str, limit: Duration) -> bool {
    let ended = starter.run(APP_FILE, &[word], Window::Hidden, Some(limit));
    matches!(ended, Ok(Some(0)))
}

/// The switch for raw access. Switching it on is asked first, and switching it off is not.
pub fn raw(ports: &mut Ports<'_>, switch: Switch) -> Status {
    if !ports.windows.can_show() {
        return Status::NoDesktop;
    }
    if switch == Switch::On {
        let asked = ports.windows.message(&Message {
            title: say::WINDOW_TITLE,
            main: say::RAW_QUESTION,
            text: say::RAW_WARNING,
            yes: say::SWITCH_ON_BUTTON,
            no: Some(say::CANCEL_BUTTON),
            box_text: None,
            default: DefaultButton::No,
        });
        match asked {
            Ok(answer) if answer.yes => {}
            Ok(_) => return Status::Cancelled,
            Err(_) => return Status::NoDesktop,
        }
    }

    match ports.with_rights(Step::Raw(switch)) {
        Ok(ended) if ended == Status::Done => {
            let now = match switch {
                Switch::On => say::RAW_IS_ON,
                Switch::Off => say::RAW_IS_OFF,
            };
            ports.tell(now, "");
            Status::Done
        }
        Ok(ended) => {
            ports.tell(&ended.sentence(), "");
            ended.status
        }
        Err(ElevateError::Declined) => {
            ports.tell(Status::Cancelled.sentence(), "");
            Status::Cancelled
        }
        Err(ElevateError::Failed(number)) => {
            ports.tell(
                &say::with_windows_error(Status::NotStarted.sentence(), number),
                "",
            );
            Status::NotStarted
        }
    }
}
