//! Makes one whole look at a game client through any source of memory.
//!
//! ```text
//! cargo run -p ccomem-core --example clientdump
//! ```
//!
//! This program reads no memory itself. It asks for each read on its standard
//! output and takes the answer from its standard input, so anything can stand
//! behind it. The talk is made of lines:
//!
//! - First it reads `image <address>`: where the game's program image starts.
//! - For each read it prints `READ <address> <length>`. Then it reads one
//!   line: the bytes, two hexadecimal digits each, or `FAIL` when they cannot
//!   be read.
//! - At the end it prints `RESULT <JSON>`, the look as
//!   `ccomem_core::look::Look::to_json` writes it.
//!
//! An address is hexadecimal with nothing in front of it, a length is
//! decimal. Nothing else is printed. A line that is cut off or is anything
//! else ends the program with status 1 and without a result.

use ccomem_core::look::look;
use ccomem_core::source::Source;
use std::cell::{Cell, RefCell};
use std::io::{self, BufRead, Read, Write};
use std::process::ExitCode;

/// The client on the other side of standard input and output.
struct Asked<R, W> {
    input: RefCell<R>,
    output: RefCell<W>,
    image_base: u64,
    /// Set by the first answer that is not one. Nothing is asked after it.
    broken: Cell<bool>,
}

/// The answer to one read.
enum Answer {
    Bytes(Vec<u8>),
    Fail,
}

impl<R: BufRead, W: Write> Asked<R, W> {
    /// Asks for one read. `None` when the answer is not one.
    fn ask(&self, addr: u64, len: usize) -> Option<Answer> {
        let mut output = self.output.borrow_mut();
        writeln!(output, "READ {addr:x} {len}").ok()?;
        output.flush().ok()?;
        let most = len.checked_mul(2)?.max("FAIL".len());
        let line = line(&mut *self.input.borrow_mut(), most)?;
        if line == "FAIL" {
            return Some(Answer::Fail);
        }
        let bytes = bytes(&line).filter(|bytes| bytes.len() == len)?;
        Some(Answer::Bytes(bytes))
    }
}

impl<R: BufRead, W: Write> Source for Asked<R, W> {
    fn read(&self, addr: u64, len: usize) -> Option<Vec<u8>> {
        if self.broken.get() {
            return None;
        }
        match self.ask(addr, len) {
            Some(Answer::Bytes(bytes)) => Some(bytes),
            Some(Answer::Fail) => None,
            None => {
                self.broken.set(true);
                None
            }
        }
    }

    fn image_base(&self) -> u64 {
        self.image_base
    }
}

/// The next line of `input`, without its end. `None` when it has no end, is
/// longer than `most` bytes, or is no text.
fn line(input: &mut impl BufRead, most: usize) -> Option<String> {
    // Two more bytes for the end of the line, which may be of either kind.
    let limit = u64::try_from(most).ok()?.checked_add(2)?;
    let mut line = String::new();
    input.take(limit).read_line(&mut line).ok()?;
    let line = line.strip_suffix('\n')?;
    Some(line.strip_suffix('\r').unwrap_or(line).to_string())
}

/// The bytes that `text` gives, two hexadecimal digits each.
fn bytes(text: &str) -> Option<Vec<u8>> {
    let digit = |digit: &u8| char::from(*digit).to_digit(16);
    let byte = |pair: &[u8]| match pair {
        [high, low] => u8::try_from(digit(high)? * 16 + digit(low)?).ok(),
        _ => None,
    };
    text.as_bytes().chunks(2).map(byte).collect()
}

/// The address in the first line, `image <address>`.
fn image(line: &str) -> Option<u64> {
    let address = line.strip_prefix("image ")?;
    let plain = address.bytes().all(|byte| byte.is_ascii_hexdigit());
    u64::from_str_radix(address, 16).ok().filter(|_| plain)
}

/// The whole talk. `None` when it went wrong.
fn talk(mut input: impl BufRead, output: impl Write) -> Option<()> {
    let image_base = image(&line(&mut input, "image ".len() + 16)?)?;
    let source = Asked {
        input: RefCell::new(input),
        output: RefCell::new(output),
        image_base,
        broken: Cell::new(false),
    };
    let result = look(&source).to_json().to_text()?;
    if source.broken.get() {
        return None;
    }
    let mut output = source.output.into_inner();
    writeln!(output, "RESULT {result}").ok()?;
    output.flush().ok()
}

fn main() -> ExitCode {
    match talk(io::stdin().lock(), io::stdout().lock()) {
        Some(()) => ExitCode::SUCCESS,
        None => ExitCode::FAILURE,
    }
}
