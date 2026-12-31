//! What the setup program answers to the words that only print: the lines it prints, and the
//! status it ends with. Nothing here opens a window or changes anything.

#![forbid(unsafe_code)]

use crate::carried::Carried;
use crate::plan::{plan, Facts};
use crate::sentences::{carried_line, version_line};
use crate::status::Status;
use crate::words::{BadWords, Command};

/// What the program prints, and how it ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The status that the program ends with.
    pub status: Status,
    /// The lines that were asked for. There are none unless the status is [`Status::Done`].
    pub lines: Vec<String>,
}

impl Answer {
    /// What goes to the standard output: the lines that were asked for, each with a line
    /// end. It is empty when the program does not end with [`Status::Done`].
    pub fn output(&self) -> String {
        if self.status != Status::Done {
            return String::new();
        }
        self.lines.iter().map(|line| format!("{line}\n")).collect()
    }

    /// What goes to the error output: the one sentence of the status with a line end, when
    /// the program does not end with [`Status::Done`]. It is empty when it does.
    pub fn error_output(&self) -> String {
        if self.status == Status::Done {
            return String::new();
        }
        format!("{}\n", self.status.sentence())
    }
}

/// The answer to the words that were given.
///
/// `has_rights` says whether this process has administrator rights. It is asked only when
/// the words are ones that setup starts itself with. `carried` and `facts` are what the
/// program carries and what it knows about this PC.
pub fn answer(
    words: Result<Command, BadWords>,
    has_rights: impl FnOnce() -> bool,
    carried: &[Carried],
    facts: &Facts,
) -> Answer {
    let lines = match words {
        Ok(Command::Version) => vec![version_line(env!("CARGO_PKG_VERSION"))],
        Ok(Command::Payload) if carried.is_empty() => return Status::NoFiles.into(),
        Ok(Command::Payload) => carried
            .iter()
            .map(|file| carried_line(file.name, file.bytes.len(), &file.sha256))
            .collect(),
        Ok(Command::Plan(choice)) => plan(facts, choice),
        Ok(Command::ElevatedInstall(_) | Command::ElevatedUninstall | Command::ElevatedRaw(_)) => {
            // The steps themselves are not built yet. With rights they are answered like
            // words that are not in the list.
            let status = if has_rights() {
                Status::BadWords
            } else {
                Status::NotByItself
            };
            return status.into();
        }
        // The flows with windows are not built yet either.
        Ok(Command::Install | Command::InstallNoService | Command::Uninstall | Command::Raw(_))
        | Err(BadWords) => return Status::BadWords.into(),
    };
    Answer {
        status: Status::Done,
        lines,
    }
}

