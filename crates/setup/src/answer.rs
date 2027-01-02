//! What the setup program does with the words it was given: the lines it prints, and the
//! status it ends with. Whatever opens a window or changes something is behind the trait
//! [`Pc`].

#![forbid(unsafe_code)]

use crate::carried::Carried;
use crate::elevated::Step;
use crate::flows::Flow;
use crate::plan::{plan, Facts};
use crate::sentences::{carried_line, version_line};
use crate::status::{Ended, Status};
use crate::words::{BadWords, Command};

/// What the program prints, and how it ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// How the program ends: its status, and Windows' number for a call that failed.
    pub ended: Ended,
    /// The lines that were asked for. There are none unless the status is [`Status::Done`].
    pub lines: Vec<String>,
}

impl Answer {
    /// What goes to the standard output: the lines that were asked for, each with a line
    /// end. It is empty when the program does not end with [`Status::Done`].
    pub fn output(&self) -> String {
        if self.ended != Status::Done {
            return String::new();
        }
        self.lines.iter().map(|line| format!("{line}\n")).collect()
    }

    /// What goes to the error output: the one sentence of the status with a line end, and
    /// Windows' number when there is one, when the program does not end with
    /// [`Status::Done`]. It is empty when it does.
    pub fn error_output(&self) -> String {
        if self.ended == Status::Done {
            return String::new();
        }
        format!("{}\n", self.ended.sentence())
    }
}

/// What the words can ask of the PC that setup runs on.
pub trait Pc {
    /// Whether this process has administrator rights.
    fn has_rights(&self) -> bool;
    /// What is known about this PC. It is only looked at.
    fn facts(&self) -> Facts;
    /// Takes one of the steps that need administrator rights.
    fn take(&self, step: Step, carried: &[Carried]) -> Ended;
    /// Goes through one of the flows with the person, in windows.
    fn go(&self, flow: Flow) -> Status;
}

/// The answer to the words that were given.
///
/// `carried` is what the program carries. The PC is asked only what the words need: about
/// its rights only for the words that setup starts itself with, and a step is taken only
/// when it has them.
pub fn answer(words: Result<Command, BadWords>, carried: &[Carried], pc: &dyn Pc) -> Answer {
    let lines = match words {
        Ok(Command::Version) => vec![version_line(env!("CARGO_PKG_VERSION"))],
        Ok(Command::Payload) if carried.is_empty() => return Status::NoFiles.into(),
        Ok(Command::Payload) => carried
            .iter()
            .map(|file| carried_line(file.name, file.bytes.len(), &file.sha256))
            .collect(),
        Ok(Command::Plan(choice)) => plan(&pc.facts(), choice),
        Ok(Command::ElevatedInstall(service)) => {
            return with_rights(pc, Step::Install(service), carried)
        }
        Ok(Command::ElevatedUninstall) => return with_rights(pc, Step::Uninstall, carried),
        Ok(Command::ElevatedRaw(switch)) => return with_rights(pc, Step::Raw(switch), carried),
        Ok(Command::Install) => return pc.go(Flow::Install { with_service: true }).into(),
        Ok(Command::InstallNoService) => {
            return pc
                .go(Flow::Install {
                    with_service: false,
                })
                .into()
        }
        Ok(Command::Uninstall) => return pc.go(Flow::Uninstall).into(),
        Ok(Command::Raw(switch)) => return pc.go(Flow::Raw(switch)).into(),
        Err(BadWords) => return Status::BadWords.into(),
    };
    Answer {
        ended: Status::Done.into(),
        lines,
    }
}

/// Takes a step when this process has administrator rights, and else says that nobody but
/// setup starts it.
fn with_rights(pc: &dyn Pc, step: Step, carried: &[Carried]) -> Answer {
    if pc.has_rights() {
        pc.take(step, carried).into()
    } else {
        Status::NotByItself.into()
    }
}

