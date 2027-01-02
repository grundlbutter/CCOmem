//! The ways the setup program can end: for each, a number that a program can read and one
//! fixed sentence that a person can.

#![forbid(unsafe_code)]

use crate::sentences::with_windows_error;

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
    /// The entry among the installed programs or in the Start menu, or the switch for raw access.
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
    /// All is installed, and the reader's service did not start.
    ReaderNotStarted,
    /// The step with administrator rights ended with a number that it never ends with.
    NotToItsEnd,
    /// All is installed, and a console does not find the programs by their names.
    NotOnSearchPath,
    /// All is installed, and the Start menu has no entry for it.
    NoStartEntry,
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
    /// Raw access was switched, and there is no service that could be started again. A reader
    /// that the person started themselves goes on as before.
    RawAtNextStart,
    /// Windows could not start the step that needs administrator rights.
    NotStarted,
    /// The step with administrator rights that removes CCOmem left this behind.
    Left(Left),
}

impl Status {
    /// The number of [`Status::Left`] is this and the numbers of its parts.
    const LEFT_FROM: u8 = 20;

    /// Every status but [`Status::Left`], in the order of its number.
    pub const ALL: [Status; 21] = [
        Status::Done,
        Status::Cancelled,
        Status::BadWords,
        Status::NotByItself,
        Status::NoDesktop,
        Status::ReaderNotStarted,
        Status::NotToItsEnd,
        Status::NotOnSearchPath,
        Status::NoStartEntry,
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
        Status::RawAtNextStart,
    ];

    /// The table: the number that the program ends with, and the one sentence for it.
    const fn row(self) -> (u8, &'static str) {
        match self {
            Status::Done => (0, "Done."),
            Status::Cancelled => (1, "Cancelled: nothing was changed."),
            Status::BadWords => (2, "The words were not understood."),
            Status::NotByItself => (3, "This step is started by setup itself."),
            Status::NoDesktop => (4, "There is no desktop to show a window on."),
            Status::ReaderNotStarted => (
                5,
                "CCOmem is installed, but its game reader could not be started.",
            ),
            Status::NotToItsEnd => (
                6,
                "The step with administrator rights began, but it did not come to its end.",
            ),
            Status::NotOnSearchPath => (
                7,
                "CCOmem is installed, but its folder could not be added to Windows' search path, \
                 which matters only to people who type commands.",
            ),
            Status::NoStartEntry => (
                8,
                "CCOmem is installed, but its entry in the Start menu could not be made.",
            ),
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
            Status::ServiceNotRegistered => (15, "The game reader could not be set up in Windows."),
            Status::ServiceNotStopped => (16, "The game reader could not be stopped."),
            Status::NoEntry => (
                17,
                "The entry in Windows' list of installed programs could not be written, but \
                 the rest is installed.",
            ),
            Status::NotAllRemoved => (18, "Not everything could be removed."),
            Status::RawNotSwitched => (
                19,
                "Whether other programs can read the game through CCOmem could not be changed.",
            ),
            Status::NotStarted => (
                20,
                "Windows could not start the step with administrator rights.",
            ),
            Status::Left(left) => (Status::LEFT_FROM + left.0, Status::NotAllRemoved.sentence()),
            Status::RawAtNextStart => (52, "This holds from the next start of the game reader on."),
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

    /// Whether the programs and the service are installed after an install that ended so. What
    /// is missing can be had later, and a person can go on.
    pub const fn is_installed(self) -> bool {
        matches!(
            self,
            Status::Done
                | Status::ReaderNotStarted
                | Status::NotOnSearchPath
                | Status::NoStartEntry
                | Status::NoEntry
        )
    }
}

/// How a step with administrator rights ended: its status, and the number that Windows gave
/// for the call that failed, or the reader for its own end. By that number somebody can help
/// who does not see the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    /// The status.
    pub status: Status,
    /// Windows' number, when one of its calls failed.
    pub windows: Option<u32>,
}

impl Ended {
    /// The first byte of a number that holds Windows' number too. Windows itself ends no
    /// program with such a number: its own begin with 4, 8 or C.
    const WITH_NUMBER: u32 = 0x2A00_0000;

    /// The end after a call of Windows that failed with this number. With 0 none failed: setup
    /// itself did not go on.
    pub const fn after(status: Status, number: u32) -> Ended {
        let windows = match number {
            0 => None,
            number => Some(number),
        };
        Ended { status, windows }
    }

    /// The number that the program ends with: the status alone, or with Windows' number in
    /// the two bytes before it. A longer number of Windows is left out.
    pub fn code(self) -> u32 {
        let status = u32::from(self.status.code());
        match self.windows {
            Some(number) if (1..=0xFFFF).contains(&number) => {
                Ended::WITH_NUMBER | number << 8 | status
            }
            _ => status,
        }
    }

    /// What such a number stands for, when it stands for something.
    pub fn from_code(code: u32) -> Option<Ended> {
        if code & 0xFF00_0000 != Ended::WITH_NUMBER {
            return Status::from_code(code).map(Ended::from);
        }
        let number = code >> 8 & 0xFFFF;
        let status = Status::from_code(code & 0xFF)?;
        (number != 0).then_some(Ended::after(status, number))
    }

    /// The sentence of the status, and Windows' number when there is one.
    pub fn sentence(self) -> String {
        let sentence = self.status.sentence();
        self.windows.map_or_else(
            || sentence.to_string(),
            |number| with_windows_error(sentence, number),
        )
    }
}

impl From<Status> for Ended {
    fn from(status: Status) -> Ended {
        Ended {
            status,
            windows: None,
        }
    }
}

/// Where only the status matters.
impl PartialEq<Status> for Ended {
    fn eq(&self, status: &Status) -> bool {
        self.status == *status
    }
}

#[cfg(test)]
mod tests {
    use super::{Ended, Left, Status};

