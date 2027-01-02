//! The reader's data pipe as the app uses it (`docs/LOCAL-API.md` 3): what is
//! asked, and how the answers are read. An answer that is not exactly what
//! that document describes is an error, and nothing of it is used.

use crate::proto;
use ccomem_win_user::{connect, Pipe, PipeError, Trust};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

/// The name of the reader's data pipe.
const PIPE: &str = "ccomem-data";

/// Who must have made that pipe. It does not matter where the reader's file
/// lies, or where this program was started from: only a program with
/// administrator rights, or a part of Windows, can make a pipe that belongs
/// to the administrators.
const TRUST: Trust = Trust::Administrators;

/// The folder of this program inside the machine's program folder, and the
/// reader's file in it.
pub(crate) const FOLDER: &str = "CCOmem";
const READER_FILE: &str = "ccomem-reader.exe";

/// The file of the installed reader, in the machine's program folder. That is
/// the only reader the program ever starts, wherever it was started from
/// itself.
pub fn installed_reader(program_files: &Path) -> PathBuf {
    program_files.join(FOLDER).join(READER_FILE)
}

/// The version of the local API that this program knows.
const API: u64 = 1;

/// Why the reader gave no answer. Fixed words and whole numbers only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderError {
    /// The pipe gave no answer.
    Pipe(PipeError),
    /// The answer is not what the local API describes.
    NotUnderstood,
    /// The reader refused, with this error word.
    Refused(&'static str),
    /// The reader was not asked, for the person did not agree to the notice.
    NotAgreed,
}

impl ReaderError {
    /// The word for the log.
    pub fn word(&self) -> &'static str {
        match self {
            ReaderError::Pipe(PipeError::Away) => "away",
            ReaderError::Pipe(PipeError::Stranger) => "stranger",
            ReaderError::Pipe(_) => "pipe",
            ReaderError::NotUnderstood => "not-understood",
            ReaderError::Refused(word) => word,
            ReaderError::NotAgreed => "not-agreed",
        }
    }
}

impl fmt::Display for ReaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReaderError::Pipe(error) => error.fmt(f),
            ReaderError::NotUnderstood => {
                f.write_str("the reader gave an answer that this program does not understand")
            }
            ReaderError::Refused(word) => write!(f, "the reader refused (\"{word}\")"),
            ReaderError::NotAgreed => {
                f.write_str("it is not asked before you agreed to the notice")
            }
        }
    }
}

impl std::error::Error for ReaderError {}

impl From<PipeError> for ReaderError {
    fn from(error: PipeError) -> ReaderError {
        ReaderError::Pipe(error)
    }
}

/// What the reader says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    /// The serial of the build data it uses.
    pub serial: u64,
    /// Rises whenever the book or the list of game clients changed.
    pub rev: u64,
}

/// One running game client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameClient {
    /// Whether the reader knows the client's game build. It reads nothing
    /// from one that it does not know.
    pub known: bool,
    /// The two numbers that a build is told by, once the reader read them.
    pub image: Option<(u32, u32)>,
    /// The character that is in the world.
    pub character: Option<u64>,
}

/// One character as the reader knows it, in the shape of PROTOCOL 5. What is
/// in its sections is looked at by [`crate::batch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Character {
    pub uid: u64,
    /// The character's name, as text from outside.
    pub name: String,
    pub level: u64,
    /// When it was last read, in Unix seconds.
    pub seen: u64,
    pub sections: BTreeMap<String, Value>,
}

/// Everything the reader knows of the person's characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Book {
    pub rev: u64,
    pub serial: u64,
    /// The characters whose game client runs now.
    pub online: Vec<u64>,
    pub characters: Vec<Character>,
}

