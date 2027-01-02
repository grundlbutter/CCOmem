//! The commands of the program `ccomem`: how they are read, and which piece
//! of the logic each one is.

use crate::address::{site_address, AddressError, Site};
use crate::gate::{self, Shut};
use crate::link;
use crate::outside::Outside;
use crate::overview;
use crate::ports::{Asking, HaKeyFile};
use crate::programs::Setup;
use crate::send::seconds;
use crate::show;
use crate::startstop::{self, end_running};
use crate::state::{App, Home, StateError};
use ccomem_ha::{ha_off, ha_setup, ha_test, OffOutcome, SetupOutcome, TestOutcome, Verdict};
use ccomem_ports::{Store, StoreError};
use ccomem_win_user::SetupStep;
use serde_json::Value;
use std::fmt;

/// What the person asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Nothing in particular: where things stand, and what to do next.
    Overview,
    /// Which version of the program this is.
    Version,
    /// Which commands there are.
    Help,
    /// The notice and the choices again.
    Consent,
    /// Link this PC, to another site than the one in the settings if one is
    /// named.
    Link { site: Option<Site> },
    /// End the link of this PC.
    Unlink,
    /// Which characters are sent, and the person's answers to that.
    Characters,
    /// Read and send until the person ends it.
    Run,
    /// The same without a console window. No word of a person means this.
    RunInBackground,
    /// One screen of facts.
    Status,
    /// Read and send in the background.
    Start,
    /// Ask the running app to end.
    Stop,
    /// The next batch, without sending it.
    Preview,
    /// The bodies that were sent last: a list, or the one with this place in it.
    Sent { which: Option<usize> },
    /// Connect the person's own Home Assistant.
    HaSetup,
    /// Send it a test message.
    HaTest,
    /// Forget it.
    HaOff,
    /// Start the installed setup program, which does this.
    Setup(SetupStep),
}

impl Command {
    /// Whether the command reads the game's data or sends anything, so that
    /// the person must have agreed to the notice before it.
    fn needs_notice(&self) -> bool {
        match self {
            Command::Link { .. }
            | Command::Characters
            | Command::Run
            | Command::Start
            | Command::Preview
            | Command::HaSetup
            | Command::HaTest => true,
            Command::Overview
            | Command::Version
            | Command::Help
            | Command::Consent
            | Command::Unlink
            | Command::Status
            | Command::Sent { .. }
            | Command::HaOff
            | Command::RunInBackground
            | Command::Stop
            | Command::Setup(_) => false,
        }
    }
}

/// The commands that there are, for a person (DESIGN 4.1).
const COMMANDS: &str = "  ccomem                          where things stand and what to do next
  ccomem consent                  the notice and the choices again
  ccomem link [--site <address>]  link this PC to your account
  ccomem unlink                   end the link and delete the key
  ccomem characters               which characters are sent
  ccomem run                      read and send until closed
  ccomem start | stop             read and send in the background | end that
  ccomem status                   one screen of facts
  ccomem preview                  the next batch, exactly, without sending it
  ccomem sent [<number>]          the last ten bodies that were sent
  ccomem ha setup                 connect your Home Assistant
  ccomem ha test | ha off         send it a test message | forget it
  ccomem install | uninstall      start the installed setup program
  ccomem raw on | raw off         have setup switch raw access
  ccomem help | version           this list | the version of the program";

/// What is said when setup was started.
const SETUP_OPENS: &str = "Setup opens in a window of its own.";

/// What is said where there is no installed setup program.
const NO_SETUP: &str = "CCOmem is not installed on this PC. Get ccomem-setup.exe from where you \
                        got this program, and start it from a new, empty folder.";

/// Why the words after the program's name are no command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoCommand {
    /// No command is called that, or it does not take these words.
    Unknown,
    /// The address after `--site` cannot be a site.
    Site(AddressError),
    /// It has numbers in square brackets where the notice names the site.
    NoName,
}

impl fmt::Display for NoCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoCommand::Unknown => write!(f, "This is not a command. There are:\n{COMMANDS}"),
            NoCommand::Site(error) => write!(f, "This cannot be the address of a site: {error}."),
            NoCommand::NoName => f.write_str(
                "A site has a name. An address in square brackets is none, so this PC cannot be \
                 linked to it.",
            ),
        }
    }
}

impl std::error::Error for NoCommand {}

