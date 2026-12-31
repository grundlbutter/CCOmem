//! The commands of the program `ccomem`: how they are read, and which piece
//! of the logic each one is.

use crate::address::{site_address, AddressError, Site};
use crate::link;
use crate::outside::Outside;
use crate::state::Home;
use std::fmt;

/// What the person asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Nothing in particular: the program says which version it is.
    Version,
    /// Link this PC, to another site than the one in the settings if one is
    /// named.
    Link { site: Option<Site> },
    /// End the link of this PC.
    Unlink,
    /// A command that has its place and is not built yet.
    NotYet,
}

/// The commands that are not in this build yet.
const NOT_YET: [&str; 13] = [
    "characters",
    "consent",
    "ha",
    "install",
    "preview",
    "raw",
    "run",
    "sent",
    "skip",
    "start",
    "status",
    "stop",
    "uninstall",
];

/// Why the words after the program's name are no command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoCommand {
    /// No command is called that, or it does not take these words.
    Unknown,
    /// The address after `--site` cannot be a site.
    Site(AddressError),
}

impl fmt::Display for NoCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoCommand::Unknown => f.write_str(
                "This is not a command. There are:\n  \
                 ccomem link [--site <address>]   link this PC to your account\n  \
                 ccomem unlink                    end the link and delete the key",
            ),
            NoCommand::Site(error) => write!(f, "This cannot be the address of a site: {error}."),
        }
    }
}

impl std::error::Error for NoCommand {}

/// Reads the words that stand after the program's name.
pub fn parse(words: &[&str]) -> Result<Command, NoCommand> {
    match words {
        [] => Ok(Command::Version),
        ["link"] => Ok(Command::Link { site: None }),
        ["link", "--site", address] => match site_address(address) {
            Ok(site) => Ok(Command::Link { site: Some(site) }),
            Err(error) => Err(NoCommand::Site(error)),
        },
        ["unlink"] => Ok(Command::Unlink),
        [word, ..] if NOT_YET.contains(word) => Ok(Command::NotYet),
        _ => Err(NoCommand::Unknown),
    }
}

/// Does what the person asked for, and says what came of it. `true` when it
/// was done.
pub fn run(command: Command, outside: &Outside, home: &Home) -> bool {
    match command {
        Command::Version => {
            let version = crate::version();
            outside.console.say(&format!("CCOmem {version}"));
            true
        }
        Command::Link { site } => link_command(outside, home, site),
        Command::Unlink => link::unlink(outside, home),
        Command::NotYet => {
            outside
                .console
                .say("This command is not in this build yet.");
            false
        }
    }
}

/// Links this PC. A site that the person named becomes the site in the
/// settings once the link stands, and not before.
fn link_command(outside: &Outside, home: &Home, named: Option<Site>) -> bool {
    let settings = match home.settings() {
        Ok(settings) => settings,
        Err(error) => {
            outside.console.say(&format!("{error}."));
            return false;
        }
    };
    let site = named.as_ref().unwrap_or(settings.site());
    if link::link(outside, home, site, settings.label()).is_err() {
        return false;
    }
    if site != settings.site() {
        // Read again, for the file may have changed while the link was made.
        let saved = home.settings().and_then(|mut settings| {
            settings.set_site(site);
            home.save_settings(&settings)
        });
        if let Err(error) = saved {
            let text = format!("The site was not kept for the next time: {error}.");
            outside.console.say(&text);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_read() {
        let site = site_address("https://example.com").unwrap();
        assert_eq!(parse(&[]), Ok(Command::Version));
        assert_eq!(parse(&["link"]), Ok(Command::Link { site: None }));
        assert_eq!(
            parse(&["link", "--site", "https://example.com/"]),
            Ok(Command::Link { site: Some(site) })
        );
        assert_eq!(parse(&["unlink"]), Ok(Command::Unlink));
        for words in [
            vec!["consent"],
            vec!["ha", "setup"],
            vec!["install"],
            vec!["uninstall"],
            vec!["raw", "on"],
            vec!["start"],
            vec!["stop"],
            vec!["run"],
        ] {
            assert_eq!(parse(&words), Ok(Command::NotYet), "{words:?}");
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
            vec!["--version"],
        ] {
            assert_eq!(parse(&words), Err(NoCommand::Unknown), "{words:?}");
        }
        assert_eq!(
            parse(&["link", "--site", "http://example.com"]),
            Err(NoCommand::Site(AddressError::Http))
        );
    }
}
