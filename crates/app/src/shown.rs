//! What the window knows: how everything stands, as plain data. The loop that reads and sends
//! tells [`Facts`] after each look. [`crate::supervisor`] adds what this PC keeps and gives the
//! whole as [`Shown`] to the pages, which make their sentences of it.
//!
//! All of it can be copied to another thread. None of it is a key, a part of a key or anything
//! that opens something, so whatever a page makes of it may stand on the screen. What may be
//! written down is less: names of characters, of the account and of addresses are in no log and
//! in no report.
//!
//! Times are Unix seconds, and `None` means that nobody knows, or that there is nothing yet.

use crate::home_assistant::Tried;
use crate::overview::Starts;
use crate::reader::Counts;
use crate::send::End;
use crate::state::{Choice, StateError};
use ccomem_win_user::SignIn;

/// What the loop knows after a look at the game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub reader: GameReader,
    /// How the reader counts the game's windows. `None` until it is sure: a reader that began to
    /// look a moment ago has not seen them yet.
    pub game: Option<Counts>,
    /// The characters in the reader's book, in the order in which this program saw them first.
    pub characters: Vec<Seen>,
    /// The ids of the characters that are in the world now. It may name one that is not in the
    /// book: the reader keeps nothing of a character that the site keeps away.
    pub in_world: Vec<u64>,
    pub upload: Upload,
    /// What came of the last message to Home Assistant.
    pub tried: Option<Tried>,
    /// The newest version of this program, as the site named it, when it is newer than this one.
    /// Digits and dots, at most 20.
    pub newest: Option<String>,
    /// Whether the site knows newer data of the game's versions than the reader has. Then a
    /// newer program may know a game that this one does not.
    pub newer_builds: bool,
    /// Why nothing goes to the site with the link any more, as far as the loop came to it.
    pub link_ended: Option<LinkEnd>,
    /// A file of this program that the loop could not use. Nothing is sent then.
    pub trouble: Option<StateError>,
}

/// How it stands with the game reader.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GameReader {
    /// It is not asked: the notice is not agreed, or there is nobody to send to.
    #[default]
    NotAsked,
    /// It was asked a moment ago, or is starting.
    Looking,
    /// It answers.
    Running,
    /// Its program file is not there.
    Missing,
    /// It does not run.
    NotRunning,
    /// It was started, and does not run all the same.
    DoesNotStart,
    /// Another program answers in its place. Nothing is asked of that one.
    AnotherProgram,
    /// It runs, and its answer could not be used.
    NoAnswer,
}

/// A character as the reader knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub uid: u64,
    /// Its name as [`crate::proto::shown`] gives it. It stands only where a text is drawn as it
    /// is: in no button, no box, no menu, no title and no message of Windows.
    pub name: String,
    pub level: u64,
    /// When it was last read. While it is in the world, it is read all the time, and this may be
    /// older: nobody is woken for a second that went by.
    pub time: u64,
    /// Whether anything of its warehouses is known.
    pub warehouses: bool,
    /// Whether anything of its banks is known.
    pub banks: bool,
}

impl Seen {
    /// Whether nothing but the time differs.
    pub(crate) fn same_but_for_time(&self, other: &Seen) -> bool {
        let time = other.time;
        Seen {
            time,
            ..self.clone()
        } == *other
    }
}

/// How it stands with sending to the site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Upload {
    /// When something was last sent, or tried. `None` with a link that sent nothing yet.
    pub time: Option<u64>,
    /// What came of it.
    pub came: Came,
    /// How many characters were in it.
    pub characters: usize,
    /// Before this moment nothing is sent again. `None` when nothing holds it back. It stays
    /// when it has gone by.
    pub next: Option<u64>,
    /// Whether an upload was taken with this link.
    pub taken_before: bool,
    /// When the site last took one with this link.
    pub taken: Option<u64>,
    /// The latest time in what was read that is still to come by this PC's clock, by more than
    /// the five minutes that the site takes. The clock was ahead when that was read, and the
    /// site takes it only later.
    pub later: Option<u64>,
}

/// What came of the last upload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Came {
    /// There was none yet.
    #[default]
    NoneYet,
    /// The site has it.
    Taken,
    /// The site did not answer.
    NoAnswer {
        /// It was reached, and no secure connection came about. A wrong clock does that too.
        not_secure: bool,
    },
    /// The site gave an answer that this program does not understand.
    NotUnderstood,
    /// The site asked to wait.
    Wait,
    /// The site could not use it. It is not sent again as it is.
    NotUsable,
    /// What was read cannot be sent: it is not as it must be. Nothing left this PC.
    NotFit,
    /// The clock of this PC is wrong.
    Clock,
    /// The site ended the link, or takes nothing from this version: see [`Linked::ended`].
    Ended,
}

/// Why nothing goes to the site with this link any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkEnd {
    /// It was ended on the site.
    OnTheSite,
    /// It was never finished.
    NotConfirmed,
    /// The numbers of this PC and of the site do not fit together.
    OutOfStep,
    /// Its key is not on this PC any more, or cannot be used.
    KeyGone,
    /// The site takes nothing from this version of the program. The link itself stands.
    TooOld,
}

impl LinkEnd {
    /// The same for an end that the loop came to. `None` for those that end no link.
    pub fn of(end: End) -> Option<LinkEnd> {
        match end {
            End::Unlinked => Some(LinkEnd::OnTheSite),
            End::NotConfirmed => Some(LinkEnd::NotConfirmed),
            End::OutOfStep => Some(LinkEnd::OutOfStep),
            End::TooOld => Some(LinkEnd::TooOld),
            End::NotAgreed | End::LinkGone | End::NobodyLeft => None,
        }
    }
}