/// Reads the words that stand after the program's name.
pub fn parse(words: &[&str]) -> Result<Command, NoCommand> {
    match words {
        [] => Ok(Command::Overview),
        ["version"] => Ok(Command::Version),
        ["help" | "--help"] => Ok(Command::Help),
        ["consent"] => Ok(Command::Consent),
        ["link"] => Ok(Command::Link { site: None }),
        ["link", "--site", address] => match site_address(address) {
            Ok(site) if site.host().starts_with('[') => Err(NoCommand::NoName),
            Ok(site) => Ok(Command::Link { site: Some(site) }),
            Err(error) => Err(NoCommand::Site(error)),
        },
        ["unlink"] => Ok(Command::Unlink),
        ["characters"] => Ok(Command::Characters),
        ["run"] => Ok(Command::Run),
        ["start"] => Ok(Command::Start),
        ["stop"] => Ok(Command::Stop),
        ["status"] => Ok(Command::Status),
        ["preview"] => Ok(Command::Preview),
        ["sent"] => Ok(Command::Sent { which: None }),
        ["sent", place] => match place.parse() {
            Ok(place) => Ok(Command::Sent { which: Some(place) }),
            Err(_) => Err(NoCommand::Unknown),
        },
        ["ha", "setup"] => Ok(Command::HaSetup),
        ["ha", "test"] => Ok(Command::HaTest),
        ["ha", "off"] => Ok(Command::HaOff),
        ["install"] => Ok(Command::Setup(SetupStep::Install)),
        ["uninstall"] => Ok(Command::Setup(SetupStep::Uninstall)),
        ["raw", "on"] => Ok(Command::Setup(SetupStep::RawOn)),
        ["raw", "off"] => Ok(Command::Setup(SetupStep::RawOff)),
        _ => Err(NoCommand::Unknown),
    }
}

/// Does what the person asked for, and says what came of it. `true` when it
/// was done.
///
/// While the gate is closed, a command either does not get past it or gets
/// neither the reader nor the web.
pub fn run(command: Command, outside: &Outside, home: &Home) -> bool {
    if command.needs_notice() || command == Command::Consent {
        // The same for one that stands in the settings: no notice can name it.
        if site_of(&command, home).is_ok_and(|site| site.host().starts_with('[')) {
            outside.console.say(&NoCommand::NoName.to_string());
            outside
                .console
                .say("It stands in settings.json. To name another: ccomem link --site <address>");
            return false;
        }
    }
    let open = if command.needs_notice() {
        let site = match site_of(&command, home) {
            Ok(site) => site,
            Err(error) => {
                outside.console.say(&format!("{error}."));
                return false;
            }
        };
        gate::pass(outside, home, &site)
    } else {
        let nothing_to_reach = matches!(
            command,
            Command::Version | Command::Help | Command::Consent | Command::Setup(_)
        );
        !nothing_to_reach && gate::is_open(home)
    };
    let shut = Outside {
        web: &Shut,
        ha_web: &Shut,
        readers: &Shut,
        ..*outside
    };
    if command.needs_notice() && !open {
        return false;
    }
    let outside = if open { outside } else { &shut };
    if let Command::Link { site: Some(site) } = &command {
        // The person agreed to the notice for this site, so it is theirs from now on.
        if let Err(error) = keep_site(home, site) {
            outside.console.say(&format!("{error}."));
            return false;
        }
    }
    match command {
        Command::Overview => overview::overview(outside, home),
        Command::Version => {
            let version = crate::version();
            outside.console.say(&format!("CCOmem {version}"));
            true
        }
        Command::Help => {
            outside.console.say(COMMANDS);
            true
        }
        Command::Consent => gate::consent(outside, home),
        Command::Link { site } => link_command(outside, home, site),
        Command::Unlink => unlink_command(outside, home),
        Command::Characters => show::characters(outside, home),
        Command::Run => {
            tidy(outside, home);
            crate::run::run(outside, home, App::Console)
        }
        Command::RunInBackground => run_in_background(outside, home, open),
        Command::Status => show::status(outside, home),
        Command::Preview => show::preview(outside, home),
        Command::Sent { which } => show::sent(outside, home, which),
        Command::HaSetup | Command::HaTest | Command::HaOff => ha_command(&command, outside, home),
        Command::Start => startstop::start(outside, home),
        Command::Stop => startstop::stop(outside, home),
        Command::Setup(step) => hand_over(outside, step) == 0,
    }
}

