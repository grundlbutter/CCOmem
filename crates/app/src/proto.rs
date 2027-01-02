//! The rules of `docs/PROTOCOL.md` that need no Windows call: how binary
//! values are written as text, what exactly is signed, how the link address
//! is built, and how an answer of the upload door is read.
//!
//! Nothing here hashes, signs or sends. Where a rule needs a hash, the caller
//! works it out and passes it in.

use serde_json::{json, Map, Value};
use std::fmt;

/// The largest whole number the protocol allows: 2^53 - 1.
pub const MAX_WHOLE: u64 = (1 << 53) - 1;

/// The 32 characters of Crockford's base32. I, L, O and U are not among them.
const CROCKFORD: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The base64url character for six bits.
fn b64u_char(six: u32) -> char {
    let six = (six & 0x3f) as u8;
    char::from(match six {
        0..=25 => b'A' + six,
        26..=51 => b'a' + (six - 26),
        52..=61 => b'0' + (six - 52),
        62 => b'-',
        _ => b'_',
    })
}

/// The six bits that a base64url character stands for.
fn b64u_bits(character: u8) -> Option<u32> {
    let six = match character {
        b'A'..=b'Z' => character - b'A',
        b'a'..=b'z' => character - b'a' + 26,
        b'0'..=b'9' => character - b'0' + 52,
        b'-' => 62,
        b'_' => 63,
        _ => return None,
    };
    Some(u32::from(six))
}

/// Writes bytes as base64url without padding, the form of every binary value
/// in the protocol.
pub fn b64u_encode(data: &[u8]) -> String {
    let mut text = String::with_capacity(data.len().div_ceil(3) * 4);
    for group in data.chunks(3) {
        // Up to three bytes, moved to the top of 24 bits.
        let bits = group
            .iter()
            .fold(0, |bits, &byte| bits << 8 | u32::from(byte));
        let bits = bits << (8 * (3 - group.len()));
        // One byte makes two characters, two make three, three make four.
        for place in 0..=group.len() {
            text.push(b64u_char(bits >> (18 - 6 * place)));
        }
    }
    text
}

/// Reads base64url without padding. `None` for padding, for any character
/// outside the alphabet, for a length that no value has, and for a last
/// character with bits that no value sets: every value has one text only.
pub fn b64u_decode(text: &str) -> Option<Vec<u8>> {
    let mut data = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for group in text.as_bytes().chunks(4) {
        // Four characters make three bytes, three make two, two make one.
        let bytes = group.len().checked_sub(1).filter(|&bytes| bytes > 0)?;
        let mut bits = 0;
        for &character in group {
            bits = bits << 6 | b64u_bits(character)?;
        }
        let spare = 6 * group.len() - 8 * bytes;
        if bits & ((1 << spare) - 1) != 0 {
            return None;
        }
        bits >>= spare;
        for place in (0..bytes).rev() {
            data.push((bits >> (8 * place)) as u8);
        }
    }
    Some(data)
}

/// The leading bits of `data` in Crockford's base32, five bits a character,
/// at most `chars` characters. Data that ends early gives fewer characters,
/// and bits that the data does not have count as zero.
pub fn crockford(data: &[u8], chars: usize) -> String {
    let mut bits = data
        .iter()
        .flat_map(|&byte| (0..8).rev().map(move |place| byte >> place & 1))
        .peekable();
    let mut text = String::new();
    while text.len() < chars && bits.peek().is_some() {
        let five = (0..5).fold(0, |five, _| five << 1 | bits.next().unwrap_or(0));
        text.extend(CROCKFORD.chars().nth(usize::from(five)));
    }
    text
}

/// The name the service knows a PC by (PROTOCOL 2): base64url of the SHA-256
/// hash of its public key, 43 characters.
pub fn key_id(public_key_hash: &[u8; 32]) -> String {
    b64u_encode(public_key_hash)
}

/// The text whose SHA-256 hash gives the check code of a link (PROTOCOL 3.2).
/// `state` is the text that also goes into the link address.
pub fn check_text(key_id: &str, state: &str) -> String {
    format!("ccomem-check\n{key_id}\n{state}")
}

/// The check code that the program and the page both show (PROTOCOL 3.2):
/// six characters, from the SHA-256 hash of [`check_text`].
pub fn check_code(check_text_hash: &[u8; 32]) -> String {
    crockford(check_text_hash, 6)
}