/// How it stands with the person's game clients, as the reader counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub seen: u64,
    pub read: u64,
    /// Their build is known, and no character is in the world.
    pub no_character: u64,
    pub unknown_build: u64,
    /// Their memory made no sense at the last look.
    pub unreadable: u64,
    /// They showed one character and got the messages of another.
    pub stopped: u64,
    /// Windows did not let the reader open them.
    pub refused: u64,
    /// Those of the ones it reads that run with administrator rights.
    pub elevated: u64,
    /// How many of them the reader hears: it found where the game keeps the
    /// server's messages. Warehouses and banks come only with those.
    pub listening: u64,
    /// For how many of the ones it reads the server itself named the character
    /// as the client's own.
    pub own_message: u64,
}

/// An open connection to the reader.
pub trait Reader {
    fn info(&mut self) -> Result<Info, ReaderError>;
    /// What the reader counts. `None` when it does not say, or not in a way
    /// that this program knows.
    fn counts(&mut self) -> Result<Option<Counts>, ReaderError> {
        Ok(None)
    }
    fn clients(&mut self) -> Result<Vec<GameClient>, ReaderError>;
    fn book(&mut self) -> Result<Book, ReaderError>;
    /// Has the reader drop a character and keep nothing of it from now on.
    fn skip(&mut self, uid: u64) -> Result<(), ReaderError>;
    /// Has the reader keep a character again.
    fn unskip(&mut self, uid: u64) -> Result<(), ReaderError>;
}

/// Where a connection to the reader comes from.
pub trait Readers {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError>;
}

/// The reader that is installed on this PC.
pub struct InstalledReader;

impl Readers for InstalledReader {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        Ok(Box::new(connect(PIPE, &TRUST)?))
    }
}

/// A reader that a development build asks in the real one's place.
#[cfg(feature = "stand-in")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandInReader {
    /// The name of its data pipe.
    pub pipe: String,
    /// The program that must be at the other end of that pipe.
    pub program: PathBuf,
}

#[cfg(feature = "stand-in")]
impl Readers for StandInReader {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        let trust = Trust::Program(self.program.clone());
        Ok(Box::new(connect(&self.pipe, &trust)?))
    }
}

/// Asks, and gives the bytes of an answer that is JSON.
fn ask(pipe: &mut Pipe, request: &str) -> Result<Vec<u8>, ReaderError> {
    let answer = pipe.ask(request)?;
    match answer.kind {
        b'J' => Ok(answer.bytes),
        _ => Err(ReaderError::NotUnderstood),
    }
}

impl Reader for Pipe {
    fn info(&mut self) -> Result<Info, ReaderError> {
        read_info(&ask(self, "info")?)
    }

    fn counts(&mut self) -> Result<Option<Counts>, ReaderError> {
        Ok(read_counts(&good(&ask(self, "info")?)?))
    }

    fn clients(&mut self) -> Result<Vec<GameClient>, ReaderError> {
        read_clients(&ask(self, "clients")?)
    }

    fn book(&mut self) -> Result<Book, ReaderError> {
        read_book(&ask(self, "book")?)
    }

    fn skip(&mut self, uid: u64) -> Result<(), ReaderError> {
        good(&ask(self, &format!("skip {uid}"))?).map(drop)
    }

    fn unskip(&mut self, uid: u64) -> Result<(), ReaderError> {
        good(&ask(self, &format!("unskip {uid}"))?).map(drop)
    }
}

type Keys = Map<String, Value>;

/// The error words of the local API.
const WORDS: [&str; 7] = [
    "bad-request",
    "unknown-op",
    "not-allowed",
    "gone",
    "unreadable",
    "too-large",
    "busy",
];

/// The keys of an answer that says `"ok": true`.
fn good(bytes: &[u8]) -> Result<Keys, ReaderError> {
    let Ok(Value::Object(keys)) = serde_json::from_slice(bytes) else {
        return Err(ReaderError::NotUnderstood);
    };
    match keys.get("ok") {
        Some(Value::Bool(true)) => Ok(keys),
        Some(Value::Bool(false)) => {
            let word = keys.get("err").and_then(Value::as_str);
            let known = WORDS.into_iter().find(|&known| Some(known) == word);
            Err(ReaderError::Refused(known.unwrap_or("another error")))
        }
        _ => Err(ReaderError::NotUnderstood),
    }
}

