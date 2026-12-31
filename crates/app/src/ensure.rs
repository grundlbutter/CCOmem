//! Making sure that the reader runs before it is asked (DESIGN 2). A stopped
//! service is started by every command that needs the reader. Where there is
//! no service, only a person who starts the app by hand has Windows ask.

use crate::outside::Outside;
use crate::reader::{Reader, ReaderError};
use ccomem_win_user::{Error, PipeError, ServiceState};
use std::fmt;
use std::time::Duration;

/// How long the reader has to answer after it was started.
const READY: Duration = Duration::from_secs(15);

/// The time between two tries.
const TRY: Duration = Duration::from_millis(250);

/// What is known when the reader is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// Whether its pipe answers.
    pub answers: bool,
    pub service: ServiceState,
    /// Whether its program file is there.
    pub file: bool,
    /// Whether this command may make Windows ask the person.
    pub may_ask: bool,
}

/// What is done then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Nothing,
    StartService,
    /// Windows asks the person for permission to start the reader.
    AskWindows,
    /// The person is told how to start it.
    SayHow,
    /// The service is on its way: it is tried again for a while.
    Wait,
    SayNotInstalled,
}

/// What follows from the facts.
pub fn step(facts: Facts) -> Step {
    match (facts.answers, facts.file, facts.service, facts.may_ask) {
        (true, ..) => Step::Nothing,
        (_, false, ..) => Step::SayNotInstalled,
        (_, _, ServiceState::Stopped, _) => Step::StartService,
        (_, _, ServiceState::NotInstalled, true) => Step::AskWindows,
        (_, _, ServiceState::NotInstalled, false) => Step::SayHow,
        (_, _, ServiceState::Starting | ServiceState::Running | ServiceState::Other, _) => {
            Step::Wait
        }
    }
}

/// Why there is no reader to ask, as a whole sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoReader {
    /// It gave no answer.
    Failed(ReaderError),
    NotRunning,
    NotInstalled,
    /// The person did not let Windows start it.
    Declined,
    /// Windows could not start it.
    NotStarted(Error),
}

impl fmt::Display for NoReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoReader::Failed(error) => write!(f, "The reader could not be asked: {error}."),
            NoReader::NotRunning => {
                f.write_str("The reader is not running. Start it with: ccomem start")
            }
            NoReader::NotInstalled => f.write_str(
                "CCOmem's reader is not installed on this PC. Run ccomem-setup.exe first.",
            ),
            NoReader::Declined => f.write_str("The reader was not started."),
            NoReader::NotStarted(error) => {
                write!(f, "The reader could not be started: {error}.")
            }
        }
    }
}

const AWAY: ReaderError = ReaderError::Pipe(PipeError::Away);

/// Connects to the reader, and starts it first where that is needed and
/// allowed.
pub fn reader(outside: &Outside, may_ask: bool) -> Result<Box<dyn Reader>, NoReader> {
    match outside.readers.connect() {
        Ok(reader) => return Ok(reader),
        Err(AWAY) => {}
        // Something is there and does not serve this program. Starting changes nothing.
        Err(error) => return Err(NoReader::Failed(error)),
    }
    let programs = outside.programs;
    let facts = Facts {
        answers: false,
        service: programs.service(),
        file: programs.reader_there(),
        may_ask,
    };
    match step(facts) {
        Step::Nothing | Step::Wait => {}
        Step::StartService => programs.start_service().map_err(NoReader::NotStarted)?,
        Step::AskWindows => {
            outside
                .console
                .say("Windows will now ask for permission to start the reader.");
            match programs.ask_for_reader() {
                Ok(true) => {}
                Ok(false) => return Err(NoReader::Declined),
                Err(error) => return Err(NoReader::NotStarted(error)),
            }
        }
        Step::SayHow => return Err(NoReader::NotRunning),
        Step::SayNotInstalled => return Err(NoReader::NotInstalled),
    }
    let started = outside.clock.running();
    loop {
        match outside.readers.connect() {
            Err(AWAY) => {}
            answer => return answer.map_err(NoReader::Failed),
        }
        let gone = outside.clock.running().saturating_sub(started);
        if gone >= READY || outside.stop.asked() {
            return Err(NoReader::Failed(AWAY));
        }
        outside.clock.wait(TRY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fact_has_its_step() {
        use ServiceState::*;
        for service in [NotInstalled, Stopped, Starting, Running, Other] {
            for bits in 0..8 {
                let [answers, file, may_ask] = [1, 2, 4].map(|bit| bits & bit != 0);
                let expected = if answers {
                    Step::Nothing
                } else if !file {
                    Step::SayNotInstalled
                } else {
                    match (service, may_ask) {
                        (Stopped, _) => Step::StartService,
                        (NotInstalled, true) => Step::AskWindows,
                        (NotInstalled, false) => Step::SayHow,
                        _ => Step::Wait,
                    }
                };
                let facts = Facts {
                    answers,
                    service,
                    file,
                    may_ask,
                };
                assert_eq!(step(facts), expected, "{facts:?}");
                // Only this one makes Windows ask, and never against the last fact.
                assert!(expected != Step::AskWindows || may_ask);
            }
        }
    }

    #[test]
    fn each_reason_is_a_sentence() {
        let refused = Error::Windows {
            call: "StartServiceW",
            code: 5,
        };
        for (why, text) in [
            (
                NoReader::Failed(AWAY),
                "The reader could not be asked: the reader does not run.",
            ),
            (
                NoReader::NotRunning,
                "The reader is not running. Start it with: ccomem start",
            ),
            (
                NoReader::NotInstalled,
                "CCOmem's reader is not installed on this PC. Run ccomem-setup.exe first.",
            ),
            (NoReader::Declined, "The reader was not started."),
            (
                NoReader::NotStarted(refused),
                "The reader could not be started: StartServiceW failed with code 0x00000005.",
            ),
        ] {
            assert_eq!(why.to_string(), text);
        }
    }
}
