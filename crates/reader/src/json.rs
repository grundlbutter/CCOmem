//! Writing JSON.
//!
//! The reader answers in JSON and reads none. A value is built as a [`Json`] and written
//! with `to_string()`, so what is written is always whole and well-formed, whatever text
//! is in it. It is written on one line, with the spaces that `docs/LOCAL-API.md` prints.

use std::fmt::{self, Write};

/// A JSON value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number. Every number the reader gives is a count, an id, a time, an address
    /// or a size, and none of those is below zero.
    Number(u64),
    /// Text.
    Text(String),
    /// Values in a row.
    Array(Vec<Json>),
    /// Names with their values, written in this order. Nothing checks that a name comes
    /// only once.
    Object(Vec<(String, Json)>),
    /// JSON text that is written already. It goes into the answer as it is, so it must be
    /// one whole value.
    Written(String),
}

impl Json {
    /// An object of these names and values, in this order.
    pub fn object<K: Into<String>>(members: impl IntoIterator<Item = (K, Json)>) -> Json {
        Json::Object(
            members
                .into_iter()
                .map(|(name, value)| (name.into(), value))
                .collect(),
        )
    }
}

impl From<bool> for Json {
    fn from(value: bool) -> Json {
        Json::Bool(value)
    }
}

impl From<u32> for Json {
    fn from(value: u32) -> Json {
        Json::Number(u64::from(value))
    }
}

impl From<u64> for Json {
    fn from(value: u64) -> Json {
        Json::Number(value)
    }
}

impl From<&str> for Json {
    fn from(value: &str) -> Json {
        Json::Text(value.to_string())
    }
}

impl From<String> for Json {
    fn from(value: String) -> Json {
        Json::Text(value)
    }
}

/// Nothing is `null`.
impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(value: Option<T>) -> Json {
        value.map_or(Json::Null, Into::into)
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Json::Null => f.write_str("null"),
            Json::Bool(true) => f.write_str("true"),
            Json::Bool(false) => f.write_str("false"),
            Json::Number(number) => write!(f, "{number}"),
            Json::Text(text) => write_text(f, text),
            Json::Written(text) => f.write_str(text),
            Json::Array(values) => {
                f.write_char('[')?;
                for (at, value) in values.iter().enumerate() {
                    if at > 0 {
                        f.write_str(", ")?;
                    }
                    value.fmt(f)?;
                }
                f.write_char(']')
            }
            Json::Object(members) => {
                f.write_char('{')?;
                for (at, (name, value)) in members.iter().enumerate() {
                    if at > 0 {
                        f.write_str(", ")?;
                    }
                    write_text(f, name)?;
                    f.write_str(": ")?;
                    value.fmt(f)?;
                }
                f.write_char('}')
            }
        }
    }
}

/// Writes a text between quotes. A quote and a backslash get a backslash before them.
/// Each control character is written as an escape, because JSON allows none as it is.
/// Everything else is written as it is: characters outside ASCII stay UTF-8.
fn write_text(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_char('"')?;
    for character in text.chars() {
        match character {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            '\u{8}' => f.write_str("\\b")?,
            '\u{c}' => f.write_str("\\f")?,
            control if control < ' ' => write!(f, "\\u{:04x}", u32::from(control))?,
            other => f.write_char(other)?,
        }
    }
    f.write_char('"')
}

/// The word of an error answer: what went wrong, for a program to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorWord {
    /// The request is not what the document says a request is.
    BadRequest,
    /// The first word of the request is no operation.
    UnknownOp,
    /// The caller may not have what they asked for.
    NotAllowed,
    /// The game client is no longer there.
    Gone,
    /// Windows refused the read.
    Unreadable,
    /// A length or a count is above its limit.
    TooLarge,
    /// Every connection of the pipe is in use.
    Busy,
}

impl ErrorWord {
    /// The word as it is written in an answer.
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorWord::BadRequest => "bad-request",
            ErrorWord::UnknownOp => "unknown-op",
            ErrorWord::NotAllowed => "not-allowed",
            ErrorWord::Gone => "gone",
            ErrorWord::Unreadable => "unreadable",
            ErrorWord::TooLarge => "too-large",
            ErrorWord::Busy => "busy",
        }
    }
}

/// The JSON of an error answer: `{"ok": false, "err": "<word>", "msg": "<plain words>"}`.
/// The message is for a person to read. Give it fixed words: never text that came from a
/// pipe or from a process's memory.
pub fn error(word: ErrorWord, msg: &str) -> Json {
    Json::object([
        ("ok", Json::Bool(false)),
        ("err", Json::from(word.as_str())),
        ("msg", Json::from(msg)),
    ])
}
