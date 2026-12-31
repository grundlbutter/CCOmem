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
    sign_in_command, FolderPath, APP_FILE, HOME_ASSISTANT_WORDS, LINK_WORD, QUIET_APP_FILE,
    RUN_WORD, START_KEY, UNLINK_WORD,
};
use crate::sentences as say;
use crate::status::Status;
use crate::words::{Choice, Switch};

/// The site that CCOmem sends to when the person's settings name no other.
pub const USUAL_SITE: &str = "cco.ccoverwatch.com";

/// The key of the settings under which a person's own site is kept.
const SITE_KEY: &str = "site";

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
    fn take_here(&mut self, step: Step) -> Status;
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
    /// having Windows ask. A number that is none of setup's own stands for a step that did
    /// not run as it should.
    fn with_rights(&mut self, step: Step) -> Result<Status, ElevateError> {
        if self.rights.is_elevated() {
            return Ok(self.rights.take_here(step));
        }
        let code = self.rights.ask_windows(step.words())?;
        Ok(Status::from_code(code).unwrap_or(Status::NotStarted))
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

    // The choices.
    let chosen = match ports
        .windows
        .choices(&choices_words(with_service), with_service)
    {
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

    // The part with administrator rights.
    let status = match ports.with_rights(Step::Install(choice.service())) {
        Ok(status) => status,
        Err(ElevateError::Declined) => {
            ports.tell(say::NOTHING_INSTALLED, "");
            return Status::Cancelled;
        }
        Err(ElevateError::Failed(number)) => {
            ports.tell(
                &say::with_windows_error(Status::NotStarted.sentence(), number),
                "",
            );
            return Status::NotStarted;
        }
    };
    if !matches!(status, Status::Done | Status::NoEntry) {
        ports.tell(status.sentence(), "");
        return status;
    }

    // As the person. A failure here is said, and the install stands.
    let mut said = vec![say::NOTHING_SENT_YET];
    if status == Status::NoEntry {
        said.push(status.sentence());
    }
    if !keep(ports.store, &decision, choice) {
        said.push(say::CHOICES_NOT_KEPT);
    }
    let with_windows = choice == Choice::StartWithWindows;
    let command = with_windows.then(|| sign_in_command(ports.install_folder));
    if ports.sign_in.set(command.as_deref()).is_err() {
        said.push(if with_windows {
            say::SIGN_IN_NOT_SET
        } else {
            say::SIGN_IN_NOT_REMOVED
        });
    }

    let link = ports.windows.message(&Message {
        title: say::WINDOW_TITLE,
        main: say::INSTALLED,
        text: &said.join("\n\n"),
        yes: say::LINK_NOW_BUTTON,
        no: Some(say::CLOSE_BUTTON),
        box_text: None,
        default: DefaultButton::No,
    });

    let mut all_started = true;
    if link.is_ok_and(|answer| answer.yes) {
        all_started = run_in_a_console(ports.starter, &[LINK_WORD]);
        if all_started && chosen.home_assistant {
            all_started = run_in_a_console(ports.starter, &HOME_ASSISTANT_WORDS);
        }
    }
    if with_windows {
        all_started &= ports
            .starter
            .start(QUIET_APP_FILE, &[RUN_WORD], Window::Detached)
            .is_ok();
    }
    if !all_started {
        ports.tell(say::APP_NOT_STARTED, "");
    }
    status
}

/// The words of the page with the choices.
fn choices_words(with_service: bool) -> ChoicesWords<'static> {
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
        home_assistant: say::HOME_ASSISTANT_BOX,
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
    let asked = ports.windows.message(&Message {
        title: say::WINDOW_TITLE,
        main: say::REMOVE_QUESTION,
        text: say::WHAT_IS_REMOVED,
        yes: say::REMOVE_BUTTON,
        no: Some(say::CANCEL_BUTTON),
        box_text: Some(say::ALSO_UNLINK_BOX),
        default: DefaultButton::No,
    });
    let own_files_too = match asked {
        Ok(answer) if answer.yes => answer.box_ticked,
        Ok(_) => return Status::Cancelled,
        Err(_) => return Status::NoDesktop,
    };

    // As the person, while the programs are still there.
    let unlinked = own_files_too && unlink(ports.starter);
    let no_entry = ports.sign_in.set(None).is_ok();
    let mut said = Vec::new();
    if own_files_too && !unlinked {
        said.push(say::NOT_UNLINKED);
    }
    if !no_entry {
        said.push(say::SIGN_IN_NOT_REMOVED);
    }

    let (main, status) = match ports.with_rights(Step::Uninstall) {
        Ok(status @ (Status::Done | Status::NotAllRemoved)) => {
            return after_the_removal(ports, status, own_files_too, said);
        }
        Ok(status) => (status.sentence().to_string(), status),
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
    if no_entry {
        said.push(say::NO_LONGER_AT_SIGN_IN);
    }
    ports.tell(&main, &said.join("\n\n"));
    status
}

/// The end of a removal whose part with administrator rights was done, whether that part
/// could remove everything or not.
fn after_the_removal(
    ports: &mut Ports<'_>,
    status: Status,
    own_files_too: bool,
    failed: Vec<&'static str>,
) -> Status {
    let mut said = vec![say::WHAT_STAYS];
    if !own_files_too {
        said.push(say::OWN_FILES_STAY);
    }
    if status == Status::Done && ports.from_install_folder {
        said.push(say::SETUP_FILE_GOES_LATER);
    }
    let sign_in_left = failed.contains(&say::SIGN_IN_NOT_REMOVED);
    said.extend(failed);
    let own_files_left = own_files_too && !ports.own_folder.remove();
    if own_files_left {
        said.push(say::OWN_FILES_NOT_REMOVED);
    }

    let (main, status) = if status == Status::Done && !own_files_left && !sign_in_left {
        (say::REMOVED, Status::Done)
    } else {
        let status = Status::NotAllRemoved;
        (status.sentence(), status)
    };
    ports.tell(main, &said.join("\n\n"));
    status
}

/// Ends the link of this PC, without a window. Gives whether the app says that it is done.
fn unlink(starter: &mut dyn Starter) -> bool {
    let ended = starter.run(
        APP_FILE,
        &[UNLINK_WORD],
        Window::Hidden,
        Some(LONGEST_UNLINK),
    );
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
        Ok(Status::Done) => {
            let now = match switch {
                Switch::On => say::RAW_IS_ON,
                Switch::Off => say::RAW_IS_OFF,
            };
            ports.tell(now, "");
            Status::Done
        }
        Ok(status) => {
            ports.tell(status.sentence(), "");
            status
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