    /// The whole table, written out: every number with its sentence.
    const TABLE: [(u8, &str); 21] = [
        (0, "Done."),
        (1, "Cancelled: nothing was changed."),
        (2, "The words were not understood."),
        (3, "This step is started by setup itself."),
        (4, "There is no desktop to show a window on."),
        (
            5,
            "CCOmem is installed, but its game reader could not be started.",
        ),
        (
            6,
            "The step with administrator rights began, but it did not come to its end.",
        ),
        (
            7,
            "CCOmem is installed, but its folder could not be added to Windows' search path, \
             which matters only to people who type commands.",
        ),
        (
            8,
            "CCOmem is installed, but its entry in the Start menu could not be made.",
        ),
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
        (15, "The game reader could not be set up in Windows."),
        (16, "The game reader could not be stopped."),
        (
            17,
            "The entry in Windows' list of installed programs could not be written, but the \
             rest is installed.",
        ),
        (18, "Not everything could be removed."),
        (
            19,
            "Whether other programs can read the game through CCOmem could not be changed.",
        ),
        (
            20,
            "Windows could not start the step with administrator rights.",
        ),
        (52, "This holds from the next start of the game reader on."),
    ];

    #[test]
    fn each_status_has_its_number_and_sentence() {
        let table: Vec<(u8, &str)> = Status::ALL
            .iter()
            .map(|status| (status.code(), status.sentence()))
            .collect();

        assert_eq!(table, TABLE);
    }

    /// The numbers are 0 to 8, 10 to 20 and 52, after those of a removal, each once: no gap in
    /// the two runs, and no number with two meanings.
    #[test]
    fn the_table_has_no_gap_and_no_double() {
        let codes: Vec<u8> = Status::ALL.iter().map(|status| status.code()).collect();
        let expected: Vec<u8> = (0..=8).chain(10..=20).chain([52]).collect();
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
                Status::ReaderNotStarted => 5,
                Status::NotToItsEnd => 6,
                Status::NotOnSearchPath => 7,
                Status::NoStartEntry => 8,
                Status::NoFiles => 9,
                Status::ProgramFolder => 10,
                Status::StillRunning => 11,
                Status::BadFile => 12,
                Status::DataFolder => 13,
                Status::ServiceNotRegistered => 14,
                Status::ServiceNotStopped => 15,
                Status::NoEntry => 16,
                Status::NotAllRemoved => 17,
                Status::RawNotSwitched => 18,
                Status::NotStarted => 19,
                Status::RawAtNextStart => 20,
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
        for code in (9..10).chain(53..300).chain([u32::MAX, 256, 0x100 + 2]) {
            assert_eq!(Status::from_code(code), None, "{code}");
            assert_eq!(Ended::from_code(code), None, "{code}");
        }
    }

    /// 0x2A, Windows' number in two bytes, and the status.
    #[test]
    fn windows_number_travels_with_the_status() {
        let ended = Ended::after(Status::ServiceNotRegistered, 1053);
        assert_eq!(ended.code(), 0x2A04_1D0F);
        assert_eq!(ended, Status::ServiceNotRegistered);
        assert_eq!(
            ended.sentence(),
            "The game reader could not be set up in Windows. Windows gave the error number 1053."
        );
        // A reader that ends by itself says why with a number of its own.
        let ended = Ended::after(Status::ReaderNotStarted, 0xF004);
        assert_eq!(ended.code(), 0x2AF0_0405);
        assert_eq!(
            ended.sentence(),
            "CCOmem is installed, but its game reader could not be started. The reader itself \
             gave the number 4."
        );
        for status in Status::ALL {
            let alone = Ended::from(status);
            assert_eq!(alone.code(), u32::from(status.code()));
            assert_eq!(Ended::from_code(alone.code()), Some(alone));
            assert_eq!(alone.sentence(), status.sentence());
            for number in [1, 5, 1066, 0xFFFF] {
                let ended = Ended::after(status, number);
                assert_eq!(Ended::from_code(ended.code()), Some(ended));
                // A program that only looks at the last byte still sees the status.
                assert_eq!(ended.code() & 0xFF, u32::from(status.code()));
            }
            // What has no room, and the number for no failure, are left out.
            for number in [0, 0x1_0000, 0x8007_0005] {
                assert_eq!(Ended::after(status, number).code(), alone.code());
            }
            // Setup itself declined, and Windows gave no number.
            assert_eq!(Ended::after(status, 0), alone);
        }
        // A status that is none, no number of Windows, and the numbers of a program that
        // Windows ended, of which the last bytes could be a status.
        for code in [
            0x2A00_0509,
            0x2A00_000F,
            0x2A00_0000,
            0x2B00_050F,
            0xC000_0005,
            0xC000_0142,
            0x4001_0004,
            0x8000_0003,
        ] {
            assert_eq!(Ended::from_code(code), None, "{code:x}");
        }
    }

    /// After these a person goes on with what the last window of an install offers.
    #[test]
    fn what_is_installed_all_the_same() {
        let installed = Status::ALL
            .into_iter()
            .filter(|status| status.is_installed());
        let codes: Vec<u8> = installed.map(Status::code).collect();
        assert_eq!(codes, [0, 5, 7, 8, 17]);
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
