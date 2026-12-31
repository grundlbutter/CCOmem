//! The ways the setup program can end: for each, a number that a program can read and one
//! fixed sentence that a person can.

#![forbid(unsafe_code)]

/// What a removal left behind: one of these parts, or several of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left(u8);

impl Left {
    /// Nothing.
    pub const NOTHING: Left = Left(0);
    /// A program that was in use. It goes at the next restart.
    pub const PROGRAM_IN_USE: Left = Left(1);
    /// The reader's data folder.
    pub const DATA: Left = Left(2);
    /// The reader's service.
    pub const SERVICE: Left = Left(4);
    /// The entry among the installed programs, or the switch for raw access.
    pub const ENTRY: Left = Left(8);
    /// The program folder, with something in it.
    pub const PROGRAM_FOLDER: Left = Left(16);

    /// All parts together.
    const ALL: u8 = 31;

    /// The parts of both.
    pub const fn and(self, other: Left) -> Left {
        Left(self.0 | other.0)
    }

    /// Whether a part is among these.
    pub const fn has(self, part: Left) -> bool {
        self.0 & part.0 != 0
    }
}

/// A way the setup program ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// All was done.
    Done,
    /// The person cancelled, and nothing was changed.
    Cancelled,
    /// The words after the program's name were not ones it accepts.
    BadWords,
    /// One of the words that setup starts itself with was given, without administrator
    /// rights.
    NotByItself,
    /// There is no desktop to show a window on.
    NoDesktop,
    /// This build of setup carries no program files, so it cannot install any.
    NoFiles,
    /// The program folder is there already and cannot be trusted.
    ProgramFolder,
    /// A program of CCOmem is still running.
    StillRunning,
    /// A written file was not what it should be.
    BadFile,
    /// The data folder is there already and cannot be trusted.
    DataFolder,
    /// The service could not be registered.
    ServiceNotRegistered,
    /// The service could not be stopped.
    ServiceNotStopped,
    /// The entry in Windows' list of installed programs could not be written.
    NoEntry,
    /// Something could not be removed. The step with administrator rights says what, with
    /// [`Status::Left`].
    NotAllRemoved,
    /// Raw access could not be switched.
    RawNotSwitched,
    /// Windows could not start the step that needs administrator rights.
    NotStarted,
    /// The step with administrator rights that removes CCOmem left this behind.
    Left(Left),
}

impl Status {
    /// The number of [`Status::Left`] is this and the numbers of its parts.
    const LEFT_FROM: u8 = 20;

    /// Every status but [`Status::Left`], in the order of its number.
    pub const ALL: [Status; 16] = [
        Status::Done,
        Status::Cancelled,
        Status::BadWords,
        Status::NotByItself,
        Status::NoDesktop,
        Status::NoFiles,
        Status::ProgramFolder,
        Status::StillRunning,
        Status::BadFile,
        Status::DataFolder,
        Status::ServiceNotRegistered,
        Status::ServiceNotStopped,
        Status::NoEntry,
        Status::NotAllRemoved,
        Status::RawNotSwitched,
        Status::NotStarted,
    ];

    /// The table: the number that the program ends with, and the one sentence for it.
    const fn row(self) -> (u8, &'static str) {
        match self {
            Status::Done => (0, "Done."),
            Status::Cancelled => (1, "Cancelled: nothing was changed."),
            Status::BadWords => (2, "The words were not understood."),
            Status::NotByItself => (3, "This step is started by setup itself."),
            Status::NoDesktop => (4, "There is no desktop to show a window on."),
            Status::NoFiles => (10, "This build of setup carries no program files."),
            Status::ProgramFolder => (
                11,
                "The program folder exists already, and it is a link or was not made by an \
                 administrator.",
            ),
            Status::StillRunning => (
                12,
                "A CCOmem program is still running, so its file cannot be replaced.",
            ),
            Status::BadFile => (
                13,
                "A file was not written as it should be, so everything new was removed again.",
            ),
            Status::DataFolder => (
                14,
                "The data folder exists already, and it is a link, was not made by an \
                 administrator, or holds something although CCOmem is not installed.",
            ),
            Status::ServiceNotRegistered => (15, "The service could not be registered."),
            Status::ServiceNotStopped => (16, "The service could not be stopped."),
            Status::NoEntry => (
                17,
                "The entry in Windows' list of installed programs could not be written, but \
                 the rest is installed.",
            ),
            Status::NotAllRemoved => (18, "Not everything could be removed."),
            Status::RawNotSwitched => (19, "Raw access could not be switched."),
            Status::NotStarted => (
                20,
                "Windows could not start the step with administrator rights.",
            ),
            Status::Left(left) => (Status::LEFT_FROM + left.0, Status::NotAllRemoved.sentence()),
        }
    }

    /// The number that the program ends with.
    pub const fn code(self) -> u8 {
        self.row().0
    }

    /// The one sentence that says this status to a person.
    pub const fn sentence(self) -> &'static str {
        self.row().1
    }

    /// The status that a number stands for, when it stands for one.
    pub fn from_code(code: u32) -> Option<Status> {
        let left = (1..=Left::ALL).map(|parts| Status::Left(Left(parts)));
        Status::ALL
            .into_iter()
            .chain(left)
            .find(|status| u32::from(status.code()) == code)
    }
}