/// A link code as a person typed or pasted it, in its one normal form: 16
/// characters of Crockford's base32. Spaces and dashes are dropped, small
/// letters count as capitals, O is read as 0, and I and L as 1. `None` for
/// anything that is not a code after that.
pub fn code_normal(text: &str) -> Option<String> {
    let mut code = String::with_capacity(16);
    for character in text.chars() {
        let character = match character.to_ascii_uppercase() {
            '-' => continue,
            space if space.is_whitespace() => continue,
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        if code.len() == 16 || !CROCKFORD.contains(character) {
            return None;
        }
        code.push(character);
    }
    (code.len() == 16).then_some(code)
}

/// The text that a request's signature is made over (PROTOCOL 4): eight
/// lines, each ended by one line feed. `host` is what [`upload_host`] gives
/// and `body_hash` is base64url of the SHA-256 hash of the body. No value may
/// hold a line feed; none of the program's own values does.
pub fn signed_text(
    method: &str,
    host: &str,
    path: &str,
    key_id: &str,
    time: u64,
    number: u64,
    body_hash: &str,
) -> String {
    format!("ccomem-1\n{method}\n{host}\n{path}\n{key_id}\n{time}\n{number}\n{body_hash}\n")
}

/// The host line of the signed text, from the address of the upload door:
/// the host in lower case, with `:port` only when the port is not 443.
///
/// `None` for an address the protocol does not allow (PROTOCOL 1): one that
/// is not `https://`, or that holds anything after the host and port.
pub fn upload_host(address: &str) -> Option<String> {
    let rest = address.strip_prefix("https://")?;
    let (name, port) = match rest.split_once(':') {
        Some((name, port)) => (name, port_number(port)?),
        None => (rest, 443),
    };
    let name = host_name(name)?;
    Some(if port == 443 {
        name
    } else {
        format!("{name}:{port}")
    })
}

/// A host name in lower case: labels of letters, digits and dashes with dots
/// between them, as a DNS name or an IPv4 address is written. Everything
/// else is refused, and with it every way to write a path, a query, a user
/// part or an address in brackets.
pub(crate) fn host_name(text: &str) -> Option<String> {
    let label_fits = |label: &str| {
        let plain = label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        let edges = !label.starts_with('-') && !label.ends_with('-');
        (1..=63).contains(&label.len()) && plain && edges
    };
    (text.len() <= 253 && text.split('.').all(label_fits)).then(|| text.to_ascii_lowercase())
}

/// A port as an address may hold it: 1 to 65535, in digits without a
/// leading zero.
pub(crate) fn port_number(text: &str) -> Option<u16> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits || text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

/// The number of the next request (PROTOCOL 4): the larger of "last number
/// + 1" and the clock in milliseconds, so that it only ever rises.
pub fn next_number(last: u64, clock_ms: u64) -> u64 {
    last.saturating_add(1).max(clock_ms)
}

/// Whether a character may be shown as it is: no control character, no mark
/// that is invisible or turns the direction of writing, and none that has no
/// agreed look.
pub(crate) fn printable(character: char) -> bool {
    let hidden = matches!(
        u32::from(character),
        0xad | 0x34f
            | 0x61c
            | 0x115f..=0x1160
            | 0x17b4..=0x17b5
            | 0x180b..=0x180f
            | 0x200b..=0x200f
            | 0x202a..=0x202e
            | 0x2060..=0x206f
            | 0x3164
            | 0xe000..=0xf8ff
            | 0xfe00..=0xfe0f
            | 0xfeff
            | 0xffa0
            | 0xfff0..=0xffff
            | 0xe0000..=0x10ffff
    );
    !character.is_control() && !hidden
}

/// A text with only its printable characters, and one plain space wherever
/// it had white space between two of them.
fn clean(text: &str) -> String {
    let mut cleaned = String::new();
    for word in text.split_whitespace() {
        let before = cleaned.len();
        cleaned.extend(word.chars().filter(|&character| printable(character)));
        if before > 0 && cleaned.len() > before {
            cleaned.insert(before, ' ');
        }
    }
    cleaned
}

/// The name of an account or of a site as it may be shown: printable
/// characters only, at most 64 of them. No other text of an answer is ever
/// shown.
pub fn shown(name: &str) -> String {
    let name: String = clean(name).chars().take(64).collect();
    match name.trim_end() {
        "" => String::from("(no name)"),
        name => name.to_owned(),
    }
}

/// The label a PC has while the person gave it none. It is never the
/// computer's own name.
pub const USUAL_LABEL: &str = "My PC";

/// A label as the protocol takes it: 1 to 32 characters, none of them a
/// control character.
pub fn label_clean(label: &str) -> String {
    match label_cut(&clean(label)).trim_end() {
        "" => USUAL_LABEL.to_owned(),
        label => label.to_owned(),
    }
}

/// A label of a PC, cut to the 32 characters the protocol allows.
///
/// Characters are counted the way a browser page counts them: one from
/// outside Unicode's basic plane, as most emoji are, counts as two. A label
/// that is short enough by this count is short enough by any other count of
/// characters.
pub fn label_cut(label: &str) -> &str {
    let mut count = 0;
    for (start, character) in label.char_indices() {
        count += character.len_utf16();
        if count > 32 {
            return label.get(..start).unwrap_or(label);
        }
    }
    label
}

/// Writes a value for the link address: letters, digits and `-._~` stay as
/// they are, and every other byte of the text becomes `%` and two hex digits.
fn percent(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            text.push(char::from(byte));
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
}

/// The address the person's browser is opened at to link this PC
/// (PROTOCOL 3.2). Everything after `#` stays in the browser.
///
/// `site` is the program's one setting, an `https://` address with no slash
/// at its end. The label is cut by [`label_cut`]. Every other value is
/// percent-encoded; the program's own values are base64url, which that
/// leaves as it is.
pub fn link_address(
    site: &str,
    key_id: &str,
    state: &str,
    port: u16,
    path: &str,
    label: &str,
) -> String {
    let (key_id, state, path) = (percent(key_id), percent(state), percent(path));
    let name = percent(label_cut(label));
    format!("{site}/link#v=1&key={key_id}&state={state}&port={port}&path={path}&name={name}")
}

/// The address of the way back (PROTOCOL 3.8), where the browser shows the
/// site that it belongs to the person at this PC. `site` is written as for
/// [`link_address`].
pub fn back_address(site: &str, key_id: &str, back: &str) -> String {
    let (key_id, back) = (percent(key_id), percent(back));
    format!("{site}/link/back#v=1&key={key_id}&back={back}")
}

/// The body of `POST /v1/link` (PROTOCOL 3.7). `back_hash` is the SHA-256
/// hash of the 16 bytes that the way back will carry.
pub fn link_body(
    code: &str,
    public_key: &[u8; 65],
    label: &str,
    program: &str,
    back_hash: &[u8; 32],
) -> Vec<u8> {
    json!({
        "format": 1,
        "code": code,
        "public_key": b64u_encode(public_key),
        "name": label,
        "program": program,
        "back": b64u_encode(back_hash),
    })
    .to_string()
    .into_bytes()
}

/// The numbers of a dotted version such as `0.1.0`. `None` for a text that
/// is not whole numbers with single dots between them.
fn version_parts(text: &str) -> Option<Vec<u64>> {
    let part = |part: &str| {
        let digits = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        part.parse::<u64>().ok().filter(|_| digits)
    };
    text.split('.').map(part).collect()
}

/// Whether the version `mine` is older than the version `min`. Versions are
/// whole numbers with dots between them, and a part that is missing counts
/// as 0: `0.1` is `0.1.0`.
///
/// Also `true` when one of the two is not such a version: the program then
/// cannot show that it is new enough.
pub fn version_below(mine: &str, min: &str) -> bool {
    let (Some(mine), Some(min)) = (version_parts(mine), version_parts(min)) else {
        return true;
    };
    let part = |version: &[u64], place: usize| version.get(place).copied().unwrap_or(0);
    let first_difference = (0..mine.len().max(min.len()))
        .map(|place| (part(&mine, place), part(&min, place)))
        .find(|(mine, min)| mine != min);
    first_difference.is_some_and(|(mine, min)| mine < min)
}

/// An answer that is not what PROTOCOL 6 describes: not JSON, a key that is
/// missing or of the wrong kind, a number that is not a whole number up to
/// 2^53 - 1, or a refusal that is not in the protocol's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotUnderstood;

impl fmt::Display for NotUnderstood {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the answer was not understood")
    }
}

impl std::error::Error for NotUnderstood {}

/// What a body holds when it is one JSON object, as every answer is.
type Keys = Map<String, Value>;

/// The most bytes of an answer that are read (PROTOCOL 6).
const ANSWER_MOST: usize = 64 * 1024;

/// Reads a body as one JSON object.
fn keys(body: &[u8]) -> Result<Keys, NotUnderstood> {
    if body.len() > ANSWER_MOST {
        return Err(NotUnderstood);
    }
    match serde_json::from_slice(body) {
        Ok(Value::Object(keys)) => Ok(keys),
        _ => Err(NotUnderstood),
    }
}

/// The value under `key`, which must be `true` or `false`.
fn flag(keys: &Keys, key: &str) -> Result<bool, NotUnderstood> {
    keys.get(key).and_then(Value::as_bool).ok_or(NotUnderstood)
}

/// A whole number from 0 to 2^53 - 1, written without a fraction or an exponent.
pub(crate) fn whole(value: &Value) -> Result<u64, NotUnderstood> {
    value
        .as_u64()
        .filter(|&number| number <= MAX_WHOLE)
        .ok_or(NotUnderstood)
}

/// The value under `key`, which must be a whole number.
fn number(keys: &Keys, key: &str) -> Result<u64, NotUnderstood> {
    whole(keys.get(key).ok_or(NotUnderstood)?)
}

/// The value under `key`, which must be a text.
fn text<'a>(keys: &'a Keys, key: &str) -> Result<&'a str, NotUnderstood> {
    keys.get(key).and_then(Value::as_str).ok_or(NotUnderstood)
}

/// The value under `key`, which must be an object with keys of its own.
fn part<'a>(keys: &'a Keys, key: &str) -> Result<&'a Keys, NotUnderstood> {
    keys.get(key)
        .and_then(Value::as_object)
        .ok_or(NotUnderstood)
}

/// The value under `key`, which must be a dotted version. So a version from
/// an answer is digits and dots only, and safe to show.
fn version(keys: &Keys, key: &str) -> Result<String, NotUnderstood> {
    let version = text(keys, key)?;
    version_parts(version)
        .map(|_| version.to_owned())
        .ok_or(NotUnderstood)
}

/// What a site says of itself (PROTOCOL 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    /// What the site calls itself. Text from outside: [`shown`] makes it fit
    /// to be shown.
    pub name: String,
    /// Where uploads go. It is only a text here, and
    /// [`crate::address::upload_address`] decides whether it is allowed.
    pub upload: String,
}

/// Reads the body of `<site>/.well-known/ccomem.json`.
pub fn discovery(body: &[u8]) -> Result<Discovery, NotUnderstood> {
    let answer = keys(body)?;
    if number(&answer, "format")? != 1 {
        return Err(NotUnderstood);
    }
    Ok(Discovery {
        name: text(&answer, "name")?.to_owned(),
        upload: text(&answer, "upload")?.to_owned(),
    })
}

/// Reads the body of a good answer to `POST /v1/link`: the name of the
/// account, as text from outside.
pub fn waiting_account(body: &[u8]) -> Result<String, NotUnderstood> {
    let answer = keys(body)?;
    if !flag(&answer, "ok")? || text(&answer, "state")? != "waiting" {
        return Err(NotUnderstood);
    }
    Ok(text(&answer, "account")?.to_owned())
}