/// How everything stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    /// When this was put together.
    pub now: u64,
    pub life: Life,
    /// A file of this program that cannot be used. Nothing is sent then, and the rest may be as
    /// it was before.
    pub trouble: Option<StateError>,
    /// Whether the files could be read since the program started.
    pub read: bool,
    /// The host of the site in use, such as `cco.ccoverwatch.com`.
    pub site: String,
    /// Whether the person agreed to the notice for this site. Before that nothing below is
    /// known, for nobody was asked.
    pub agreed: bool,
    /// The person's choice about Known Players.
    pub share: bool,
    /// What the site is to call this PC when it is linked the next time.
    pub label: String,
    pub link: Option<Linked>,
    /// Every character that is known here, in the order in which this program saw them first.
    /// One that is found later comes later.
    pub characters: Vec<Character>,
    pub home_assistant: HomeAssistant,
    /// Whether the program starts when the person signs in. `None` when Windows did not say.
    pub sign_in: Option<SignIn>,
    /// How the game reader starts. `None` when nobody asked yet.
    pub reader_starts: Option<Starts>,
    /// Whether the person let other programs of this PC read the game through the reader.
    /// `None` when Windows did not say.
    pub others_read: Option<bool>,
    /// Whether the person wants to be told of a new character.
    pub tell_of_new: bool,
    /// Whether the person was told that the program goes on when its window is closed.
    pub told_of_closing: bool,
    /// What the loop said last. What it says of characters is in `characters` too.
    pub facts: Facts,
    /// What happened, the newest first.
    pub log: Vec<Entry>,
}

impl Shown {
    /// Whether nothing is known of the link, the notice and the choices, for no file could be
    /// read since the program started. What it has in their place says nothing then.
    pub fn nothing_read(&self) -> bool {
        self.trouble.is_some() && !self.read
    }
}

/// How the program itself stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Life {
    /// It started a moment ago, and the first look is not over.
    #[default]
    Starting,
    /// It works.
    Going,
    /// Another CCOmem of this person runs in a console window, and does the work.
    InConsole,
}

/// The link of this PC.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Linked {
    /// The name of the link's key, which is made of its public half. It tells one link from
    /// another: an answer that belongs to this link brings it along. It is not shown.
    pub key_id: String,
    /// The account, as [`crate::proto::shown`] gives it.
    pub account: String,
    /// The name of the site, in the same way.
    pub site_name: String,
    /// Where uploads go, as [`crate::address::Door::host_line`] says it.
    pub goes_to: String,
    /// When it was made. `None` for a link of version 0.1.
    pub since: Option<u64>,
    /// Whether a character that is seen for the first time is sent without a question.
    pub send_new: bool,
    /// Why nothing goes there any more.
    pub ended: Option<LinkEnd>,
}

/// A character as the pages show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Character {
    pub uid: u64,
    /// What the reader knows of it. `None` for one that is kept away, and for one that the
    /// person answered about and the reader does not know now.
    pub seen: Option<Seen>,
    pub in_world: bool,
    /// What becomes of it. Without a link nobody is asked, and it is [`Choice::NotAsked`]. One
    /// that the site kept away from an earlier link is [`Choice::Skipped`].
    pub choice: Choice,
    /// When it was last in an upload that the site took.
    pub sent: Option<u64>,
}

/// How it stands with the person's own Home Assistant. What came of the last message is in
/// [`Facts::tried`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum HomeAssistant {
    #[default]
    Off,
    On {
        /// The address, without the key.
        address: String,
        /// Whether what goes there is encrypted.
        encrypted: bool,
    },
    /// It is set up, and its key could not be read, so nothing goes there.
    KeyNotRead,
}

/// Something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub time: u64,
    /// A sentence for the person. It may hold the name of a character, so it is only ever shown:
    /// a report is made of the lines of the log file and not of this.
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The threads hand it to each other, and a page compares it with what it showed.
    #[test]
    fn it_goes_to_any_thread() {
        fn plain<T: Send + Sync + Clone + PartialEq + 'static>() {}
        plain::<Facts>();
        plain::<Shown>();
    }

    /// Before anybody looked, nothing is said to be there or to be allowed.
    #[test]
    fn nothing_is_known_at_first() {
        let shown = Shown::default();
        assert_eq!(shown.life, Life::Starting);
        assert!(!shown.agreed && !shown.share);
        assert_eq!((shown.link, shown.sign_in), (None, None));
        assert_eq!(shown.home_assistant, HomeAssistant::Off);
        assert_eq!(shown.facts.reader, GameReader::NotAsked);
        assert_eq!(shown.facts.upload.came, Came::NoneYet);
    }

    #[test]
    fn what_ends_a_link() {
        for (end, said) in [
            (End::Unlinked, Some(LinkEnd::OnTheSite)),
            (End::NotConfirmed, Some(LinkEnd::NotConfirmed)),
            (End::OutOfStep, Some(LinkEnd::OutOfStep)),
            (End::TooOld, Some(LinkEnd::TooOld)),
            (End::NotAgreed, None),
            (End::LinkGone, None),
            (End::NobodyLeft, None),
        ] {
            assert_eq!(LinkEnd::of(end), said);
        }
    }
}