/// Reads with `read`, for which `None` means "not understood".
fn read<T>(bytes: &[u8], read: impl FnOnce(&Keys) -> Option<T>) -> Result<T, ReaderError> {
    read(&good(bytes)?).ok_or(ReaderError::NotUnderstood)
}

fn number(keys: &Keys, key: &str) -> Option<u64> {
    proto::whole(keys.get(key)?).ok()
}

fn serial(keys: &Keys) -> Option<u64> {
    number(keys.get("builds")?.as_object()?, "serial")
}

fn read_info(bytes: &[u8]) -> Result<Info, ReaderError> {
    read(bytes, |keys| {
        (number(keys, "api")? == API).then_some(())?;
        Some(Info {
            serial: serial(keys)?,
            rev: number(keys, "rev")?,
        })
    })
}

/// The counts are for a person to see, and nothing is decided by them. So
/// they may be missing.
fn read_counts(keys: &Keys) -> Option<Counts> {
    let counts = keys.get("game_clients")?.as_object()?;
    // The process ids of those clients (LOCAL-API 3).
    let own = counts.get("own_message")?.as_array()?;
    Some(Counts {
        seen: number(counts, "seen")?,
        read: number(counts, "read")?,
        no_character: number(counts, "no_character")?,
        unknown_build: number(counts, "unknown_build")?,
        unreadable: number(counts, "unreadable")?,
        stopped: number(counts, "stopped")?,
        refused: number(counts, "refused")?,
        elevated: number(counts, "elevated")?,
        listening: number(counts, "listening")?,
        own_message: own.len() as u64,
    })
}

fn read_clients(bytes: &[u8]) -> Result<Vec<GameClient>, ReaderError> {
    let client = |value: &Value| {
        let keys = value.as_object()?;
        Some(GameClient {
            known: keys.get("known")?.as_bool()?,
            image: match keys.get("image")? {
                Value::Null => None,
                numbers => Some(read_image(numbers)?),
            },
            character: match keys.get("character")? {
                Value::Null => None,
                uid => Some(proto::whole(uid).ok()?),
            },
        })
    };
    read(bytes, |keys| {
        let clients = keys.get("clients")?.as_array()?;
        clients.iter().map(client).collect()
    })
}

/// Two whole numbers of at most 32 bits.
fn read_image(numbers: &Value) -> Option<(u32, u32)> {
    let number = |one: &Value| u32::try_from(proto::whole(one).ok()?).ok();
    match numbers.as_array()?.as_slice() {
        [stamp, size] => Some((number(stamp)?, number(size)?)),
        _ => None,
    }
}

fn read_book(bytes: &[u8]) -> Result<Book, ReaderError> {
    read(bytes, |keys| {
        let online = keys.get("online")?.as_array()?;
        let characters = keys.get("characters")?.as_array()?;
        let book = Book {
            rev: number(keys, "rev")?,
            serial: serial(keys)?,
            online: online
                .iter()
                .map(|uid| proto::whole(uid).ok())
                .collect::<Option<_>>()?,
            characters: characters
                .iter()
                .map(read_character)
                .collect::<Option<_>>()?,
        };
        // Two characters of one id would be sent under each other's name.
        let ids: BTreeSet<u64> = book.characters.iter().map(|one| one.uid).collect();
        (ids.len() == book.characters.len()).then_some(book)
    })
}