/// Whether a body says `"ok": true`, which is all that the answers to `undo`
/// and `unlink` say.
pub fn done(body: &[u8]) -> bool {
    keys(body).and_then(|answer| flag(&answer, "ok")) == Ok(true)
}

/// The most characters that one answer may tell the program to skip.
const SKIP_MOST: usize = 64;

/// The most characters of a `resend` token.
const RESEND_MOST: usize = 64;

/// The standing instructions of a good answer (PROTOCOL 6). Every one of
/// them can only make the program send less.
///
/// An answer whose `skip` or `resend` is beyond the protocol's sizes is not
/// understood as a whole, so nothing of it is ever used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    /// `false`: this PC is no longer linked, and the program stops sending.
    pub linked: bool,
    /// Seconds to wait between batches. Never below 60, whatever the answer said.
    pub interval: u64,
    /// Ids of characters that must not be sent again, at most 64. They are
    /// checked against nothing else here: the door may name only characters
    /// of the batch it answers. `Sender::send` drops every other id, and
    /// linking, which sends no batch, drops them all.
    pub skip: Vec<u64>,
    /// Whether the account allows sightings of other players at all.
    pub players: bool,
    /// When this differs from the token seen last, the next batch is a full
    /// one. At most 64 characters of base64url. It is there to be compared
    /// and kept, never to be shown or logged.
    pub resend: String,
    /// The oldest version of the program that the service still takes.
    /// Digits and dots only, but of any length.
    pub program_min: String,
    /// The newest version of the program that there is. Digits and dots
    /// only, so it is safe to show, but of any length: the code that shows
    /// it must cut it.
    pub program_latest: String,
    /// The serial of the newest build-data file.
    pub builds_serial: u64,
}

/// Whether a text may be a `resend` token.
pub(crate) fn token_fits(token: &str) -> bool {
    token.len() <= RESEND_MOST && token.bytes().all(|byte| b64u_bits(byte).is_some())
}

/// Reads the body of a good answer to `confirm` or `batch`.
pub fn standing(body: &[u8]) -> Result<Standing, NotUnderstood> {
    let answer = keys(body)?;
    if !flag(&answer, "ok")? {
        return Err(NotUnderstood);
    }
    let skip = answer
        .get("skip")
        .and_then(Value::as_array)
        .ok_or(NotUnderstood)?;
    let resend = text(&answer, "resend")?;
    if skip.len() > SKIP_MOST || !token_fits(resend) {
        return Err(NotUnderstood);
    }
    let program = part(&answer, "program")?;
    Ok(Standing {
        linked: flag(&answer, "linked")?,
        interval: number(&answer, "interval")?.max(60),
        skip: skip.iter().map(whole).collect::<Result<_, _>>()?,
        players: flag(&answer, "players")?,
        resend: resend.to_owned(),
        program_min: version(program, "min")?,
        program_latest: version(program, "latest")?,
        builds_serial: number(part(&answer, "builds")?, "serial")?,
    })
}

/// A refusal of the upload door: one row of the table in PROTOCOL 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// 400 `bad-request`: the door could not take the body, and names the key
    /// it stopped at.
    BadRequest {
        /// The key's name, when it is one that the protocol defines, and
        /// `(another field)` for any other text. So it is always one of the
        /// program's own words, and may go into the log.
        field: &'static str,
    },
    /// 400 `time`: a time in the batch is later than the door's clock allows.
    /// This PC's clock is ahead.
    Time,
    /// 401 `clock`: the request's time is too far from the door's clock.
    Clock {
        /// The door's clock, in Unix seconds.
        now: u64,
    },
    /// 401 `signature`: the signature does not fit.
    Signature,
    /// 401 `unknown-key`: the door does not know this PC's key.
    UnknownKey,
    /// 403 `not-confirmed`: the link was not confirmed yet.
    NotConfirmed,
    /// 403 `not-seen`: the browser has not come back yet, signed in to the
    /// account that approved the link.
    NotSeen,
    /// 409 `number`: the request's number is not above the last one.
    Number,
    /// 413 `too-large`: the body is over the limit.
    TooLarge,
    /// 429 `slow-down`: too many requests.
    SlowDown {
        /// Seconds to wait before the next request.
        retry_after: u64,
    },
    /// 503 `try-later`: the door cannot answer now.
    TryLater,
}

impl Refusal {
    /// The HTTP status this refusal comes with.
    pub fn status(&self) -> u16 {
        match self {
            Refusal::BadRequest { .. } | Refusal::Time => 400,
            Refusal::Clock { .. } | Refusal::Signature | Refusal::UnknownKey => 401,
            Refusal::NotConfirmed | Refusal::NotSeen => 403,
            Refusal::Number => 409,
            Refusal::TooLarge => 413,
            Refusal::SlowDown { .. } => 429,
            Refusal::TryLater => 503,
        }
    }

    /// The error word of this refusal, as the protocol spells it.
    pub fn word(&self) -> &'static str {
        match self {
            Refusal::BadRequest { .. } => "bad-request",
            Refusal::Time => "time",
            Refusal::Clock { .. } => "clock",
            Refusal::Signature => "signature",
            Refusal::UnknownKey => "unknown-key",
            Refusal::NotConfirmed => "not-confirmed",
            Refusal::NotSeen => "not-seen",
            Refusal::Number => "number",
            Refusal::TooLarge => "too-large",
            Refusal::SlowDown { .. } => "slow-down",
            Refusal::TryLater => "try-later",
        }
    }
}

/// Every name of a key in a body that the protocol lets the program send.
const FIELDS: [&str; 45] = [
    "format",
    "code",
    "public_key",
    "name",
    "program",
    "back",
    "made",
    "builds",
    "serial",
    "full",
    "characters",
    "uid",
    "level",
    "seen",
    "sections",
    "worn",
    "bag",
    "silver",
    "warehouse",
    "warehouse_gold",
    "treasure_bank",
    "compose_bank",
    "ts",
    "pieces",
    "items",
    "slot",
    "amount",
    "npc",
    "capacity",
    "listed",
    "meteors",
    "meteors_ts",
    "dragonballs",
    "dragonballs_ts",
    "amounts",
    "type",
    "plus",
    "dura",
    "max_dura",
    "socket1",
    "socket2",
    "enchant",
    "legendary",
    "effect",
    "sightings",
];

/// The name of a key from a refusal, as one of the program's own words. A
/// warehouse's section is named without its map id.
fn field_name(name: &str) -> &'static str {
    let name = match name.split_once(':') {
        Some(("warehouse", map)) if map.parse::<u32>().is_ok() => "warehouse",
        _ => name,
    };
    FIELDS
        .into_iter()
        .find(|&field| field == name)
        .unwrap_or("(another field)")
}