#[cfg(test)]
mod tests {
    use super::{Left, Status};

    /// The whole table, written out: every number with its sentence.
    const TABLE: [(u8, &str); 16] = [
        (0, "Done."),
        (1, "Cancelled: nothing was changed."),
        (2, "The words were not understood."),
        (3, "This step is started by setup itself."),
        (4, "There is no desktop to show a window on."),
        (10, "This build of setup carries no program files."),
        (
            11,
            "The program folder exists already, and it is a link or was not made by an \
             administrator.",
        ),
        (
            12,
            "A CCOmem program is still running, so its file cannot be replaced.",
        ),
        (
            13,
            "A file was not written as it should be, so everything new was removed again.",
        ),
        (
            14,
            "The data folder exists already, and it is a link, was not made by an \
             administrator, or holds something although CCOmem is not installed.",
        ),
        (15, "The service could not be registered."),
        (16, "The service could not be stopped."),
        (
            17,
            "The entry in Windows' list of installed programs could not be written, but the \
             rest is installed.",
        ),
        (18, "Not everything could be removed."),
        (19, "Raw access could not be switched."),
        (
            20,
            "Windows could not start the step with administrator rights.",
        ),
    ];

    #[test]
    fn each_status_has_its_number_and_sentence() {
        let table: Vec<(u8, &str)> = Status::ALL
            .iter()
            .map(|status| (status.code(), status.sentence()))
            .collect();

        assert_eq!(table, TABLE);
    }

    /// The numbers are 0 to 4 and 10 to 20, each once: no gap in the two runs, and no number
    /// with two meanings.
    #[test]
    fn the_table_has_no_gap_and_no_double() {
        let codes: Vec<u8> = Status::ALL.iter().map(|status| status.code()).collect();
        let expected: Vec<u8> = (0..=4).chain(10..=20).collect();
        assert_eq!(codes, expected);

        for (at, status) in Status::ALL.iter().enumerate() {
            for other in &Status::ALL[..at] {
                assert_ne!(status, other);
                assert_ne!(status.code(), other.code());
                assert_ne!(status.sentence(), other.sentence());
            }
        }
    }

    /// The list of all statuses leaves none out. A new status that is not put into the list
    /// does not compile here.
    #[test]
    fn the_list_holds_every_status() {
        for status in Status::ALL {
            let at = match status {
                Status::Done => 0,
                Status::Cancelled => 1,
                Status::BadWords => 2,
                Status::NotByItself => 3,
                Status::NoDesktop => 4,
                Status::NoFiles => 5,
                Status::ProgramFolder => 6,
                Status::StillRunning => 7,
                Status::BadFile => 8,
                Status::DataFolder => 9,
                Status::ServiceNotRegistered => 10,
                Status::ServiceNotStopped => 11,
                Status::NoEntry => 12,
                Status::NotAllRemoved => 13,
                Status::RawNotSwitched => 14,
                Status::NotStarted => 15,
                Status::Left(_) => panic!("it has a test of its own"),
            };
            assert_eq!(Status::ALL[at], status);
        }
    }

    /// Each sentence is one sentence: it starts with a capital letter, ends with a full stop,
    /// and has no other full stop, no line break and no doubled blank in it.
    #[test]
    fn each_sentence_is_one_plain_sentence() {
        for status in Status::ALL {
            let sentence = status.sentence();
            assert!(
                sentence.starts_with(|first: char| first.is_ascii_uppercase()),
                "{sentence:?}"
            );
            assert_eq!(sentence.matches('.').count(), 1, "{sentence:?}");
            assert!(sentence.ends_with('.'), "{sentence:?}");
            assert!(!sentence.contains("  "), "{sentence:?}");
            assert!(
                sentence
                    .chars()
                    .all(|character| character.is_ascii() && !character.is_ascii_control()),
                "{sentence:?}"
            );
        }
    }

    #[test]
    fn a_number_gives_its_status_back() {
        for status in Status::ALL {
            assert_eq!(Status::from_code(u32::from(status.code())), Some(status));
        }
        for code in (5..10).chain(52..300).chain([u32::MAX, 256, 0x100 + 2]) {
            assert_eq!(Status::from_code(code), None, "{code}");
        }
    }

    /// 20 and 1 for a program in use, 2 for the data folder, 4 for the service, 8 for an
    /// entry, 16 for the program folder.
    #[test]
    fn what_was_left_is_in_the_number() {
        let parts = [
            (Left::PROGRAM_IN_USE, 21),
            (Left::DATA, 22),
            (Left::SERVICE, 24),
            (Left::ENTRY, 28),
            (Left::PROGRAM_FOLDER, 36),
        ];
        for (part, code) in parts {
            assert_eq!(Status::Left(part).code(), code);
            assert!(!Left::NOTHING.has(part));
            for (other, _) in parts {
                assert_eq!(part.has(other), part == other);
            }
        }
        for code in 21..=51 {
            let status = Status::from_code(code).expect("a status");
            assert!(matches!(status, Status::Left(_)), "{code}");
            assert_eq!(u32::from(status.code()), code);
            assert_eq!(status.sentence(), "Not everything could be removed.");
        }
        let all = parts
            .iter()
            .fold(Left::NOTHING, |all, (part, _)| all.and(*part));
        assert_eq!(Status::Left(all).code(), 51);
    }
}
