//! The words that the setup program accepts after its name: a short, fixed list.
//!
//! A word is taken only when it is one of the list, letter for letter, in its place. Nothing
//! is trimmed, guessed or completed, no word is a path, and no word is passed on to anything.
//! Whatever else is given is refused as a whole.

#![forbid(unsafe_code)]

use std::ffi::OsString;

/// What the words ask the setup program to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// No words: install, with the reader as a service.
    Install,
    /// `--no-service`: install without a service.
    InstallNoService,
    /// `uninstall`: remove CCOmem from this PC.
    Uninstall,
    /// `raw on` or `raw off`: switch raw access.
    Raw(Switch),
    /// `version`: print the version.
    Version,
    /// `payload`: print which program files this build carries.
    Payload,
    /// `plan start=windows`, `plan start=ask` or `plan --no-service`: print what an install
    /// with that choice would do, and change nothing.
    Plan(Choice),
    /// `elevated install service=auto`, `service=manual` or `service=none`: the part of an
    /// install that needs administrator rights. Setup starts itself with these words.
    ElevatedInstall(Service),
    /// `elevated uninstall`: the part of a removal that needs administrator rights.
    ElevatedUninstall,
    /// `elevated raw on` or `elevated raw off`: the switch itself.
    ElevatedRaw(Switch),
}

/// On or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// The word `on`.
    On,
    /// The word `off`.
    Off,
}

/// How a person wants CCOmem to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// "Start with Windows": the reader is a service that Windows starts, and the app starts
    /// when the person signs in.
    StartWithWindows,
    /// "Start when I ask": the reader is a service that is started when a program asks for
    /// it, and nothing starts at sign-in.
    StartWhenAsked,
    /// No service at all: Windows asks for permission each time the reader is started.
    NoService,
}

impl Choice {
    /// What an install with this choice does about the reader's service.
    pub fn service(self) -> Service {
        match self {
            Choice::StartWithWindows => Service::Auto,
            Choice::StartWhenAsked => Service::Manual,
            Choice::NoService => Service::NoService,
        }
    }

    /// The word that the settings keep for this choice under the key `start`. Without a
    /// service it is `ask` as well: nothing may start with Windows that would make Windows
    /// ask for permission at every sign-in.
    pub fn start(self) -> &'static str {
        match self {
            Choice::StartWithWindows => "windows",
            Choice::StartWhenAsked | Choice::NoService => "ask",
        }
    }
}

/// What an install does about the reader's service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// `service=auto`: a service that Windows starts.
    Auto,
    /// `service=manual`: a service that is started when a program asks for it.
    Manual,
    /// `service=none`: no service, and one that is there is removed.
    NoService,
}

/// The words are not ones that the setup program accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadWords;

/// The most words that any form has.
const MOST_WORDS: usize = 3;

/// Reads the words that were given after the program's name. They are the whole list, or
/// they are refused.
pub fn parse<S: AsRef<str>>(words: &[S]) -> Result<Command, BadWords> {
    if words.len() > MOST_WORDS {
        return Err(BadWords);
    }
    let words: Vec<&str> = words.iter().map(AsRef::as_ref).collect();

    Ok(match words.as_slice() {
        [] => Command::Install,
        ["--no-service"] => Command::InstallNoService,
        ["uninstall"] => Command::Uninstall,
        ["raw", "on"] => Command::Raw(Switch::On),
        ["raw", "off"] => Command::Raw(Switch::Off),
        ["version"] => Command::Version,
        ["payload"] => Command::Payload,
        ["plan", "start=windows"] => Command::Plan(Choice::StartWithWindows),
        ["plan", "start=ask"] => Command::Plan(Choice::StartWhenAsked),
        ["plan", "--no-service"] => Command::Plan(Choice::NoService),
        ["elevated", "install", "service=auto"] => Command::ElevatedInstall(Service::Auto),
        ["elevated", "install", "service=manual"] => Command::ElevatedInstall(Service::Manual),
        ["elevated", "install", "service=none"] => Command::ElevatedInstall(Service::NoService),
        ["elevated", "uninstall"] => Command::ElevatedUninstall,
        ["elevated", "raw", "on"] => Command::ElevatedRaw(Switch::On),
        ["elevated", "raw", "off"] => Command::ElevatedRaw(Switch::Off),
        _ => return Err(BadWords),
    })
}