impl From<Status> for Answer {
    /// The answer that only ends with a status and prints no lines.
    fn from(status: Status) -> Answer {
        Answer {
            status,
            lines: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{answer, Answer};
    use crate::carried::Carried;
    use crate::plan::{plan, Facts};
    use crate::status::Status;
    use crate::words::{parse, BadWords, Choice, Command, Service, Switch};

    /// Whether the process has rights must not be asked for these words.
    fn not_asked() -> bool {
        panic!("these words do not need to know about administrator rights")
    }

    fn ends_with(status: Status) -> Answer {
        Answer {
            status,
            lines: Vec::new(),
        }
    }

    fn for_words(words: &[&str]) -> Answer {
        answer(parse(words), not_asked, &[], &Facts::not_looked_at())
    }

    #[test]
    fn words_not_understood_end_with_2() {
        let given = answer(Err(BadWords), not_asked, &[], &Facts::not_looked_at());

        assert_eq!(given, ends_with(Status::BadWords));
        assert_eq!(given.status.code(), 2);
        assert_eq!(given.output(), "");
        assert_eq!(given.error_output(), "The words were not understood.\n");
        assert_eq!(for_words(&["version", "extra"]), given);
    }

    #[test]
    fn version_prints_the_packages_version() {
        let given = for_words(&["version"]);

        assert_eq!(given.status, Status::Done);
        assert_eq!(
            given.lines,
            [format!("CCOmem setup {}", env!("CARGO_PKG_VERSION"))]
        );
        assert_eq!(
            given.output(),
            format!("CCOmem setup {}\n", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(given.error_output(), "");
    }

    #[test]
    fn payload_without_files_ends_with_10() {
        let given = for_words(&["payload"]);

        assert_eq!(given, ends_with(Status::NoFiles));
        assert_eq!(given.status.code(), 10);
        assert_eq!(given.output(), "");
        assert_eq!(
            given.error_output(),
            "This build of setup carries no program files.\n"
        );
    }

    #[test]
    fn payload_prints_a_line_for_each_file() {
        let mut sha256 = [0_u8; 32];
        sha256[0] = 0xab;
        sha256[31] = 0x0c;
        let carried = [
            Carried {
                name: "alpha.exe",
                bytes: b"MZ and more",
                sha256,
            },
            Carried {
                name: "bravo.exe",
                bytes: b"MZ",
                sha256: [0x11; 32],
            },
        ];

        let given = answer(
            Ok(Command::Payload),
            not_asked,
            &carried,
            &Facts::not_looked_at(),
        );

        assert_eq!(given.status, Status::Done);
        assert_eq!(
            given.lines,
            [
                format!("alpha.exe: 11 bytes, SHA-256 ab{}0c", "0".repeat(60)),
                format!("bravo.exe: 2 bytes, SHA-256 {}", "1".repeat(64)),
            ]
        );
        assert_eq!(
            given.output(),
            format!("{}\n{}\n", given.lines[0], given.lines[1])
        );
        assert_eq!(given.error_output(), "");
    }

    #[test]
    fn plan_prints_the_plan_for_the_choice() {
        let mut facts = Facts::not_looked_at();
        facts.install_folder = crate::plan::Seen::Present;

        for (words, choice) in [
            (["plan", "start=windows"], Choice::StartWithWindows),
            (["plan", "start=ask"], Choice::StartWhenAsked),
            (["plan", "--no-service"], Choice::NoService),
        ] {
            let given = answer(parse(&words), not_asked, &[], &facts);

            assert_eq!(given.status, Status::Done);
            assert_eq!(given.lines, plan(&facts, choice));
            assert!(given.lines.len() >= 12);
            assert_eq!(given.output(), given.lines.join("\n") + "\n");
            assert_eq!(given.error_output(), "");
        }
    }

    const BY_SETUP_ITSELF: [Command; 6] = [
        Command::ElevatedInstall(Service::Auto),
        Command::ElevatedInstall(Service::Manual),
        Command::ElevatedInstall(Service::NoService),
        Command::ElevatedUninstall,
        Command::ElevatedRaw(Switch::On),
        Command::ElevatedRaw(Switch::Off),
    ];

    #[test]
    fn without_rights_such_a_step_ends_with_3() {
        for command in BY_SETUP_ITSELF {
            let given = answer(Ok(command), || false, &[], &Facts::not_looked_at());

            assert_eq!(given, ends_with(Status::NotByItself), "{command:?}");
            assert_eq!(given.status.code(), 3);
            assert_eq!(given.output(), "");
            assert_eq!(
                given.error_output(),
                "This step is started by setup itself.\n"
            );
        }
    }

    /// The steps themselves are not built yet. With rights they do nothing, and say that
    /// the words were not understood.
    #[test]
    fn with_rights_the_step_is_not_there_yet() {
        for command in BY_SETUP_ITSELF {
            let given = answer(Ok(command), || true, &[], &Facts::not_looked_at());

            assert_eq!(given, ends_with(Status::BadWords), "{command:?}");
        }
    }

    /// The words that open windows are not built yet either.
    #[test]
    fn the_flows_are_not_there_yet() {
        for command in [
            Command::Install,
            Command::InstallNoService,
            Command::Uninstall,
            Command::Raw(Switch::On),
            Command::Raw(Switch::Off),
        ] {
            let given = answer(Ok(command), not_asked, &[], &Facts::not_looked_at());

            assert_eq!(given, ends_with(Status::BadWords), "{command:?}");
        }
    }

    /// Whatever the status is, it is said in one place only: the lines on the standard
    /// output when all is done, and else the one sentence on the error output.
    #[test]
    fn a_status_is_said_in_one_place_only() {
        for status in Status::ALL {
            let given = Answer {
                status,
                lines: vec!["a line".to_string(), "another".to_string()],
            };

            if status == Status::Done {
                assert_eq!(given.output(), "a line\nanother\n");
                assert_eq!(given.error_output(), "");
            } else {
                assert_eq!(given.output(), "");
                assert_eq!(given.error_output(), format!("{}\n", status.sentence()));
            }
        }
    }
}
