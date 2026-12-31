//! Shows what the reader makes of protobuf bytes.
//!
//! Give it lines of hex text on standard input. For each line it prints one
//! line of JSON on standard output:
//!
//! ```text
//! $ echo 0896011203616263 | cargo run --quiet --example pbdump
//! {"ok":true,"fields":[[1,0,150],[2,2,"616263"]]}
//! ```
//!
//! Each field is `[number, wire type, value]`. A varint or a fixed value is a
//! decimal number. A bytes value is lower-case hex text. Bytes that the
//! reader refuses give `{"ok":false}`. An empty line is a message with no
//! fields.
//!
//! The hex text may be upper or lower case, with spaces between the bytes. A
//! line that is not hex text gives `{"ok":false,"error":"not hex"}`.
//!
//! The output has no spaces and always the same order, so the output for two
//! inputs, or of two programs, can be compared line by line.

use std::io::{self, BufRead, BufWriter, Write};
use std::process::ExitCode;

use ccomem_core::pb::{self, Value};

fn main() -> ExitCode {
    match run(io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pbdump: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Reads every line of `input` and writes one line of JSON for each.
fn run(input: impl BufRead, output: impl Write) -> io::Result<()> {
    let mut output = BufWriter::new(output);
    for line in input.split(b'\n') {
        output.write_all(dump_line(&line?).as_bytes())?;
        output.write_all(b"\n")?;
    }
    output.flush()
}

/// The line of JSON for one line of input, without the line ending.
fn dump_line(line: &[u8]) -> String {
    let Some(bytes) = hex_bytes(line) else {
        return String::from(r#"{"ok":false,"error":"not hex"}"#);
    };
    let Ok(fields) = pb::fields(&bytes) else {
        return String::from(r#"{"ok":false}"#);
    };
    let mut json = String::from(r#"{"ok":true,"fields":["#);
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str(&format!("[{},{},", field.number, field.wire_type()));
        match field.value {
            Value::Varint(number) | Value::Fixed64(number) => json.push_str(&number.to_string()),
            Value::Fixed32(number) => json.push_str(&number.to_string()),
            Value::Bytes(bytes) => {
                json.push('"');
                for byte in bytes {
                    json.push_str(&format!("{byte:02x}"));
                }
                json.push('"');
            }
        }
        json.push(']');
    }
    json.push_str("]}");
    json
}

/// The bytes that a line of hex text stands for: two hex digits for a byte.
/// Spaces are allowed around the bytes, not inside one. `None` when the line
/// is anything else.
fn hex_bytes(line: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(line.len() / 2);
    let mut rest = line.iter().copied();
    while let Some(first) = rest.next() {
        if first.is_ascii_whitespace() {
            continue;
        }
        let high = hex_digit(first)?;
        let low = hex_digit(rest.next()?)?;
        bytes.push((high << 4) | low);
    }
    Some(bytes)
}

/// The value of one hex digit, upper or lower case.
fn hex_digit(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small generator of test input (xorshift). The same seed gives the
    /// same input on every run. The seed must not be 0.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// A number from 0 to `bound - 1`.
        fn below(&mut self, bound: usize) -> usize {
            ((self.roll() >> 11) % bound as u64) as usize
        }
    }

    fn run_on(input: &[u8]) -> String {
        let mut output = Vec::new();
        run(input, &mut output).expect("reading and writing memory cannot fail");
        String::from_utf8(output).expect("the output is ASCII")
    }

    #[test]
    fn a_varint_field() {
        assert_eq!(dump_line(b"089601"), r#"{"ok":true,"fields":[[1,0,150]]}"#);
    }

    #[test]
    fn every_kind_of_value() {
        // Field 1 varint 150, field 2 bytes "abc", field 3 fixed 32-bit,
        // field 4 fixed 64-bit.
        let line = b"0896011203616263 1d44332211 210807060504030201";
        assert_eq!(
            dump_line(line),
            r#"{"ok":true,"fields":[[1,0,150],[2,2,"616263"],[3,5,287454020],[4,1,72623859790382856]]}"#
        );
    }

    #[test]
    fn numbers_are_whole_decimal_numbers_up_to_the_largest() {
        assert_eq!(
            dump_line(b"08ffffffffffffffffff01"),
            r#"{"ok":true,"fields":[[1,0,18446744073709551615]]}"#
        );
        assert_eq!(
            dump_line(b"09ffffffffffffffff"),
            r#"{"ok":true,"fields":[[1,1,18446744073709551615]]}"#
        );
        assert_eq!(
            dump_line(b"0dffffffff"),
            r#"{"ok":true,"fields":[[1,5,4294967295]]}"#
        );
        assert_eq!(dump_line(b"0800"), r#"{"ok":true,"fields":[[1,0,0]]}"#);
        // The largest field number.
        assert_eq!(
            dump_line(b"f8ff0101"),
            r#"{"ok":true,"fields":[[4095,0,1]]}"#
        );
    }

    #[test]
    fn bytes_are_lower_case_hex_text() {
        assert_eq!(
            dump_line(b"0A04DEADBEEF"),
            r#"{"ok":true,"fields":[[1,2,"deadbeef"]]}"#
        );
        assert_eq!(dump_line(b"0a00"), r#"{"ok":true,"fields":[[1,2,""]]}"#);
        assert_eq!(
            dump_line(b"0a03000fa0"),
            r#"{"ok":true,"fields":[[1,2,"000fa0"]]}"#
        );
    }

    #[test]
    fn an_empty_line_is_a_message_with_no_fields() {
        assert_eq!(dump_line(b""), r#"{"ok":true,"fields":[]}"#);
        assert_eq!(dump_line(b"  \t"), r#"{"ok":true,"fields":[]}"#);
    }

    #[test]
    fn refused_bytes() {
        let refused = [
            &b"00"[..],                  // field number 0
            b"08",                       // no value
            b"0b",                       // wire type 3
            b"0a05616263",               // length past the end
            b"0d010203",                 // fixed 32-bit value cut short
            b"080180",                   // half a key after a good field
            b"08ffffffffffffffffffff01", // varint longer than ten bytes
        ];
        for line in refused {
            assert_eq!(dump_line(line), r#"{"ok":false}"#, "{line:?}");
        }
    }

    #[test]
    fn spaces_and_line_endings_around_bytes_do_not_matter() {
        let expected = r#"{"ok":true,"fields":[[1,0,150]]}"#;
        assert_eq!(dump_line(b"08 96 01"), expected);
        assert_eq!(dump_line(b"  089601  "), expected);
        assert_eq!(dump_line(b"089601\r"), expected);
        assert_eq!(dump_line(b"08\t9601"), expected);
        assert_eq!(dump_line(b"08 96 01 \r"), expected);
    }

    #[test]
    fn lines_that_are_not_hex_text() {
        let not_hex = [
            &b"0"[..],
            b"089",
            b"0 8",
            b"089601120361626 3",
            b"zz",
            b"0x08",
            b"08,96",
            b"08 96 0",
            b"\xff\xfe",
            b"089601 # field 1",
        ];
        for line in not_hex {
            assert_eq!(
                dump_line(line),
                r#"{"ok":false,"error":"not hex"}"#,
                "{line:?}"
            );
        }
    }

    #[test]
    fn hex_bytes_reads_both_cases() {
        assert_eq!(hex_bytes(b"00ff10aB"), Some(vec![0x00, 0xFF, 0x10, 0xAB]));
        assert_eq!(hex_bytes(b"09 AF af"), Some(vec![0x09, 0xAF, 0xAF]));
        assert_eq!(hex_bytes(b""), Some(Vec::new()));
        assert_eq!(hex_bytes(b"g0"), None);
        assert_eq!(hex_bytes(b"G0"), None);
        assert_eq!(hex_bytes(b"0g"), None);
        assert_eq!(hex_bytes(b"/0"), None);
        assert_eq!(hex_bytes(b":0"), None);
        assert_eq!(hex_bytes(b"@0"), None);
        assert_eq!(hex_bytes(b"`0"), None);
    }

    #[test]
    fn one_line_out_for_each_line_in() {
        let input = b"089601\n\nzz\n00\r\n0a03616263";
        let expected = concat!(
            r#"{"ok":true,"fields":[[1,0,150]]}"#,
            "\n",
            r#"{"ok":true,"fields":[]}"#,
            "\n",
            r#"{"ok":false,"error":"not hex"}"#,
            "\n",
            r#"{"ok":false}"#,
            "\n",
            r#"{"ok":true,"fields":[[1,2,"616263"]]}"#,
            "\n",
        );
        assert_eq!(run_on(input), expected);
        // No input, no output. A line ending at the very end adds no line.
        assert_eq!(run_on(b""), "");
        assert_eq!(run_on(b"0800\n"), "{\"ok\":true,\"fields\":[[1,0,0]]}\n");
        assert_eq!(run_on(b"\n"), "{\"ok\":true,\"fields\":[]}\n");
    }

    #[test]
    fn arbitrary_lines_never_panic() {
        let alphabet = b"0123456789abcdefABCDEF  \t\rgz,\xff";
        let mut dice = Dice(4_095);
        let mut good = 0_u32;
        let mut refused = 0_u32;
        let mut not_hex = 0_u32;
        for _ in 0..20_000 {
            let length = dice.below(40);
            let line: Vec<u8> = (0..length)
                .map(|_| {
                    // Mostly hex digits, so that many lines are hex text.
                    if dice.below(12) == 0 {
                        alphabet[dice.below(alphabet.len())]
                    } else {
                        alphabet[dice.below(16)]
                    }
                })
                .collect();
            let dumped = dump_line(&line);
            assert!(dumped.is_ascii());
            assert!(!dumped.contains('\n'));
            if dumped.starts_with(r#"{"ok":true,"fields":["#) {
                assert!(dumped.ends_with("]}"));
                // Count the messages that have a field: an empty line is a
                // message too, but it says little.
                good += u32::from(dumped.contains("[["));
            } else if dumped == r#"{"ok":false}"# {
                refused += 1;
            } else {
                assert_eq!(dumped, r#"{"ok":false,"error":"not hex"}"#);
                not_hex += 1;
            }
        }
        assert!(good > 100, "only {good} lines were messages with a field");
        assert!(refused > 1_000, "only {refused} lines were refused");
        assert!(not_hex > 1_000, "only {not_hex} lines were not hex");
    }
}
