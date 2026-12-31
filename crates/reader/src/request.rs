//! Reading a request.
//!
//! A request is a line of ASCII text without a line ending: an operation word and its
//! arguments, with one space between each two. `docs/LOCAL-API.md` lists the operations in
//! its sections 3 and 4. Every rule and every bound that the document sets for the text is
//! checked here, so a [`Request`] is always one that keeps them all. Whether the caller may
//! have what they ask for is not looked at here.

use crate::json::ErrorWord;

/// The most bytes that one `read` may ask for.
pub const MAX_READ: u32 = 65536;

/// The most ranges that one `read_many` may ask for.
pub const MAX_RANGES: usize = 64;

/// The most bytes that the ranges of one `read_many` may ask for together: 1 MiB.
pub const MAX_READ_MANY: u32 = 1024 * 1024;

/// A range of a game client's memory: where it starts, and how many bytes it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    /// The address of the first byte.
    pub addr: u64,
    /// The number of bytes.
    pub len: u32,
}

/// What a caller asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `info`: what this reader is and whether anything changed.
    Info,
    /// `clients`: the caller's game clients that run now.
    Clients,
    /// `book`: what is known of the caller's characters.
    Book,
    /// `skip <uid>`: keep nothing of this character from now on.
    Skip {
        /// The character's id, from 1 to 4294967295.
        uid: u32,
    },
    /// `unskip <uid>`: keep this character again.
    Unskip {
        /// The character's id, from 1 to 4294967295.
        uid: u32,
    },
    /// `procs`: the caller's game clients, for the raw pipe.
    Procs,
    /// `where <pid>`: what the reader already found in a game client's memory.
    Where {
        /// The process id of the game client.
        pid: u32,
    },
    /// `regions <pid>`: the memory regions of a game client.
    Regions {
        /// The process id of the game client.
        pid: u32,
    },
    /// `read <pid> <addr> <len>`: one range of a game client's memory.
    Read {
        /// The process id of the game client.
        pid: u32,
        /// The address of the first byte.
        addr: u64,
        /// The number of bytes, at most [`MAX_READ`].
        len: u32,
    },
    /// `read_many <pid> <n> <addr> <len> ...`: several ranges of a game client's memory.
    ReadMany {
        /// The process id of the game client.
        pid: u32,
        /// From 1 to [`MAX_RANGES`] ranges, of at most [`MAX_READ_MANY`] bytes together.
        ranges: Vec<Range>,
    },
}

/// Why a request was not read: the word of the error answer, and words for a person. The
/// words are fixed text. Nothing of the request is in them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadRequest {
    /// `bad-request`, `unknown-op` or `too-large`.
    pub word: ErrorWord,
    /// What is wrong, in plain words.
    pub msg: &'static str,
}

/// A request that is not what the document says a request is.
fn bad(msg: &'static str) -> BadRequest {
    BadRequest {
        word: ErrorWord::BadRequest,
        msg,
    }
}

/// A request with a length or a count above its limit.
fn too_large(msg: &'static str) -> BadRequest {
    BadRequest {
        word: ErrorWord::TooLarge,
        msg,
    }
}

/// Reads a request. The first thing that is wrong with it, from the left, is the one that
/// is named: text that is not plain comes before an unknown word, and that before a wrong
/// argument.
pub fn parse(bytes: &[u8]) -> Result<Request, BadRequest> {
    let plain = |byte: &u8| byte.is_ascii_graphic() || *byte == b' ';
    if !bytes.iter().all(plain) {
        return Err(bad("a request is ASCII text without a line ending"));
    }
    let mut words = bytes.split(|byte| *byte == b' ');
    // A word of no length is where a space stood at the start, at the end or beside
    // another space. A request of no length is one such word.
    if words.clone().any(<[u8]>::is_empty) {
        return Err(bad(
            "a request is an operation and its arguments with single spaces between them",
        ));
    }
    let operation = words.next().unwrap_or_default();
    let arguments: Vec<&[u8]> = words.collect();
    match (operation, arguments.as_slice()) {
        (b"info", []) => Ok(Request::Info),
        (b"clients", []) => Ok(Request::Clients),
        (b"book", []) => Ok(Request::Book),
        (b"procs", []) => Ok(Request::Procs),
        (b"skip", [uid]) => Ok(Request::Skip { uid: uid_of(uid)? }),
        (b"unskip", [uid]) => Ok(Request::Unskip { uid: uid_of(uid)? }),
        (b"where", [pid]) => Ok(Request::Where { pid: pid_of(pid)? }),
        (b"regions", [pid]) => Ok(Request::Regions { pid: pid_of(pid)? }),
        (b"read", [pid, addr, len]) => {
            let pid = pid_of(pid)?;
            let addr = addr_of(addr)?;
            let len = len_of(len)?;
            if len > u64::from(MAX_READ) {
                return Err(too_large("one read is at most 65536 bytes"));
            }
            Ok(Request::Read {
                pid,
                addr,
                len: len as u32,
            })
        }
        (b"read_many", [pid, count, pairs @ ..]) => {
            let pid = pid_of(pid)?;
            let ranges = ranges_of(count, pairs)?;
            Ok(Request::ReadMany { pid, ranges })
        }
        (
            b"info" | b"clients" | b"book" | b"procs" | b"skip" | b"unskip" | b"where" | b"regions"
            | b"read" | b"read_many",
            _,
        ) => Err(bad("the operation has another number of arguments")),
        _ => Err(BadRequest {
            word: ErrorWord::UnknownOp,
            msg: "the first word is not an operation",
        }),
    }
}