/// Reads the words as Windows hands them to a program. A word that is not Unicode is not in
/// the list.
pub fn parse_os<I: IntoIterator<Item = OsString>>(words: I) -> Result<Command, BadWords> {
    // One word more than any form has is enough to know that there are too many.
    let words: Vec<OsString> = words.into_iter().take(MOST_WORDS + 1).collect();
    let words: Vec<&str> = words
        .iter()
        .map(|word| word.to_str().ok_or(BadWords))
        .collect::<Result<_, _>>()?;
    parse(&words)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::{parse, parse_os, BadWords, Choice, Command, Service, Switch};

    /// Every list of words that is accepted, with what it asks for.
    const ACCEPTED: [(&[&str], Command); 16] = [
        (&[], Command::Install),
        (&["--no-service"], Command::InstallNoService),
        (&["uninstall"], Command::Uninstall),
        (&["raw", "on"], Command::Raw(Switch::On)),
        (&["raw", "off"], Command::Raw(Switch::Off)),
        (&["version"], Command::Version),
        (&["payload"], Command::Payload),
        (
            &["plan", "start=windows"],
            Command::Plan(Choice::StartWithWindows),
        ),
        (
            &["plan", "start=ask"],
            Command::Plan(Choice::StartWhenAsked),
        ),
        (&["plan", "--no-service"], Command::Plan(Choice::NoService)),
        (
            &["elevated", "install", "service=auto"],
            Command::ElevatedInstall(Service::Auto),
        ),
        (
            &["elevated", "install", "service=manual"],
            Command::ElevatedInstall(Service::Manual),
        ),
        (
            &["elevated", "install", "service=none"],
            Command::ElevatedInstall(Service::NoService),
        ),
        (&["elevated", "uninstall"], Command::ElevatedUninstall),
        (&["elevated", "raw", "on"], Command::ElevatedRaw(Switch::On)),
        (
            &["elevated", "raw", "off"],
            Command::ElevatedRaw(Switch::Off),
        ),
    ];

    #[test]
    fn each_form_is_read() {
        for (words, command) in ACCEPTED {
            assert_eq!(parse(words), Ok(command), "{words:?}");
        }
    }

    #[test]
    fn no_two_forms_ask_for_the_same() {
        for (at, (words, command)) in ACCEPTED.iter().enumerate() {
            for (other_words, other_command) in &ACCEPTED[..at] {
                assert_ne!(words, other_words);
                assert_ne!(command, other_command);
            }
        }
    }

    #[test]
    fn owned_words_are_read_like_borrowed_ones() {
        let words = vec!["plan".to_string(), "start=ask".to_string()];

        assert_eq!(parse(&words), Ok(Command::Plan(Choice::StartWhenAsked)));
        assert_eq!(parse::<String>(&[]), Ok(Command::Install));
    }

    /// Lists of words that are refused, each for a reason of its own.
    #[test]
    fn what_is_not_in_the_list_is_refused() {
        let long_word = "v".repeat(10_000);
        let long_version = format!("version{}", "n".repeat(10_000));
        let long_on = format!("o{}", "n".repeat(9_999));
        let refused: &[&[&str]] = &[
            // A path as a word.
            &[r"X:\Programs\CCOmem"],
            &[r"X:\Programs\CCOmem\ccomem-setup.exe"],
            &["plan", r"X:\Data"],
            &["plan", "start=windows", r"X:\Data"],
            &["elevated", "install", r"X:\Programs"],
            &["elevated", "install", "service=auto", r"X:\Programs"],
            &["elevated", "install", r"service=X:\Programs"],
            &["--no-service", r"X:\Programs"],
            &["uninstall", r"X:\Programs\CCOmem"],
            &[r"\\example.com\share\ccomem.exe"],
            &["."],
            &[".."],
            &["/"],
            // An extra word.
            &["version", "extra"],
            &["version", "version"],
            &["payload", "payload"],
            &["uninstall", "now"],
            &["raw", "on", "now"],
            &["raw", "on", "off"],
            &["plan", "start=ask", "extra"],
            &["plan", "start=windows", "start=ask"],
            &["plan", "--no-service", "start=ask"],
            &["elevated", "uninstall", "extra"],
            &["elevated", "install", "service=auto", "extra"],
            &["elevated", "raw", "on", "extra"],
            &["--no-service", "--no-service"],
            &["--no-service", "uninstall"],
            // A word that is missing.
            &["raw"],
            &["plan"],
            &["elevated"],
            &["elevated", "install"],
            &["elevated", "raw"],
            // A leading dash form that is not in the list.
            &["--version"],
            &["-v"],
            &["--help"],
            &["-h"],
            &["/?"],
            &["--uninstall"],
            &["--service"],
            &["--no-service=1"],
            &["-no-service"],
            &["--no-services"],
            &["/no-service"],
            &["--"],
            &["-"],
            &["plan", "--service"],
            &["plan", "-no-service"],
            &["elevated", "install", "--no-service"],
            &["elevated", "--no-service"],
            &["version", "--no-service"],
            // Upper case.
            &["Version"],
            &["VERSION"],
            &["Payload"],
            &["Uninstall"],
            &["RAW", "on"],
            &["raw", "ON"],
            &["raw", "Off"],
            &["Plan", "start=ask"],
            &["plan", "start=Windows"],
            &["plan", "START=ask"],
            &["plan", "--No-Service"],
            &["--No-Service"],
            &["Elevated", "uninstall"],
            &["elevated", "Install", "service=auto"],
            &["elevated", "install", "service=AUTO"],
            &["elevated", "install", "Service=auto"],
            // Two spaces, and spaces inside a word.
            &["raw  on"],
            &["raw on"],
            &["raw", "", "on"],
            &["raw", " on"],
            &["raw", "on "],
            &["plan  start=ask"],
            &["plan start=ask"],
            &["plan", "start= ask"],
            &["plan", "start =ask"],
            &[" version"],
            &["version "],
            &["ver sion"],
            &["elevated uninstall"],
            &["elevated", "raw on"],
            &["elevated", "install service=auto"],
            &[" "],
            &["  "],
            // An empty word.
            &[""],
            &["", ""],
            &["", "version"],
            &["version", ""],
            &["raw", ""],
            &["plan", ""],
            &["elevated", "", "uninstall"],
            // A word with a quote.
            &["\"version\""],
            &["version\""],
            &["\"version"],
            &["'version'"],
            &["raw", "\"on\""],
            &["plan", "start=\"ask\""],
            &["plan", "\"start=ask\""],
            &["elevated", "install", "service=\"auto\""],
            &["\"\""],
            &["\"--no-service\""],
            // A service, or a start, that is not in the list.
            &["elevated", "install", "service=other"],
            &["elevated", "install", "service="],
            &["elevated", "install", "service"],
            &["elevated", "install", "service=auto,manual"],
            &["elevated", "install", "service=automatic"],
            &["elevated", "install", "service=on"],
            &["elevated", "install", "service=demand"],
            &["elevated", "install", "service=auto=auto"],
            &["elevated", "install", "start=windows"],
            &["elevated", "install", "auto"],
            &["plan", "start=other"],
            &["plan", "start="],
            &["plan", "start"],
            &["plan", "start=windows,ask"],
            &["plan", "start=window"],
            &["plan", "service=auto"],
            &["plan", "windows"],
            &["raw", "maybe"],
            &["raw", "1"],
            &["raw", "true"],
            &["elevated", "raw", "maybe"],
            // Words that are in the list, in a place where they are not.
            &["install"],
            &["on"],
            &["off"],
            &["start=windows"],
            &["service=auto"],
            &["on", "raw"],
            &["uninstall", "elevated"],
            &["install", "elevated", "service=auto"],
            &["elevated", "elevated", "uninstall"],
            &["elevated", "version"],
            &["elevated", "payload"],
            &["elevated", "plan", "start=ask"],
            &["elevated", "install", "service=auto", "service=none"],
            &["help"],
            &["repair"],
            &["remove"],
            // A word of 10,000 characters.
            &[long_word.as_str()],
            &[long_version.as_str()],
            &["raw", long_on.as_str()],
            &["plan", long_word.as_str()],
            &["elevated", "install", long_word.as_str()],
            // A zero byte, and other characters that cannot be seen.
            &["version\u{0}"],
            &["\u{0}version"],
            &["ver\u{0}sion"],
            &["\u{0}"],
            &["raw", "on\u{0}"],
            &["raw", "on\u{0}off"],
            &["version\n"],
            &["version\r\n"],
            &["version\t"],
            &["raw\ton"],
            &["version\u{200b}"],
            &["\u{feff}version"],
            &["uninstall\u{a0}"],
            // Letters that look like the ones of a word in the list.
            &["versi\u{43e}n"],
            &["v\u{435}rsion"],
            &["\u{ff56}ersion"],
            &["raw", "\u{43e}n"],
            &["raw", "o\u{ff4e}"],
            &["uninsta\u{142}l"],
            &["plan", "start\u{ff1d}ask"],
            &["\u{2013}-no-service"],
            &["\u{2014}no-service"],
        ];
        assert!(refused.len() >= 40);

        for words in refused {
            assert_eq!(parse(words), Err(BadWords), "{words:?}");
        }
    }

    /// A source of made-up lists of words: words of the list, words that are nearly ones, in
    /// any order. It gives the same lists on every run.
    struct Lists {
        state: u64,
    }

    impl Lists {
        const WORDS: [&'static str; 28] = [
            "--no-service",
            "uninstall",
            "raw",
            "on",
            "off",
            "version",
            "payload",
            "plan",
            "start=windows",
            "start=ask",
            "elevated",
            "install",
            "service=auto",
            "service=manual",
            "service=none",
            "",
            " ",
            "Version",
            "version ",
            "start=",
            "service=other",
            "--no-services",
            "-",
            "raw on",
            "o\u{0}n",
            "\"on\"",
            "ask",
            "none",
        ];

        /// The next number (xorshift, 64 bits).
        fn number(&mut self) -> u64 {
            self.state ^= self.state << 13;
            self.state ^= self.state >> 7;
            self.state ^= self.state << 17;
            self.state
        }

        fn below(&mut self, limit: usize) -> usize {
            (self.number() % limit as u64) as usize
        }

        /// A list of no to four words. Most of its words are ones of the real list.
        fn list(&mut self) -> Vec<&'static str> {
            (0..self.below(5))
                .map(|_| {
                    let among = if self.below(8) == 0 {
                        Self::WORDS.len()
                    } else {
                        15
                    };
                    Self::WORDS[self.below(among)]
                })
                .collect()
        }
    }

    /// 50,000 made-up lists: one is accepted only when it is, word for word, one of the
    /// sixteen forms.
    #[test]
    fn only_the_sixteen_forms_are_accepted() {
        let mut lists = Lists { state: 1 };
        let mut accepted = 0;

        for _ in 0..50_000 {
            let words = lists.list();
            let in_the_list = ACCEPTED.iter().any(|(form, _)| *form == words.as_slice());

            let parsed = parse(&words);

            assert_eq!(parsed.is_ok(), in_the_list, "{words:?}");
            if parsed.is_ok() {
                accepted += 1;
            }
        }

        // Many of the lists were good ones, so the test was not only about refusing.
        assert!(accepted > 1_000, "only {accepted} lists were accepted");
    }

    /// What a choice means for the service, and the word that the settings keep for it.
    #[test]
    fn a_choice_names_a_service_and_a_start() {
        assert_eq!(Choice::StartWithWindows.service(), Service::Auto);
        assert_eq!(Choice::StartWhenAsked.service(), Service::Manual);
        assert_eq!(Choice::NoService.service(), Service::NoService);

        assert_eq!(Choice::StartWithWindows.start(), "windows");
        assert_eq!(Choice::StartWhenAsked.start(), "ask");
        // Without a service nothing can start with Windows without a question from Windows.
        assert_eq!(Choice::NoService.start(), "ask");
    }

    fn os(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn words_from_windows_are_read_the_same() {
        for (words, command) in ACCEPTED {
            assert_eq!(parse_os(os(words)), Ok(command), "{words:?}");
        }
        for words in [
            &["Version"][..],
            &["version", "extra"],
            &["raw"],
            &["raw", "on", "now"],
            &["elevated", "install", "service=auto", "extra"],
            &[""],
        ] {
            assert_eq!(parse_os(os(words)), Err(BadWords), "{words:?}");
        }
    }

    /// A word that is not Unicode: half of a pair of UTF-16 units.
    #[cfg(windows)]
    #[test]
    fn a_word_that_is_not_unicode_is_refused() {
        use std::os::windows::ffi::OsStringExt;

        let half = OsString::from_wide(&[0xd800]);
        let version_and_half = OsString::from_wide(&[
            u16::from(b'v'),
            u16::from(b'e'),
            u16::from(b'r'),
            u16::from(b's'),
            u16::from(b'i'),
            u16::from(b'o'),
            u16::from(b'n'),
            0xd800,
        ]);

        assert_eq!(parse_os([half.clone()]), Err(BadWords));
        assert_eq!(parse_os([version_and_half]), Err(BadWords));
        assert_eq!(
            parse_os([OsString::from("raw"), half.clone()]),
            Err(BadWords)
        );
        assert_eq!(parse_os([OsString::from("version"), half]), Err(BadWords));
    }

    /// More words than any form has are refused without an end: the list may be as long as
    /// it likes.
    #[test]
    fn a_very_long_list_is_refused() {
        let many = vec!["version"; 100_000];
        assert_eq!(parse(&many), Err(BadWords));

        let endless = std::iter::repeat_with(|| OsString::from("version")).take(10_000_000);
        assert_eq!(parse_os(endless), Err(BadWords));
    }
}