/// The answer that only ends and prints no lines.
impl From<Ended> for Answer {
    fn from(ended: Ended) -> Answer {
        Answer {
            ended,
            lines: Vec::new(),
        }
    }
}

impl From<Status> for Answer {
    fn from(status: Status) -> Answer {
        Ended::from(status).into()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::{answer, Answer, Pc};
    use crate::carried::Carried;
    use crate::elevated::Step;
    use crate::flows::Flow;
    use crate::plan::{plan, Facts};
    use crate::status::{Ended, Status};
    use crate::words::{parse, BadWords, Choice, Command, Service, Switch};

    /// A PC that must be asked nothing.
    struct NotAsked;

    impl Pc for NotAsked {
        fn has_rights(&self) -> bool {
            panic!("these words do not need to know about administrator rights")
        }
        fn facts(&self) -> Facts {
            panic!("these words do not need to know anything about the PC")
        }
        fn take(&self, step: Step, _: &[Carried]) -> Ended {
            panic!("these words must not take the step {step:?}")
        }
        fn go(&self, flow: Flow) -> Status {
            panic!("these words must not open the windows of {flow:?}")
        }
    }

    /// A PC that only has facts.
    struct WithFacts(Facts);

    impl Pc for WithFacts {
        fn has_rights(&self) -> bool {
            NotAsked.has_rights()
        }
        fn facts(&self) -> Facts {
            self.0.clone()
        }
        fn take(&self, step: Step, carried: &[Carried]) -> Ended {
            NotAsked.take(step, carried)
        }
        fn go(&self, flow: Flow) -> Status {
            NotAsked.go(flow)
        }
    }

    /// A PC with or without administrator rights that notes the steps it is asked to take.
    struct WithSteps {
        rights: bool,
        ends_with: Ended,
        steps: RefCell<Vec<(Step, usize)>>,
    }

    impl Pc for WithSteps {
        fn has_rights(&self) -> bool {
            self.rights
        }
        fn facts(&self) -> Facts {
            NotAsked.facts()
        }
        fn take(&self, step: Step, carried: &[Carried]) -> Ended {
            self.steps.borrow_mut().push((step, carried.len()));
            self.ends_with
        }
        fn go(&self, flow: Flow) -> Status {
            NotAsked.go(flow)
        }
    }

    /// A PC that notes the flow it is asked to go through.
    struct WithFlows(Status, RefCell<Vec<Flow>>);

    impl Pc for WithFlows {
        fn has_rights(&self) -> bool {
            NotAsked.has_rights()
        }
        fn facts(&self) -> Facts {
            NotAsked.facts()
        }
        fn take(&self, step: Step, carried: &[Carried]) -> Ended {
            NotAsked.take(step, carried)
        }
        fn go(&self, flow: Flow) -> Status {
            self.1.borrow_mut().push(flow);
            self.0
        }
    }

    fn with_steps(rights: bool, ends_with: Ended) -> WithSteps {
        let steps = RefCell::new(Vec::new());
        WithSteps {
            rights,
            ends_with,
            steps,
        }
    }

    fn ends_with(ended: impl Into<Ended>) -> Answer {
        Answer {
            ended: ended.into(),
            lines: Vec::new(),
        }
    }

    fn for_words(words: &[&str]) -> Answer {
        answer(parse(words), &[], &NotAsked)
    }

    #[test]
    fn words_not_understood_end_with_2() {
        let given = answer(Err(BadWords), &[], &NotAsked);

        assert_eq!(given, ends_with(Status::BadWords));
        assert_eq!(given.ended.code(), 2);
        assert_eq!(given.output(), "");
        assert_eq!(given.error_output(), "The words were not understood.\n");
        assert_eq!(for_words(&["version", "extra"]), given);
    }

    #[test]
    fn version_prints_the_packages_version() {
        let given = for_words(&["version"]);

        assert_eq!(given.ended, Status::Done);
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
        assert_eq!(given.ended.code(), 10);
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

        let given = answer(Ok(Command::Payload), &carried, &NotAsked);

        assert_eq!(given.ended, Status::Done);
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
            let given = answer(parse(&words), &[], &WithFacts(facts.clone()));

            assert_eq!(given.ended, Status::Done);
            assert_eq!(given.lines, plan(&facts, choice));
            assert!(given.lines.len() >= 12);
            assert_eq!(given.output(), given.lines.join("\n") + "\n");
            assert_eq!(given.error_output(), "");
        }
    }