/// A character has these five keys and no other.
fn read_character(value: &Value) -> Option<Character> {
    let keys = value.as_object()?;
    (keys.len() == 5).then_some(())?;
    let sections = keys.get("sections")?.as_object()?;
    Some(Character {
        uid: number(keys, "uid")?,
        name: keys.get("name")?.as_str()?.to_owned(),
        level: number(keys, "level")?,
        seen: number(keys, "seen")?,
        sections: sections.clone().into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ODD: ReaderError = ReaderError::NotUnderstood;

    fn bytes(value: &Value) -> Vec<u8> {
        value.to_string().into_bytes()
    }

    /// Every way to spoil one key of an answer: it is missing, or it holds
    /// one of these values.
    fn spoiled(good: &Value, key: &str, odd: &[Value]) -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        let mut without = good.clone();
        without.as_object_mut().unwrap().remove(key).unwrap();
        all.push(bytes(&without));
        for value in odd {
            let mut with = good.clone();
            with[key] = value.clone();
            all.push(bytes(&with));
        }
        all
    }

    fn no_numbers() -> [Value; 5] {
        [
            json!("1"),
            json!(-1),
            json!(1.5),
            json!(null),
            json!(1u64 << 53),
        ]
    }

    #[test]
    fn other_players_in_a_book_are_left_there() {
        let answer = br#"{"ok": true, "rev": 1, "builds": {"serial": 1}, "online": [],
            "sightings": [{"name": "Charlie", "level": 70}],
            "characters": [{"uid": 1000001, "name": "Alpha", "level": 70, "seen": 5,
                "sections": {}}]}"#;
        let book = read_book(answer).unwrap();
        assert_eq!(book.characters.len(), 1);
        assert!(!format!("{book:?}").contains("Charlie"));
    }

    #[test]
    fn only_the_installed_reader_is_trusted() {
        assert_eq!((PIPE, TRUST), ("ccomem-data", Trust::Administrators));
        for (folder, file) in [
            (r"X:\Programs", r"X:\Programs\CCOmem\ccomem-reader.exe"),
            (r"Y:\Other one\", r"Y:\Other one\CCOmem\ccomem-reader.exe"),
        ] {
            assert_eq!(installed_reader(Path::new(folder)), Path::new(file));
        }
    }

    #[test]
    fn info_is_read_strictly() {
        let good = json!({"ok": true, "api": 1, "program": "0.1.0", "builds": {"serial": 3},
            "raw": false, "rev": 9, "more": "of a later version"});
        let info = Info { serial: 3, rev: 9 };
        assert_eq!(read_info(&bytes(&good)), Ok(info));
        for key in ["api", "rev"] {
            for odd in spoiled(&good, key, &no_numbers()) {
                assert_eq!(read_info(&odd), Err(ODD), "{key}");
            }
        }
        let odd = [json!({}), json!(3), json!({"serial": "3"})];
        for odd in spoiled(&good, "builds", &odd) {
            assert_eq!(read_info(&odd), Err(ODD));
        }
        for odd in spoiled(&good, "ok", &[json!(1), json!("true")]) {
            assert_eq!(read_info(&odd), Err(ODD));
        }
        let mut later = good;
        later["api"] = json!(2);
        assert_eq!(read_info(&bytes(&later)), Err(ODD));
        for odd in [&b""[..], b"[]", b"{", b"\xff", b"null"] {
            assert_eq!(read_info(odd), Err(ODD));
        }
    }

    #[test]
    fn the_counts_may_be_missing() {
        let counts = json!({"seen": 4, "read": 2, "unknown_build": 1, "refused": 1,
            "elevated": 0, "own_message": [4321], "no_character": 5, "stopped": 6,
            "unreadable": 7, "listening": 8});
        let read = |counts: &Value| {
            read_counts(
                json!({"ok": true, "game_clients": counts})
                    .as_object()
                    .unwrap(),
            )
        };
        let expected = Counts {
            seen: 4,
            read: 2,
            no_character: 5,
            unknown_build: 1,
            unreadable: 7,
            stopped: 6,
            refused: 1,
            elevated: 0,
            listening: 8,
            own_message: 1,
        };
        assert_eq!(read(&counts), Some(expected));
        for key in [
            "seen",
            "read",
            "no_character",
            "unknown_build",
            "unreadable",
            "stopped",
            "refused",
            "elevated",
            "listening",
            "own_message",
        ] {
            let mut odd = counts.clone();
            odd[key] = json!("1");
            assert_eq!(read(&odd), None, "{key}");
        }
        assert_eq!(read_counts(&Keys::new()), None);
    }

    #[test]
    fn a_refusal_is_one_of_the_known_words() {
        let no = |word: &str| bytes(&json!({"ok": false, "err": word, "msg": "words"}));
        assert_eq!(read_info(&no("busy")), Err(ReaderError::Refused("busy")));
        let other = Err(ReaderError::Refused("another error"));
        assert_eq!(read_info(&no("\u{1b}[31m")), other);
        assert_eq!(read_info(br#"{"ok": false}"#), other);
    }

    #[test]
    fn clients_are_read_strictly() {
        let one = json!({"pid": 4, "build": "1108", "known": true, "image": null,
            "character": 7});
        let two = json!({"pid": 5, "build": null, "known": false, "image": [8, 4294967295_u32],
            "character": null});
        let all = |clients: Value| read_clients(&bytes(&json!({"ok": true, "clients": clients})));
        let client = |known, image, character| GameClient {
            known,
            image,
            character,
        };
        let expected = vec![
            client(true, None, Some(7)),
            client(false, Some((8, u32::MAX)), None),
        ];
        assert_eq!(all(json!([one.clone(), two])), Ok(expected));
        assert_eq!(all(json!([])), Ok(vec![]));
        for odd in [json!({}), json!([1])] {
            assert_eq!(all(odd), Err(ODD));
        }
        for (key, odd) in [
            ("known", json!(1)),
            ("character", json!("7")),
            ("image", json!("8 9")),
            ("image", json!([8])),
            ("image", json!([8, 9, 10])),
            ("image", json!([8, 4_294_967_296_u64])),
            ("image", json!([8, -9])),
        ] {
            let mut spoiled = one.clone();
            spoiled[key] = odd;
            assert_eq!(all(json!([spoiled.clone()])), Err(ODD), "{spoiled}");
            spoiled.as_object_mut().unwrap().remove(key);
            assert_eq!(all(json!([spoiled])), Err(ODD), "{key}");
        }
    }

    #[test]
    fn the_book_is_read_strictly() {
        let alpha = json!({"uid": 1_000_001, "name": "Alpha", "level": 70, "seen": 5,
            "sections": {"silver": {"ts": 5, "amount": 6}}});
        let book = |characters: Value| {
            json!({"ok": true, "rev": 2, "builds": {"serial": 1}, "online": [1_000_001],
                "characters": characters})
        };
        let good = book(json!([alpha]));
        let read = read_book(&bytes(&good)).unwrap();
        assert_eq!((read.rev, read.serial), (2, 1));
        assert_eq!(read.online, [1_000_001]);
        let character = &read.characters[0];
        assert_eq!(
            (character.uid, character.name.as_str()),
            (1_000_001, "Alpha")
        );
        assert_eq!((character.level, character.seen), (70, 5));
        assert_eq!(character.sections["silver"]["amount"], json!(6));

        assert_eq!(read_book(&bytes(&book(json!([alpha, alpha])))), Err(ODD));
        for key in ["uid", "level", "seen"] {
            for odd in no_numbers() {
                let mut character = alpha.clone();
                character[key] = odd;
                assert_eq!(read_book(&bytes(&book(json!([character])))), Err(ODD));
            }
        }
        for (key, odd) in [
            ("name", json!(5)),
            ("sections", json!([])),
            ("guild", json!("x")),
        ] {
            let mut character = alpha.clone();
            character[key] = odd;
            assert_eq!(read_book(&bytes(&book(json!([character])))), Err(ODD));
        }
        for key in ["rev", "online", "characters", "builds"] {
            for odd in spoiled(&good, key, &[json!("x"), json!([null])]) {
                assert_eq!(read_book(&odd), Err(ODD), "{key}");
            }
        }
    }
}