/// Reads a refusal from the status and the body of an answer. A status and
/// an error word that are not one row of the protocol's table together are
/// not understood.
pub fn refusal(status: u16, body: &[u8]) -> Result<Refusal, NotUnderstood> {
    let answer = keys(body)?;
    if flag(&answer, "ok")? {
        return Err(NotUnderstood);
    }
    Ok(match (status, text(&answer, "error")?) {
        (400, "bad-request") => Refusal::BadRequest {
            field: field_name(text(&answer, "field")?),
        },
        (400, "time") => Refusal::Time,
        (401, "clock") => Refusal::Clock {
            now: number(&answer, "now")?,
        },
        (401, "signature") => Refusal::Signature,
        (401, "unknown-key") => Refusal::UnknownKey,
        (403, "not-confirmed") => Refusal::NotConfirmed,
        (403, "not-seen") => Refusal::NotSeen,
        (409, "number") => Refusal::Number,
        (413, "too-large") => Refusal::TooLarge,
        (429, "slow-down") => Refusal::SlowDown {
            retry_after: number(&answer, "retry_after")?,
        },
        (503, "try-later") => Refusal::TryLater,
        _ => return Err(NotUnderstood),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The fixed values of `docs/protocol-vectors.json`. They were made
    /// outside this code.
    fn vectors() -> Value {
        serde_json::from_str(include_str!("../../../docs/protocol-vectors.json")).unwrap()
    }

    fn text<'a>(value: &'a Value, key: &str) -> &'a str {
        value[key].as_str().unwrap()
    }

    fn unhex(text: &str) -> Vec<u8> {
        let byte = |at| u8::from_str_radix(&text[at..at + 2], 16).unwrap();
        (0..text.len()).step_by(2).map(byte).collect()
    }

    #[test]
    fn b64u_writes_the_standard_examples() {
        let cases: [(&[u8], &str); 8] = [
            (b"", ""),
            (b"f", "Zg"),
            (b"fo", "Zm8"),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg"),
            (b"fooba", "Zm9vYmE"),
            (b"foobar", "Zm9vYmFy"),
            (&[0xfb, 0xff], "-_8"),
        ];
        for (data, text) in cases {
            assert_eq!(b64u_encode(data), text);
            assert_eq!(b64u_decode(text).as_deref(), Some(data));
        }
    }

    #[test]
    fn b64u_reads_back_what_it_wrote() {
        for length in 0..=70usize {
            let data: Vec<u8> = (0..length)
                .map(|at| (at * 37 + length * 11) as u8)
                .collect();
            let text = b64u_encode(&data);
            assert_eq!(text.len(), (length * 4).div_ceil(3));
            assert!(text
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
            assert_eq!(b64u_decode(&text), Some(data));
        }
        let every_byte: Vec<u8> = (0..=255).collect();
        assert_eq!(b64u_decode(&b64u_encode(&every_byte)), Some(every_byte));
    }

    #[test]
    fn b64u_refuses_what_is_not_base64url() {
        let refused = [
            "Zg==",
            "Zm8=",
            "Zm9v=",
            "=",
            "Zm9v\n",
            " Zm9v",
            "Zm 9v",
            "Zm9+",
            "Zm9/",
            "Zm9.",
            "Zm9\u{e9}",
            "Zm9vYg\0",
        ];
        for text in refused {
            assert_eq!(b64u_decode(text), None, "{text:?}");
        }
        assert_eq!(b64u_decode("Zm9v").as_deref(), Some(&b"foo"[..]));
    }

    #[test]
    fn b64u_knows_one_text_for_a_value() {
        // One character alone carries no whole byte.
        assert_eq!(b64u_decode("Z"), None);
        assert_eq!(b64u_decode("Zm9vY"), None);
        // "Zg" is the byte 0x66. "Zh" differs from it only in bits no byte uses.
        assert_eq!(b64u_decode("Zg"), Some(vec![0x66]));
        assert_eq!(b64u_decode("Zh"), None);
        // "Zm8" is the two bytes of "fo". "Zm9" differs in the same way.
        assert_eq!(b64u_decode("Zm8").as_deref(), Some(&b"fo"[..]));
        assert_eq!(b64u_decode("Zm9"), None);
    }

    #[test]
    fn b64u_reads_the_fixed_values() {
        let vectors = vectors();
        let state = b64u_decode(text(&vectors, "state")).unwrap();
        assert_eq!(state, (0..16).collect::<Vec<u8>>());
        let public = b64u_decode(text(&vectors, "public_key")).unwrap();
        assert_eq!((public.len(), public[0]), (65, 0x04));
        assert_eq!(b64u_encode(&public), text(&vectors, "public_key"));
        let signature = b64u_decode(text(&vectors["request"], "signature")).unwrap();
        assert_eq!(signature.len(), 64);
        assert_eq!(b64u_decode(text(&vectors, "key_id")).unwrap().len(), 32);
    }

    #[test]
    fn crockford_matches_the_fixed_values() {
        let vectors = vectors();
        let cases = vectors["crockford"].as_array().unwrap();
        assert_eq!(cases.len(), 3);
        for case in cases {
            let chars = case["chars"].as_u64().unwrap() as usize;
            assert_eq!(
                crockford(&unhex(text(case, "hex")), chars),
                text(case, "text")
            );
        }
    }

    #[test]
    fn crockford_uses_its_alphabet_in_order() {
        // The values 0 to 31, five bits each, packed into 20 bytes.
        let mut packed = [0u8; 20];
        for value in 0..32 {
            for bit in 0..5 {
                if value >> (4 - bit) & 1 == 1 {
                    let at = value * 5 + bit;
                    packed[at / 8] |= 0x80 >> (at % 8);
                }
            }
        }
        assert_eq!(crockford(&packed, 32), "0123456789ABCDEFGHJKMNPQRSTVWXYZ");
        assert_eq!(crockford(&packed, 10), "0123456789");
    }

    #[test]
    fn crockford_stops_where_the_data_ends() {
        assert_eq!(crockford(&[], 6), "");
        assert_eq!(crockford(&[0xff], 0), "");
        assert_eq!(crockford(&[0xff], 1), "Z");
        // Eight bits are one whole character and three bits of a second one.
        assert_eq!(crockford(&[0xff], 2), "ZW");
        assert_eq!(crockford(&[0xff], 6), "ZW");
        assert_eq!(crockford(&[0xff], usize::MAX), "ZW");
    }

    #[test]
    fn key_id_is_43_characters_of_base64url() {
        assert_eq!(key_id(&[0; 32]), "A".repeat(43));
        assert_eq!(key_id(&[0xff; 32]), "_".repeat(42) + "8");
        let hash: [u8; 32] = std::array::from_fn(|at| (at * 9) as u8);
        assert_eq!(b64u_decode(&key_id(&hash)).as_deref(), Some(&hash[..]));
    }

    #[test]
    fn check_text_is_three_lines_with_no_end() {
        assert_eq!(check_text("K", "S"), "ccomem-check\nK\nS");
    }

    #[test]
    fn check_code_is_six_characters() {
        assert_eq!(check_code(&[0; 32]), "000000");
        assert_eq!(check_code(&[0xff; 32]), "ZZZZZZ");
        let mut hash = [0u8; 32];
        hash[..4].copy_from_slice(&[0x01, 0x23, 0x45, 0x67]);
        assert_eq!(check_code(&hash), "04HMAS");
    }

    #[test]
    fn code_normal_takes_a_code_as_typed() {
        let code = Some(String::from("0123456789ABCDEF"));
        assert_eq!(code_normal("0123456789ABCDEF"), code);
        assert_eq!(code_normal("0123456789abcdef"), code);
        assert_eq!(code_normal("0123-4567-89ab-cdef"), code);
        assert_eq!(code_normal("  0123 4567 89AB CDEF\r\n"), code);
        assert_eq!(code_normal("-0-1-2-3-4-5-6-7-8-9-A-B-C-D-E-F-"), code);
        let rest = Some(String::from("GHJKMNPQRSTVWXYZ"));
        assert_eq!(code_normal("ghjk mnpq rstv wxyz"), rest);
    }

    #[test]
    fn code_normal_reads_o_as_0_and_i_l_as_1() {
        let code = Some(String::from("0011110000000000"));
        assert_eq!(code_normal("oOiIlL0000000000"), code);
    }

    #[test]
    fn code_normal_refuses_what_is_no_code() {
        let refused = [
            "",
            " - ",
            "0123456789ABCDE",
            "0123456789ABCDEF0",
            "0123456789ABCDEU",
            "0123456789ABCDE!",
            "0123456789ABCDE\u{e9}",
            "0123456789ABCDE_",
        ];
        for text in refused {
            assert_eq!(code_normal(text), None, "{text:?}");
        }
        assert_eq!(code_normal(&"0".repeat(100_000)), None);
        assert!(code_normal(&"0".repeat(16)).is_some());
    }

    #[test]
    fn code_normal_never_skips_a_character() {
        // Sixteen good characters and one that is not of the alphabet, at the
        // start, in the middle and at the end. Were that one only dropped,
        // a whole code would be left.
        let good = "0123456789ABCDEF";
        assert!(code_normal(good).is_some());
        for foreign in ['U', 'u', '!', '_', '.', '+', '/', '=', '\0', '\u{e9}'] {
            for place in [0, 8, 16] {
                let mut text = String::from(good);
                text.insert(place, foreign);
                assert_eq!(code_normal(&text), None, "{text:?}");
            }
        }
    }

    #[test]
    fn signed_text_is_eight_lines() {
        let text = signed_text("GET", "h", "/p", "k", 1, 2, "b");
        assert_eq!(text, "ccomem-1\nGET\nh\n/p\nk\n1\n2\nb\n");
    }

    #[test]
    fn signed_text_matches_the_fixed_value() {
        let vectors = vectors();
        let request = &vectors["request"];
        let made = signed_text(
            text(request, "method"),
            &upload_host(&format!("https://{}", text(request, "host"))).unwrap(),
            text(request, "path"),
            text(&vectors, "key_id"),
            request["time"].as_u64().unwrap(),
            request["number"].as_u64().unwrap(),
            text(request, "body_hash"),
        );
        assert_eq!(made.as_bytes(), text(request, "signed_text").as_bytes());
        assert_eq!(made.matches('\n').count(), 8);
    }

    #[test]
    fn a_port_other_than_443_is_signed() {
        let vectors = vectors();
        let case = &vectors["host_with_port"];
        let host = upload_host(&format!("https://{}", text(case, "host"))).unwrap();
        assert_eq!(host, text(case, "host"));
        let made = signed_text("POST", &host, "/v1/batch", "k", 1, 2, "b");
        assert!(made.starts_with(text(case, "first_lines")));
    }

    #[test]
    fn upload_host_gives_the_host_line() {
        let cases = [
            ("https://upload.example.com", "upload.example.com"),
            ("https://upload.example.com:443", "upload.example.com"),
            ("https://upload.example.com:8443", "upload.example.com:8443"),
            ("https://example.com:1", "example.com:1"),
            ("https://example.com:65535", "example.com:65535"),
            ("https://127.0.0.1:8443", "127.0.0.1:8443"),
            ("https://127.0.0.1", "127.0.0.1"),
            (
                "https://xn--bcher-kva.example.com",
                "xn--bcher-kva.example.com",
            ),
        ];
        for (address, host) in cases {
            assert_eq!(upload_host(address).as_deref(), Some(host), "{address}");
        }
        // Capital letters in a host name are the same host.
        let capitals = "upload.example.com".to_ascii_uppercase();
        assert_ne!(capitals, "upload.example.com");
        assert_eq!(
            upload_host(&format!("https://{capitals}:8443")).as_deref(),
            Some("upload.example.com:8443")
        );
        let longest = format!("{}.example.com", "a".repeat(63));
        assert_eq!(upload_host(&format!("https://{longest}")), Some(longest));
    }

    #[test]
    fn upload_host_refuses_other_addresses() {
        let refused = [
            "",
            "upload.example.com",
            "http://upload.example.com",
            "HTTPS://upload.example.com",
            "https:/upload.example.com",
            "https://",
            "https://:8443",
            "https://upload.example.com/",
            "https://upload.example.com/v1",
            "https://upload.example.com?a=1",
            "https://upload.example.com#a",
            "https://alpha@upload.example.com",
            "https://alpha:bravo@upload.example.com",
            "https://upload.example.com:",
            "https://upload.example.com:0",
            "https://upload.example.com:65536",
            "https://upload.example.com:08443",
            "https://upload.example.com:+8443",
            "https://upload.example.com:84a3",
            "https://upload.example.com:8443:8443",
            "https://upload.example.com:8443/",
            "https://upload..example.com",
            "https://.example.com",
            "https://example.com.",
            "https://-upload.example.com",
            "https://upload-.example.com",
            "https://upload_door.example.com",
            "https://upload example.com",
            "https://upload.example.com\n",
            "https://upload.example.com\\a",
            "https://upload.example.com%2e",
            "https://b\u{fc}cher.example.com",
            "https://[example.com]",
            "https://[example.com]:8443",
            "https://[x:y]:8443",
        ];
        for address in refused {
            assert_eq!(upload_host(address), None, "{address:?}");
        }
        assert_eq!(
            upload_host(&format!("https://{}.example.com", "a".repeat(64))),
            None
        );
        assert_eq!(
            upload_host(&format!("https://{}", "a.".repeat(127) + "com")),
            None
        );
    }

    #[test]
    fn next_number_only_rises() {
        assert_eq!(next_number(0, 0), 1);
        assert_eq!(next_number(5, 3), 6);
        assert_eq!(next_number(5, 5), 6);
        assert_eq!(next_number(5, 6), 6);
        assert_eq!(next_number(5, 7), 7);
        assert_eq!(next_number(0, 1_798_700_000_123), 1_798_700_000_123);
        assert_eq!(
            next_number(1_798_700_000_123, 1_798_700_000_123),
            1_798_700_000_124
        );
        // A clock that was set back does not bring the number down.
        assert_eq!(next_number(1_798_700_000_123, 1_000), 1_798_700_000_124);
    }

    #[test]
    fn next_number_does_not_run_over() {
        assert_eq!(next_number(u64::MAX, 0), u64::MAX);
        assert_eq!(next_number(u64::MAX, u64::MAX), u64::MAX);
    }

    #[test]
    fn a_label_is_cut_at_32_characters() {
        assert_eq!(label_cut(""), "");
        assert_eq!(label_cut("Alpha's PC"), "Alpha's PC");
        let long = "x".repeat(33);
        assert_eq!(label_cut(&long[..32]), &long[..32]);
        assert_eq!(label_cut(&long), &long[..32]);
        // Letters of more than one byte are whole characters.
        let umlauts = "\u{fc}".repeat(50);
        assert_eq!(label_cut(&umlauts), "\u{fc}".repeat(32));
    }

    #[test]
    fn a_label_counts_as_a_browser_counts() {
        // A browser counts this face as two characters, so 16 of them fill a label.
        let faces = "\u{1f600}".repeat(30);
        assert_eq!(label_cut(&faces), "\u{1f600}".repeat(16));
        // No character is cut in half: 31 letters leave no room for a face.
        let mixed = "x".repeat(31) + "\u{1f600}";
        assert_eq!(label_cut(&mixed), "x".repeat(31));
    }

    #[test]
    fn a_text_is_shown_clean_and_short() {
        let cases = [
            ("alpha", "alpha"),
            ("  alpha  bravo ", "alpha bravo"),
            ("al\u{0}p\nh\r\ta", "alp h a"),
            ("\u{1b}[31mred", "[31mred"),
            // Marks that turn the direction of writing, and marks without a width.
            ("a\u{202e}b\u{2066}c\u{200b}d\u{feff}e", "abcde"),
            ("a\u{2028}b\u{a0}c\u{3000}d", "a b c d"),
            ("a\u{e0041}b\u{e000}c\u{fffd}", "abc"),
            ("B\u{fc}ro \u{1f600}", "B\u{fc}ro \u{1f600}"),
            ("", "(no name)"),
            ("\n\u{200b}\t", "(no name)"),
        ];
        for (came, clean) in cases {
            assert_eq!(shown(came), clean, "{came:?}");
        }
        assert_eq!(shown(&"a".repeat(64)), "a".repeat(64));
        assert_eq!(shown(&"a\0".repeat(500)), "a".repeat(64));
    }

    #[test]
    fn a_label_is_clean_and_never_empty() {
        assert_eq!(label_clean("Alpha's PC"), "Alpha's PC");
        assert_eq!(label_clean("a\r\nb"), "a b");
        assert_eq!(label_clean(" \u{0}"), "My PC");
        assert_eq!(label_clean(&"x".repeat(50)), "x".repeat(32));
        assert_eq!(label_clean(&("x".repeat(31) + " y")), "x".repeat(31));
    }

    #[test]
    fn the_way_back_is_as_the_protocol_says() {
        assert_eq!(
            back_address("https://example.com", "KEY", "BACK"),
            "https://example.com/link/back#v=1&key=KEY&back=BACK"
        );
    }

    #[test]
    fn the_body_of_link_has_the_protocols_keys() {
        let body = link_body("0123456789ABCDEF", &[4; 65], "My PC", "0.1.0", &[7; 32]);
        let expected = json!({
            "format": 1,
            "code": "0123456789ABCDEF",
            "public_key": b64u_encode(&[4; 65]),
            "name": "My PC",
            "program": "0.1.0",
            "back": b64u_encode(&[7; 32]),
        });
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), expected);
    }

    #[test]
    fn a_discovery_answer_is_read() {
        let named =
            json!({"format": 1, "name": "Example", "upload": "https://up.example.com", "new": 1});
        let read = |answer: &Value| discovery(answer.to_string().as_bytes());
        let expected = Discovery {
            name: String::from("Example"),
            upload: String::from("https://up.example.com"),
        };
        assert_eq!(read(&named), Ok(expected));
        for key in ["format", "name", "upload"] {
            let mut without = named.clone();
            without.as_object_mut().unwrap().remove(key);
            assert_eq!(read(&without), Err(NotUnderstood), "without {key}");
            let mut wrong = named.clone();
            wrong[key] = json!(2);
            assert_eq!(read(&wrong), Err(NotUnderstood), "{key} is 2");
        }
        assert_eq!(discovery(b"[]"), Err(NotUnderstood));
    }

    #[test]
    fn a_waiting_link_names_the_account() {
        let waiting = json!({"ok": true, "state": "waiting", "account": "alpha"});
        let read = |answer: &Value| waiting_account(answer.to_string().as_bytes());
        assert_eq!(read(&waiting), Ok(String::from("alpha")));
        for (key, value) in [
            ("ok", json!(false)),
            ("state", json!("linked")),
            ("account", json!(7)),
        ] {
            let mut wrong = waiting.clone();
            wrong[key] = value;
            assert_eq!(read(&wrong), Err(NotUnderstood), "{key}");
        }
        assert!(done(br#"{"ok":true}"#) && !done(br#"{"ok":false}"#) && !done(b"yes"));
    }

    #[test]
    fn link_address_is_as_the_protocol_says() {
        let made = link_address(
            "https://cco.ccoverwatch.com",
            "KEY",
            "STATE",
            50123,
            "PATH",
            "PC",
        );
        let expected =
            "https://cco.ccoverwatch.com/link#v=1&key=KEY&state=STATE&port=50123&path=PATH&name=PC";
        assert_eq!(made, expected);
    }

    #[test]
    fn link_address_takes_base64url_as_it_is() {
        let vectors = vectors();
        let (key, state) = (text(&vectors, "key_id"), text(&vectors, "state"));
        let made = link_address("https://example.com", key, state, 1, "a-b_c", "PC");
        let expected = format!(
            "https://example.com/link#v=1&key={key}&state={state}&port=1&path=a-b_c&name=PC"
        );
        assert_eq!(made, expected);
    }

    #[test]
    fn link_address_encodes_the_label() {
        let name = |label| {
            let made = link_address("https://example.com", "K", "S", 1, "P", label);
            made.split_once("&name=").unwrap().1.to_owned()
        };
        assert_eq!(name("Alpha's PC"), "Alpha%27s%20PC");
        assert_eq!(name("a-b_c.d~e"), "a-b_c.d~e");
        assert_eq!(
            name("1+1=2 & 50% #a/b?c"),
            "1%2B1%3D2%20%26%2050%25%20%23a%2Fb%3Fc"
        );
        assert_eq!(name("B\u{fc}ro"), "B%C3%BCro");
        assert_eq!(name("\u{1f600}"), "%F0%9F%98%80");
        assert_eq!(name("a\nb\0c"), "a%0Ab%00c");
        assert_eq!(name(&"x".repeat(50)), "x".repeat(32));
    }

    #[test]
    fn link_address_encodes_every_value() {
        let made = link_address("https://example.com", "a&b", "c#d", 1, "e=f", "PC");
        assert_eq!(
            made,
            "https://example.com/link#v=1&key=a%26b&state=c%23d&port=1&path=e%3Df&name=PC"
        );
    }

    #[test]
    fn version_below_compares_numbers() {
        let cases = [
            ("0.1.0", "0.1.1", true),
            ("0.1.0", "0.2.0", true),
            ("0.1.0", "1.0.0", true),
            ("0.9.0", "0.10.0", true),
            ("1", "1.0.1", true),
            ("0.1.0", "0.1.0", false),
            ("0.1.1", "0.1.0", false),
            ("0.10.0", "0.9.0", false),
            ("2", "1.9.9", false),
            ("0.1", "0.1.0", false),
            ("0.1.0", "0.1", false),
            ("1.0.0", "1", false),
            ("01.2", "1.02", false),
        ];
        for (mine, min, below) in cases {
            assert_eq!(version_below(mine, min), below, "{mine} below {min}");
        }
    }

    #[test]
    fn version_below_is_true_for_non_versions() {
        let no_version = [
            "", ".", "1.", ".1", "1..2", "1.x", "v1", "1.0-beta", "+1", "-1", " 1", "1 ", "1,0",
        ];
        for text in no_version {
            assert!(version_below(text, "0.0.0"), "{text:?} as mine");
            assert!(version_below("9.9.9", text), "{text:?} as min");
        }
        // A part that is too large to be a number is no version either.
        assert!(version_below(&format!("1.{}", "9".repeat(30)), "0.0.0"));
    }

    #[test]
    fn the_programs_own_version_is_a_version() {
        assert!(!version_below(crate::version(), "0.0.0"));
        assert!(!version_below(crate::version(), crate::version()));
    }

    /// A good answer with every key the protocol names.
    fn good() -> Value {
        json!({
            "ok": true,
            "linked": true,
            "interval": 60,
            "skip": [101, 102],
            "players": false,
            "resend": "r-1",
            "program": {"min": "0.1.0", "latest": "0.2.0"},
            "builds": {"serial": 3},
        })
    }

    fn read(answer: &Value) -> Result<Standing, NotUnderstood> {
        standing(answer.to_string().as_bytes())
    }

    /// The good answer with one place in it set to something else.
    fn good_with(path: &[&str], value: Value) -> Value {
        let mut answer = good();
        let (last, parents) = path.split_last().unwrap();
        let mut place = &mut answer;
        for key in parents {
            place = &mut place[*key];
        }
        place[*last] = value;
        answer
    }

    /// The good answer with one key taken out.
    fn good_without(path: &[&str]) -> Value {
        let mut answer = good();
        let (last, parents) = path.split_last().unwrap();
        let mut place = &mut answer;
        for key in parents {
            place = &mut place[*key];
        }
        assert!(place.as_object_mut().unwrap().remove(*last).is_some());
        answer
    }

    /// Every place of a good answer that the program reads.
    const PLACES: [&[&str]; 11] = [
        &["ok"],
        &["linked"],
        &["interval"],
        &["skip"],
        &["players"],
        &["resend"],
        &["program"],
        &["program", "min"],
        &["program", "latest"],
        &["builds"],
        &["builds", "serial"],
    ];

    #[test]
    fn a_good_answer_is_read() {
        let expected = Standing {
            linked: true,
            interval: 60,
            skip: vec![101, 102],
            players: false,
            resend: String::from("r-1"),
            program_min: String::from("0.1.0"),
            program_latest: String::from("0.2.0"),
            builds_serial: 3,
        };
        assert_eq!(read(&good()), Ok(expected));
    }

    #[test]
    fn the_protocols_own_example_is_read() {
        let body = br#"{"ok": true, "linked": true, "interval": 60, "skip": [], "players": false,
            "resend": "t", "program": {"min": "0.1.0", "latest": "0.1.0"}, "builds": {"serial": 1}}"#;
        let got = standing(body).unwrap();
        assert!(got.linked && !got.players && got.skip.is_empty());
        assert_eq!((got.interval, got.builds_serial), (60, 1));
    }

    #[test]
    fn interval_is_never_below_60() {
        let cases = [
            (0, 60),
            (1, 60),
            (59, 60),
            (60, 60),
            (61, 61),
            (MAX_WHOLE, MAX_WHOLE),
        ];
        for (said, kept) in cases {
            let got = read(&good_with(&["interval"], json!(said))).unwrap();
            assert_eq!(got.interval, kept, "the answer said {said}");
        }
    }

    #[test]
    fn every_flag_is_read_as_it_is() {
        for flag in [true, false] {
            let read_one = |key| read(&good_with(&[key], json!(flag))).unwrap();
            assert_eq!(read_one("linked").linked, flag);
            assert_eq!(read_one("players").players, flag);
        }
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let mut answer = good();
        answer["new"] = json!({"deep": [1, "two", null]});
        answer["program"]["new"] = json!(1.5);
        answer["builds"]["new"] = json!("text");
        assert_eq!(read(&answer), read(&good()));
        assert!(read(&answer).is_ok());
    }

    #[test]
    fn a_missing_key_is_not_understood() {
        assert!(read(&good()).is_ok());
        for place in PLACES {
            assert_eq!(
                read(&good_without(place)),
                Err(NotUnderstood),
                "without {place:?}"
            );
        }
    }

    /// Whether `value` is something that the place named `key` may hold.
    fn fits(key: &str, value: &Value) -> bool {
        match key {
            "ok" => value == &json!(true),
            "linked" | "players" => value.is_boolean(),
            "interval" | "serial" => value == &json!(7),
            "skip" => value == &json!([]) || value == &json!([1]),
            // The other text holds dots, and base64url has none.
            "resend" => value == &json!("text"),
            "min" | "latest" => value == &json!("0.1.0"),
            // "program" and "builds" hold more keys, and none of the values below does.
            _ => false,
        }
    }

    #[test]
    fn a_wrongly_typed_key_is_not_understood() {
        let values = [
            json!(null),
            json!(true),
            json!(false),
            json!(7),
            json!(-1),
            json!(1.5),
            json!("text"),
            json!("0.1.0"),
            json!([]),
            json!([1]),
            json!({}),
        ];
        // How many of the 11 values each place takes, counted by hand, in the
        // order of PLACES. The two places that hold keys take none of them.
        let takes = [1, 2, 1, 2, 2, 1, 0, 1, 1, 0, 1];
        for (place, takes) in PLACES.iter().zip(takes) {
            let key = place.last().unwrap();
            let mut taken = 0;
            for value in &values {
                let answer = read(&good_with(place, value.clone()));
                assert_eq!(answer.is_ok(), fits(key, value), "{place:?} as {value}");
                taken += usize::from(answer.is_ok());
            }
            assert_eq!(taken, takes, "{place:?}");
        }
    }

    #[test]
    fn numbers_above_the_limit_are_refused() {
        let above = MAX_WHOLE + 1;
        assert!(read(&good_with(&["interval"], json!(MAX_WHOLE))).is_ok());
        assert!(read(&good_with(&["builds", "serial"], json!(MAX_WHOLE))).is_ok());
        assert!(read(&good_with(&["skip"], json!([1, MAX_WHOLE]))).is_ok());
        assert_eq!(
            read(&good_with(&["interval"], json!(above))),
            Err(NotUnderstood)
        );
        assert_eq!(
            read(&good_with(&["builds", "serial"], json!(above))),
            Err(NotUnderstood)
        );
        assert_eq!(
            read(&good_with(&["skip"], json!([1, above]))),
            Err(NotUnderstood)
        );
        assert_eq!(
            read(&good_with(&["skip"], json!([u64::MAX]))),
            Err(NotUnderstood)
        );
    }

    #[test]
    fn only_whole_numbers_are_numbers() {
        let plain = good().to_string();
        assert!(plain.contains(r#""interval":60,"#));
        // That the place is changed at all: another whole number is read.
        let body = plain.replace(r#""interval":60,"#, r#""interval":61,"#);
        assert_eq!(standing(body.as_bytes()).map(|read| read.interval), Ok(61));
        for written in ["60.0", "6e1", "6E1", "-60", "\"60\"", "060", "0x3c", "6_0"] {
            let body = plain.replace(r#""interval":60,"#, &format!(r#""interval":{written},"#));
            assert_eq!(
                standing(body.as_bytes()),
                Err(NotUnderstood),
                "interval {written}"
            );
        }
        let huge = "9".repeat(400);
        for written in ["18446744073709551616", "1e400", huge.as_str()] {
            let body = plain.replace(r#""interval":60,"#, &format!(r#""interval":{written},"#));
            assert_eq!(
                standing(body.as_bytes()),
                Err(NotUnderstood),
                "interval {written}"
            );
        }
    }

    #[test]
    fn skip_holds_ids_only() {
        for list in [
            json!([1, "2"]),
            json!([1, null]),
            json!([[1]]),
            json!([1.0]),
            json!([-1]),
        ] {
            assert_eq!(read(&good_with(&["skip"], list)), Err(NotUnderstood));
        }
    }

    #[test]
    fn skip_holds_at_most_64_ids() {
        let most: Vec<u64> = (0..64).collect();
        assert_eq!(read(&good_with(&["skip"], json!(most))).unwrap().skip, most);
        for count in [65, 5000] {
            let many: Vec<u64> = (0..count).collect();
            let answer = read(&good_with(&["skip"], json!(many)));
            assert_eq!(answer, Err(NotUnderstood), "{count} ids");
        }
    }

    #[test]
    fn resend_is_at_most_64_of_base64url() {
        let resend = |token: &str| read(&good_with(&["resend"], json!(token)));
        for token in ["", "a", "A-z_09", &"a".repeat(64)] {
            assert_eq!(resend(token).unwrap().resend, token);
        }
        for token in [
            &"a".repeat(65),
            &"a".repeat(5000),
            "a b",
            "a=",
            "a+b",
            "a/b",
            "a.b",
            "a\n",
            "caf\u{e9}",
        ] {
            assert_eq!(resend(token), Err(NotUnderstood), "{token:?}");
        }
    }

    #[test]
    fn an_answer_is_at_most_64_kib() {
        let mut body = good().to_string().into_bytes();
        body.resize(64 * 1024, b' ');
        assert!(standing(&body).is_ok());
        body.push(b' ');
        assert_eq!(standing(&body), Err(NotUnderstood));
        let mut body = br#"{"ok":false,"error":"time"}"#.to_vec();
        body.resize(64 * 1024, b' ');
        assert_eq!(refusal(400, &body), Ok(Refusal::Time));
        body.push(b' ');
        assert_eq!(refusal(400, &body), Err(NotUnderstood));
    }

    #[test]
    fn a_version_in_an_answer_is_dotted() {
        for written in [
            "",
            "1.x",
            "1..2",
            "v1",
            "1.0-beta",
            "\u{1b}[31m1.0",
            "1.0\n",
        ] {
            for key in ["min", "latest"] {
                let answer = good_with(&["program", key], json!(written));
                assert_eq!(read(&answer), Err(NotUnderstood), "{key} {written:?}");
            }
        }
        let got = read(&good_with(&["program", "latest"], json!("12.0.345"))).unwrap();
        assert_eq!(got.program_latest, "12.0.345");
    }

    #[test]
    fn a_good_answer_says_ok_true() {
        assert!(read(&good_with(&["ok"], json!(true))).is_ok());
        for said in [json!(false), json!("true"), json!(1), json!(null)] {
            assert_eq!(read(&good_with(&["ok"], said)), Err(NotUnderstood));
        }
    }

    #[test]
    fn what_is_not_an_answer_is_not_understood() {
        let bodies: [&[u8]; 14] = [
            b"",
            b" ",
            b"nope",
            b"null",
            b"true",
            b"60",
            b"\"text\"",
            b"[]",
            b"{}",
            b"{",
            b"<html>503 Service Unavailable</html>",
            b"\xff\xfe{\x00}\x00",
            b"\xef\xbb\xbf{}",
            b"{\"ok\": true",
        ];
        for body in bodies {
            assert_eq!(standing(body), Err(NotUnderstood));
            assert_eq!(refusal(401, body), Err(NotUnderstood));
        }
        let whole = good().to_string();
        assert!(standing(whole.as_bytes()).is_ok());
        assert_eq!(
            standing(format!("{whole} x").as_bytes()),
            Err(NotUnderstood)
        );
        assert_eq!(
            standing(format!("[{whole}]").as_bytes()),
            Err(NotUnderstood)
        );
        assert_eq!(
            standing(&whole.as_bytes()[..whole.len() - 1]),
            Err(NotUnderstood)
        );
    }

    /// The eleven refusals of the protocol's table: the status, the body, and
    /// what they are read as.
    fn table() -> Vec<(u16, Value, Refusal)> {
        let field = "characters";
        vec![
            (
                400,
                json!({"error": "bad-request", "field": field}),
                Refusal::BadRequest { field },
            ),
            (400, json!({"error": "time"}), Refusal::Time),
            (403, json!({"error": "not-seen"}), Refusal::NotSeen),
            (
                401,
                json!({"error": "clock", "now": 1_798_700_000}),
                Refusal::Clock { now: 1_798_700_000 },
            ),
            (401, json!({"error": "signature"}), Refusal::Signature),
            (401, json!({"error": "unknown-key"}), Refusal::UnknownKey),
            (
                403,
                json!({"error": "not-confirmed"}),
                Refusal::NotConfirmed,
            ),
            (409, json!({"error": "number"}), Refusal::Number),
            (413, json!({"error": "too-large"}), Refusal::TooLarge),
            (
                429,
                json!({"error": "slow-down", "retry_after": 120}),
                Refusal::SlowDown { retry_after: 120 },
            ),
            (503, json!({"error": "try-later"}), Refusal::TryLater),
        ]
        .into_iter()
        .map(|(status, mut body, read)| {
            body["ok"] = json!(false);
            (status, body, read)
        })
        .collect()
    }

    fn read_refusal(status: u16, body: &Value) -> Result<Refusal, NotUnderstood> {
        refusal(status, body.to_string().as_bytes())
    }

    #[test]
    fn every_refusal_of_the_table_is_read() {
        let table = table();
        assert_eq!(table.len(), 11);
        for (status, body, read) in table {
            assert_eq!(read_refusal(status, &body), Ok(read), "{status} {body}");
            assert_eq!(read.status(), status);
            assert_eq!(read.word(), text(&body, "error"));
        }
    }

    #[test]
    fn a_word_under_another_status_is_refused() {
        let table = table();
        let in_table = |status: u16, word: &str| {
            table
                .iter()
                .any(|(s, body, _)| *s == status && text(body, "error") == word)
        };
        let mut refused = 0;
        for status in [
            0,
            200,
            400,
            401,
            403,
            404,
            409,
            413,
            429,
            500,
            503,
            u16::MAX,
        ] {
            for (_, body, _) in &table {
                if !in_table(status, text(body, "error")) {
                    assert_eq!(
                        read_refusal(status, body),
                        Err(NotUnderstood),
                        "{status} {body}"
                    );
                    refused += 1;
                }
            }
        }
        assert_eq!(refused, 12 * 11 - 11);
    }

    #[test]
    fn an_unknown_error_word_is_not_understood() {
        let with = |word: &str| json!({"ok": false, "error": word, "now": 1, "field": "a", "retry_after": 1});
        assert_eq!(
            read_refusal(401, &with("clock")),
            Ok(Refusal::Clock { now: 1 })
        );
        for word in ["", "later", "Clock", "clock ", "bad_request", "signature\n"] {
            for (status, _, _) in table() {
                let read = read_refusal(status, &with(word));
                assert_eq!(read, Err(NotUnderstood), "{status} {word:?}");
            }
        }
        for word in [
            json!(null),
            json!(401),
            json!(["clock"]),
            json!({"clock": 1}),
        ] {
            let body = json!({"ok": false, "error": word, "now": 1});
            assert_eq!(read_refusal(401, &body), Err(NotUnderstood));
        }
        assert_eq!(
            read_refusal(401, &json!({"ok": false, "now": 1})),
            Err(NotUnderstood)
        );
    }

    #[test]
    fn a_refusal_needs_what_its_row_names() {
        let rows = [
            (400, "bad-request", "field"),
            (401, "clock", "now"),
            (429, "slow-down", "retry_after"),
        ];
        for (status, word, key) in rows {
            let bare = json!({"ok": false, "error": word});
            assert_eq!(
                read_refusal(status, &bare),
                Err(NotUnderstood),
                "{word} without {key}"
            );
            for wrong in [
                json!(null),
                json!(true),
                json!(1.5),
                json!(-1),
                json!([1]),
                json!({}),
            ] {
                let mut body = bare.clone();
                body[key] = wrong;
                assert_eq!(
                    read_refusal(status, &body),
                    Err(NotUnderstood),
                    "{word} {body}"
                );
            }
        }
        let text_for_a_number = json!({"ok": false, "error": "clock", "now": "1798700000"});
        assert_eq!(read_refusal(401, &text_for_a_number), Err(NotUnderstood));
        let number_for_a_text = json!({"ok": false, "error": "bad-request", "field": 7});
        assert_eq!(read_refusal(400, &number_for_a_text), Err(NotUnderstood));
    }

    #[test]
    fn a_refusal_takes_numbers_up_to_the_limit() {
        let clock =
            |now: u64| read_refusal(401, &json!({"ok": false, "error": "clock", "now": now}));
        assert_eq!(clock(0), Ok(Refusal::Clock { now: 0 }));
        assert_eq!(clock(MAX_WHOLE), Ok(Refusal::Clock { now: MAX_WHOLE }));
        assert_eq!(clock(MAX_WHOLE + 1), Err(NotUnderstood));
        let slow = |wait: u64| {
            read_refusal(
                429,
                &json!({"ok": false, "error": "slow-down", "retry_after": wait}),
            )
        };
        assert_eq!(
            slow(MAX_WHOLE),
            Ok(Refusal::SlowDown {
                retry_after: MAX_WHOLE
            })
        );
        assert_eq!(slow(MAX_WHOLE + 1), Err(NotUnderstood));
    }

    #[test]
    fn a_refusal_says_ok_false() {
        let body = json!({"ok": false, "error": "signature"});
        assert_eq!(read_refusal(401, &body), Ok(Refusal::Signature));
        for said in [json!(true), json!("false"), json!(0), json!(null)] {
            let body = json!({"ok": said, "error": "signature"});
            assert_eq!(read_refusal(401, &body), Err(NotUnderstood));
        }
        assert_eq!(
            read_refusal(401, &json!({"error": "signature"})),
            Err(NotUnderstood)
        );
        assert_eq!(read_refusal(200, &good()), Err(NotUnderstood));
    }

    #[test]
    fn a_refusal_ignores_unknown_keys() {
        let body = json!({"ok": false, "error": "try-later", "now": "soon", "new": [1, 2]});
        assert_eq!(read_refusal(503, &body), Ok(Refusal::TryLater));
    }

    #[test]
    fn a_field_is_one_of_the_protocols_names() {
        let field = |name: &str| {
            let body = json!({"ok": false, "error": "bad-request", "field": name});
            match read_refusal(400, &body) {
                Ok(Refusal::BadRequest { field }) => field,
                other => panic!("{name:?} was read as {other:?}"),
            }
        };
        for name in [
            "code",
            "public_key",
            "back",
            "made",
            "meteors_ts",
            "legendary",
        ] {
            assert_eq!(field(name), name);
        }
        // The one name that ends in a number of the PC's own is cut to its fixed part.
        assert_eq!(field("warehouse:1002"), "warehouse");
        for name in [
            "",
            "Code",
            "code ",
            "code\n",
            "warehouse:",
            "warehouse:x",
            "warehouse:1002\u{1b}[31m",
            "Alpha",
            "\u{1b}[31mred",
            &"a".repeat(5000),
        ] {
            assert_eq!(field(name), "(another field)", "{name:?}");
        }
    }

    #[test]
    fn not_understood_says_so_in_plain_words() {
        assert_eq!(NotUnderstood.to_string(), "the answer was not understood");
    }
}