    const BY_SETUP_ITSELF: [(Command, Step); 6] = [
        (
            Command::ElevatedInstall(Service::Auto),
            Step::Install(Service::Auto),
        ),
        (
            Command::ElevatedInstall(Service::Manual),
            Step::Install(Service::Manual),
        ),
        (
            Command::ElevatedInstall(Service::NoService),
            Step::Install(Service::NoService),
        ),
        (Command::ElevatedUninstall, Step::Uninstall),
        (Command::ElevatedRaw(Switch::On), Step::Raw(Switch::On)),
        (Command::ElevatedRaw(Switch::Off), Step::Raw(Switch::Off)),
    ];

    #[test]
    fn without_rights_such_a_step_ends_with_3() {
        for (command, _) in BY_SETUP_ITSELF {
            let pc = with_steps(false, Status::Done.into());
            let given = answer(Ok(command), &[], &pc);

            assert_eq!(pc.steps.take(), [], "{command:?}");
            assert_eq!(given, ends_with(Status::NotByItself), "{command:?}");
            assert_eq!(given.ended.code(), 3);
            assert_eq!(given.output(), "");
            assert_eq!(
                given.error_output(),
                "This step is started by setup itself.\n"
            );
        }
    }

    /// With rights the step is taken, once, and the way it ended is the answer.
    #[test]
    fn with_rights_the_step_is_taken() {
        let carried = [Carried {
            name: "alpha.exe",
            bytes: b"MZ",
            sha256: [0; 32],
        }];
        for (command, step) in BY_SETUP_ITSELF {
            for ended in [
                Status::Done.into(),
                Status::StillRunning.into(),
                Ended::after(Status::NoEntry, 5),
            ] {
                let pc = with_steps(true, ended);

                assert_eq!(answer(Ok(command), &carried, &pc), ends_with(ended));
                assert_eq!(pc.steps.take(), [(step, 1)]);
            }
        }
    }

    /// The words that open windows lead to their flow, once, and the program ends the way
    /// the flow ends.
    #[test]
    fn each_flow_has_its_words() {
        let with_service = |with_service| Flow::Install { with_service };
        for (command, flow) in [
            (Command::Install, with_service(true)),
            (Command::InstallNoService, with_service(false)),
            (Command::Uninstall, Flow::Uninstall),
            (Command::Raw(Switch::On), Flow::Raw(Switch::On)),
            (Command::Raw(Switch::Off), Flow::Raw(Switch::Off)),
        ] {
            for status in Status::ALL {
                let pc = WithFlows(status, RefCell::default());

                assert_eq!(answer(Ok(command), &[], &pc), ends_with(status));
                assert_eq!(pc.1.take(), [flow]);
            }
        }
    }

    /// Whatever the status is, it is said in one place only: the lines on the standard
    /// output when all is done, and else the one sentence on the error output.
    #[test]
    fn a_status_is_said_in_one_place_only() {
        for status in Status::ALL {
            let mut given = Answer {
                ended: status.into(),
                lines: vec!["a line".to_string(), "another".to_string()],
            };

            if status == Status::Done {
                assert_eq!(given.output(), "a line\nanother\n");
                assert_eq!(given.error_output(), "");
            } else {
                assert_eq!(given.output(), "");
                assert_eq!(given.error_output(), format!("{}\n", status.sentence()));
                given.ended.windows = Some(1053);
                let number = "Windows gave the error number 1053.";
                let both = format!("{} {number}\n", status.sentence());
                assert_eq!(given.error_output(), both);
            }
        }
    }
}