/// The same, as the status that the program ends with: 0 for done and 1 for
/// not done. Setup has more of them, and those are passed on.
pub fn status(command: Command, outside: &Outside, home: &Home) -> u8 {
    match command {
        Command::Setup(step) => hand_over(outside, step),
        command => u8::from(!run(command, outside, home)),
    }
}

/// Has the installed setup program do one of its steps, and gives the status
/// it ended with, or 0 for one that runs now. Setup asks Windows for rights
/// itself, where it needs them.
fn hand_over(outside: &Outside, step: SetupStep) -> u8 {
    let text = match outside.programs.setup(step) {
        Ok(Setup::Opened) => {
            outside.console.say(SETUP_OPENS);
            return 0;
        }
        // No status of setup is that large. One that is means a crash.
        Ok(Setup::Ended(status)) => return u8::try_from(status).unwrap_or(1),
        Ok(Setup::NotThere) => NO_SETUP.to_owned(),
        Err(error) => format!("The setup program could not be started: {error}."),
    };
    outside.console.say(&text);
    1
}

/// `ccomemw run`: the same without a console window. It asks nobody, so
/// before the person agreed to the notice it ends at once.
fn run_in_background(outside: &Outside, home: &Home, open: bool) -> bool {
    if !open {
        let broken = home.site_in_use().and(home.store()).err();
        let word = broken.map_or("not-agreed", |error| error.name);
        home.note(seconds(outside), "not-started", word, 0);
        return false;
    }
    tidy(outside, home);
    crate::run::run(outside, home, App::Background)
}

/// Makes this the site of a PC whose link does not stand.
fn keep_site(home: &Home, site: &Site) -> Result<(), StateError> {
    match link::stands(home)? {
        false if home.settings()?.site() != site => home.save_site(site),
        _ => Ok(()),
    }
}

/// The site whose notice this command needs: the one the person named for a
/// new link, else the one in use.
fn site_of(command: &Command, home: &Home) -> Result<Site, StateError> {
    match command {
        Command::Link { site } if !link::stands(home)? => match site {
            Some(site) => Ok(site.clone()),
            None => Ok(home.settings()?.site().clone()),
        },
        _ => home.site_in_use(),
    }
}

/// Settings that cannot be used. Nothing is read from them, and nothing can
/// be changed.
struct NoStore;

impl Store for NoStore {
    fn get(&self, _key: &str) -> Option<Value> {
        None
    }

    fn set(&mut self, _key: &str, _value: Option<Value>) -> Result<(), StoreError> {
        Err(StoreError::CouldNotRead)
    }
}

/// The three commands about the person's own Home Assistant.
fn ha_command(command: &Command, outside: &Outside, home: &Home) -> bool {
    let mut console = Asking(outside.console);
    let mut key_file = HaKeyFile(home);
    let mut store = match home.store() {
        Ok(store) => store,
        Err(error) => {
            outside.console.say(&format!("{error}."));
            if *command == Command::HaOff {
                // The key can go all the same.
                ha_off(&mut console, &mut NoStore, &mut key_file);
            }
            return false;
        }
    };
    match command {
        Command::HaSetup => {
            let done = ha_setup(&mut console, outside.ha_web, &mut store, &mut key_file);
            let connected = done == SetupOutcome::Connected;
            if connected {
                // What came of messages to the one before says nothing of this one.
                home.forget_tried();
                startstop::something_to_send(outside, home);
            }
            connected
        }
        Command::HaTest => {
            let done = ha_test(&mut console, outside.ha_web, &store, &key_file);
            done == TestOutcome::Answered(Verdict::Taken)
        }
        _ => {
            home.forget_tried();
            ha_off(&mut console, &mut store, &mut key_file) == OffOutcome::Off
        }
    }
}

/// Deletes the key of an attempt to link that was broken off, unless a
/// program that runs now may still need it.
fn tidy(outside: &Outside, home: &Home) {
    if home.new_key() == Ok(None) {
        return;
    }
    if let Ok(Some(_held)) = home.keep_apps_out() {
        link::delete_unfinished(outside, home);
    }
}

/// Ends the link of this PC, and the running app before that. An app that
/// does not end in time cannot hold the unlinking up: it looks at the link
/// before everything it sends.
fn unlink_command(outside: &Outside, home: &Home) -> bool {
    tidy(outside, home);
    let ended = match home.link() {
        Ok(None) => None,
        // A person's wish to stop comes first, so another command is not waited for.
        _ => end_running(outside, home, false),
    };
    let done = link::unlink(outside, home);
    if let Some(ended) = ended {
        ended.again(outside, home, false);
    }
    done
}