/// The ranges of a `read_many`: the count, and then an address and a length for each.
fn ranges_of(count: &[u8], pairs: &[&[u8]]) -> Result<Vec<Range>, BadRequest> {
    let count = decimal(count).ok_or(bad("the count of ranges is not a decimal number"))?;
    if count == 0 {
        return Err(bad("the count of ranges is at least 1"));
    }
    if count > MAX_RANGES as u64 {
        return Err(too_large("one request reads at most 64 ranges"));
    }
    if pairs.len() as u64 != 2 * count {
        return Err(bad("the count is not the number of ranges that follow it"));
    }
    let mut ranges = Vec::with_capacity(pairs.len() / 2);
    let mut together = 0_u64;
    // The count was checked, so the words that are left come in twos.
    let mut words = pairs.iter();
    while let (Some(addr), Some(len)) = (words.next(), words.next()) {
        let addr = addr_of(addr)?;
        let len = len_of(len)?;
        together = together.saturating_add(len);
        if together > u64::from(MAX_READ_MANY) {
            return Err(too_large("the ranges are at most 1 MiB together"));
        }
        ranges.push(Range {
            addr,
            len: len as u32,
        });
    }
    Ok(ranges)
}

/// A decimal number as the document writes one: digits only, no sign, and no zero in front
/// unless the number is 0 itself. A number too large to count is given as the largest
/// there is, so that it is refused for its size and not for its form.
fn decimal(word: &[u8]) -> Option<u64> {
    match word {
        [] | [b'0', _, ..] => return None,
        _ => {}
    }
    word.iter().try_fold(0_u64, |number, byte| {
        let digit = byte.checked_sub(b'0').filter(|digit| *digit <= 9)?;
        Some(number.saturating_mul(10).saturating_add(u64::from(digit)))
    })
}

/// A process id: a decimal number. One that does not fit in 32 bits is given as the largest
/// that does. No process has either, so both get the same answer.
fn pid_of(word: &[u8]) -> Result<u32, BadRequest> {
    decimal(word)
        .map(|pid| u32::try_from(pid).unwrap_or(u32::MAX))
        .ok_or(bad("a process id is a decimal number"))
}

/// A character id: a decimal number from 1 to the largest that fits in 32 bits.
fn uid_of(word: &[u8]) -> Result<u32, BadRequest> {
    decimal(word)
        .and_then(|uid| u32::try_from(uid).ok())
        .filter(|uid| *uid != 0)
        .ok_or(bad(
            "a character id is a decimal number from 1 to 4294967295",
        ))
}

/// A length: a decimal number. Its limit depends on the operation.
fn len_of(word: &[u8]) -> Result<u64, BadRequest> {
    decimal(word).ok_or(bad("a length is a decimal number"))
}

/// An address: 1 to 16 hexadecimal digits, in small or capital letters, with no prefix.
fn addr_of(word: &[u8]) -> Result<u64, BadRequest> {
    let not_an_address = bad("an address is 1 to 16 hexadecimal digits without a prefix");
    if word.is_empty() || word.len() > 16 {
        return Err(not_an_address);
    }
    word.iter()
        .try_fold(0_u64, |addr, byte| {
            let digit = char::from(*byte).to_digit(16)?;
            Some((addr << 4) | u64::from(digit))
        })
        .ok_or(not_an_address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decimal_number_is_plain() {
        assert_eq!(decimal(b"0"), Some(0));
        assert_eq!(decimal(b"7"), Some(7));
        assert_eq!(decimal(b"10"), Some(10));
        assert_eq!(decimal(b"18446744073709551615"), Some(u64::MAX));
        // Too large to count: the largest there is.
        assert_eq!(decimal(b"18446744073709551616"), Some(u64::MAX));
        assert_eq!(decimal(b"99999999999999999999999999"), Some(u64::MAX));
        for word in [
            &b""[..],
            b"00",
            b"01",
            b"+1",
            b"-1",
            b" 1",
            b"1 ",
            b"a",
            b"1a",
            b"/",
            b":",
            b"\xb2",
        ] {
            assert_eq!(decimal(word), None, "{word:?}");
        }
    }

    #[test]
    fn an_address_is_hexadecimal() {
        assert_eq!(addr_of(b"0"), Ok(0));
        assert_eq!(addr_of(b"fF"), Ok(255));
        assert_eq!(addr_of(b"0123456789abcdef"), Ok(0x0123_4567_89ab_cdef));
        assert_eq!(addr_of(b"ABCDEF"), Ok(0x00ab_cdef));
        for word in [&b""[..], b"00000000000000000", b"g", b"0x1", b"-1", b"1 "] {
            assert_eq!(addr_of(word).unwrap_err().word, ErrorWord::BadRequest);
        }
    }
}