/// Links this PC, and asks which characters may be sent (PROTOCOL 3.9). An
/// app that ran without a window is started again after that.
fn link_command(outside: &Outside, home: &Home, named: Option<Site>) -> bool {
    let settings = match home.settings() {
        Ok(settings) => settings,
        Err(error) => {
            outside.console.say(&format!("{error}."));
            return false;
        }
    };
    let site = named.as_ref().unwrap_or(settings.site());
    // A PC that is linked already is told so, and its running app goes on.
    let ended = match link::stands(home) {
        Ok(false) => match end_running(outside, home, true) {
            None => return false,
            ended => ended,
        },
        _ => None,
    };
    if ended.is_some() {
        link::delete_unfinished(outside, home);
        if !link::clear_ended(outside, home) {
            return false;
        }
    }
    let linked = link::link(outside, home, site, settings.label()).is_ok();
    let chosen = linked && show::characters(outside, home);
    // Somebody may have unlinked this PC while the questions stood here.
    let linked = linked && !matches!(home.link(), Ok(None));
    if linked && !chosen {
        outside
            .console
            .say("To choose later which characters are sent: ccomem characters");
    }
    if let Some(ended) = ended {
        ended.again(outside, home, linked);
    }
    linked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_read() {
        let site = site_address("https://example.com").unwrap();
        assert_eq!(parse(&[]), Ok(Command::Overview));
        assert_eq!(parse(&["link"]), Ok(Command::Link { site: None }));
        assert_eq!(
            parse(&["link", "--site", "https://example.com/"]),
            Ok(Command::Link { site: Some(site) })
        );
        assert_eq!(parse(&["unlink"]), Ok(Command::Unlink));
        assert_eq!(parse(&["characters"]), Ok(Command::Characters));
        assert_eq!(parse(&["run"]), Ok(Command::Run));
        assert_eq!(parse(&["status"]), Ok(Command::Status));
        assert_eq!(parse(&["preview"]), Ok(Command::Preview));
        assert_eq!(parse(&["sent"]), Ok(Command::Sent { which: None }));
        assert_eq!(parse(&["sent", "2"]), Ok(Command::Sent { which: Some(2) }));
        for (words, command) in [
            (&["version"][..], Command::Version),
            (&["help"], Command::Help),
            (&["--help"], Command::Help),
            (&["consent"], Command::Consent),
            (&["start"], Command::Start),
            (&["stop"], Command::Stop),
            (&["ha", "setup"], Command::HaSetup),
            (&["ha", "test"], Command::HaTest),
            (&["ha", "off"], Command::HaOff),
        ] {
            assert_eq!(parse(words), Ok(command));
        }
        for (words, step) in [
            (&["install"][..], SetupStep::Install),
            (&["uninstall"], SetupStep::Uninstall),
            (&["raw", "on"], SetupStep::RawOn),
            (&["raw", "off"], SetupStep::RawOff),
        ] {
            assert_eq!(parse(words), Ok(Command::Setup(step)));
        }
    }

    #[test]
    fn other_words_are_no_command() {
        for words in [
            vec![""],
            vec!["Link"],
            vec!["link", "--site"],
            vec!["link", "https://example.com"],
            vec!["link", "--site", "https://example.com", "more"],
            vec!["unlink", "now"],
            vec!["run", "now"],
            vec!["sent", "x"],
            vec!["sent", "-1"],
            vec!["--version"],
            vec!["ha"],
            vec!["raw"],
            vec!["raw", "on", "off"],
            vec!["install", "--no-service"],
            vec!["help", "link"],
            vec!["ha", "setup", "now"],
            vec!["consent", "yes"],
            // The options of a development build are not known here.
            vec!["--home", "folder", "status"],
            vec!["--stand-in", "pipe", "file", "status"],
            vec!["--no-browser", "link"],
        ] {
            assert_eq!(parse(&words), Err(NoCommand::Unknown), "{words:?}");
        }
        assert_eq!(
            parse(&["link", "--site", "http://example.com"]),
            Err(NoCommand::Site(AddressError::Http))
        );
        for address in ["http://[::1]:8500", "https://[::1]"] {
            let why = parse(&["link", "--site", address]).unwrap_err();
            assert_eq!(why, NoCommand::NoName);
            let text = why.to_string();
            assert!(text.starts_with("A site has a name."), "{text}");
        }
    }
}
