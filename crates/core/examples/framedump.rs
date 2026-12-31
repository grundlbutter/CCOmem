//! Shows the runs of frames that the search finds in bytes.
//!
//! Give it lines of hex text on standard input. For each line it prints one
//! line of JSON on standard output:
//!
//! ```text
//! $ echo "0a00e903 080110021803 0a00ea03 080110021803" | cargo run --quiet --example framedump
//! {"runs":[{"start":0,"frames":[[1001,"080110021803"],[1002,"080110021803"]]}]}
//! ```
//!
//! Each run says where it starts in the bytes, and gives its frames in the
//! order they lie: each as `[message number, payload]`, the payload as
//! lower-case hex text. Bytes without a run give `{"runs":[]}`.
//!
//! The search runs with its usual numbers: a run needs two frames, or it is
//! one frame alone with at least three fields. Every plausible message
//! number (1000 to 11999) may start a run. To let only some numbers start
//! one, give them as arguments:
//!
//! ```text
//! $ cargo run --quiet --example framedump -- 1001 1002
//! ```
//!
//! The hex text may be upper or lower case, with spaces between the bytes. A
//! line that is not hex text gives `{"error":"not hex"}`.
//!
//! The output has no spaces and always the same order, so the output for two
//! inputs, or of two programs, can be compared line by line.

use std::io::{self, BufRead, BufWriter, Write};
use std::process::ExitCode;

use ccomem_core::frames::{self, KnownNumbers};

fn main() -> ExitCode {
    let known = match known_from(std::env::args().skip(1)) {
        Ok(known) => known,
        Err(argument) => {
            eprintln!("framedump: \"{argument}\" is not a message number (0 to 65535)");
            return ExitCode::FAILURE;
        }
    };
    match run(io::stdin().lock(), io::stdout().lock(), &known) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("framedump: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The message numbers that may start a run: those given as arguments, or
/// every plausible one when none is given. An argument that is not a number
/// from 0 to 65535 is given back as the error.
fn known_from(arguments: impl Iterator<Item = String>) -> Result<KnownNumbers, String> {
    let mut known = KnownNumbers::new();
    let mut given = false;
    for argument in arguments {
        // Digits only: no sign, no spaces.
        let digits = !argument.is_empty() && argument.bytes().all(|byte| byte.is_ascii_digit());
        match argument.parse::<u16>() {
            Ok(number) if digits => known.insert(number),
            _ => return Err(argument),
        }
        given = true;
    }
    Ok(if given {
        known
    } else {
        KnownNumbers::plausible()
    })
}

/// Reads every line of `input` and writes one line of JSON for each.
fn run(input: impl BufRead, output: impl Write, known: &KnownNumbers) -> io::Result<()> {
    let mut output = BufWriter::new(output);
    for line in input.split(b'\n') {
        output.write_all(dump_line(&line?, known).as_bytes())?;
        output.write_all(b"\n")?;
    }
    output.flush()
}

/// The line of JSON for one line of input, without the line ending.
fn dump_line(line: &[u8], known: &KnownNumbers) -> String {
    let Some(bytes) = hex_bytes(line) else {
        return String::from(r#"{"error":"not hex"}"#);
    };
    let runs = frames::find_runs(&bytes, known, frames::MIN_RUN, frames::SINGLE_MIN_FIELDS);
    let mut json = String::from(r#"{"runs":["#);
    for (index, run) in runs.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str(&format!(r#"{{"start":{},"frames":["#, run.start));
        for (index, frame) in run.frames.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str(&format!(r#"[{},""#, frame.number));
            for byte in frame.payload {
                json.push_str(&format!("{byte:02x}"));
            }
            json.push_str(r#""]"#);
        }
        json.push_str("]}");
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
    use ccomem_core::pb::{self, Value};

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

    fn plausible() -> KnownNumbers {
        KnownNumbers::plausible()
    }

    fn arguments(words: &[&str]) -> impl Iterator<Item = String> {
        words
            .iter()
            .map(|word| word.to_string())
            .collect::<Vec<String>>()
            .into_iter()
    }

    /// Bytes as lower-case hex text, as the tool prints them.
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn frame(number: u16, payload: &[u8]) -> Vec<u8> {
        frames::frame_bytes(number, payload).expect("a payload that fits a frame")
    }

    /// A payload of three small fields: `08 01 10 02 18 03`.
    fn three_fields() -> Vec<u8> {
        pb::encode(&[
            (1, Value::Varint(1)),
            (2, Value::Varint(2)),
            (3, Value::Varint(3)),
        ])
    }

    fn run_on(input: &[u8], known: &KnownNumbers) -> String {
        let mut output = Vec::new();
        run(input, &mut output, known).expect("reading and writing memory cannot fail");
        String::from_utf8(output).expect("the output is ASCII")
    }

    #[test]
    fn two_frames_are_a_run() {
        // The line from the top of this file: number 1001 is e9 03, 1002 is
        // ea 03, and each frame is ten bytes long.
        let line = b"0a00e903 080110021803 0a00ea03 080110021803";
        assert_eq!(
            dump_line(line, &plausible()),
            r#"{"runs":[{"start":0,"frames":[[1001,"080110021803"],[1002,"080110021803"]]}]}"#
        );
        // The same bytes, built in the test.
        let built = [frame(1001, &three_fields()), frame(1002, &three_fields())].concat();
        assert_eq!(hex_bytes(line), Some(built));
    }

    #[test]
    fn a_run_says_where_it_starts() {
        let line = b"fffe fffe ff 0a00e903 080110021803 0a00ea03 080110021803 fffe";
        assert_eq!(
            dump_line(line, &plausible()),
            r#"{"runs":[{"start":5,"frames":[[1001,"080110021803"],[1002,"080110021803"]]}]}"#
        );
    }

    #[test]
    fn two_runs_come_in_the_order_they_lie() {
        // A frame of three fields alone, other bytes, then two frames of
        // one field each.
        let one_field = pb::encode(&[(1, Value::Varint(1_000_000_000))]);
        let bytes = [
            frame(2000, &three_fields()),
            vec![0xFF, 0xFE, 0xFF],
            frame(1500, &one_field),
            frame(11_999, &one_field),
        ]
        .concat();
        let expected = format!(
            r#"{{"runs":[{{"start":0,"frames":[[2000,"{three}"]]}},{{"start":13,"frames":[[1500,"{one}"],[11999,"{one}"]]}}]}}"#,
            three = hex(&three_fields()),
            one = hex(&one_field),
        );
        assert_eq!(dump_line(hex(&bytes).as_bytes(), &plausible()), expected);
    }

    #[test]
    fn bytes_without_a_run() {
        let none = r#"{"runs":[]}"#;
        assert_eq!(dump_line(b"", &plausible()), none);
        assert_eq!(dump_line(b"  \t", &plausible()), none);
        assert_eq!(dump_line(b"fffefffefffe", &plausible()), none);
        // One frame of one field alone is no run.
        assert_eq!(dump_line(b"0800e903 08011002", &plausible()), none);
        // Two frames with a number below the plausible ones (999 is e7 03).
        let line = b"0a00e703 080110021803 0a00e703 080110021803";
        assert_eq!(dump_line(line, &plausible()), none);
        // Two frames whose payload is not protobuf.
        let line = b"0a00e903 000000000000 0a00e903 000000000000";
        assert_eq!(dump_line(line, &plausible()), none);
    }

    #[test]
    fn numbers_given_as_arguments_are_the_only_ones_that_start_a_run() {
        let known = known_from(arguments(&["1002", "1003"])).expect("two numbers");
        assert_eq!(known.len(), 2);
        assert!(known.contains(1002) && known.contains(1003));
        // 1001 cannot start the run, so it starts at the second frame. The
        // third frame's number, 5000, is not given either, but it is
        // plausible and lies inside the run.
        let bytes = [
            frame(1001, &three_fields()),
            frame(1002, &three_fields()),
            frame(5000, &three_fields()),
        ]
        .concat();
        let expected = format!(
            r#"{{"runs":[{{"start":10,"frames":[[1002,"{three}"],[5000,"{three}"]]}}]}}"#,
            three = hex(&three_fields()),
        );
        assert_eq!(dump_line(hex(&bytes).as_bytes(), &known), expected);
        // Without arguments, the first frame starts it.
        let all = known_from(arguments(&[])).expect("no arguments");
        assert_eq!(all, plausible());
        assert!(dump_line(hex(&bytes).as_bytes(), &all).starts_with(r#"{"runs":[{"start":0,"#));
    }

    #[test]
    fn arguments_must_be_message_numbers() {
        let ends = known_from(arguments(&["0", "65535"])).expect("two numbers");
        assert!(ends.contains(0) && ends.contains(65_535));
        assert_eq!(ends.len(), 2);
        for bad in [
            "65536",
            "-1",
            "abc",
            "",
            "0x10",
            "1001,1002",
            "10 01",
            "1.5",
        ] {
            assert_eq!(
                known_from(arguments(&["1001", bad, "1002"])),
                Err(bad.to_string()),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn spaces_and_line_endings_around_bytes_do_not_matter() {
        let expected =
            r#"{"runs":[{"start":0,"frames":[[1001,"080110021803"],[1002,"080110021803"]]}]}"#;
        let lines: [&[u8]; 3] = [
            b"0A00E903 080110021803 0A00EA03 080110021803\r",
            b"  0a 00 e9 03 08 01 10 02 18 03 0a 00 ea 03 08 01 10 02 18 03  ",
            b"0a00e903\t080110021803\t0a00ea03\t080110021803",
        ];
        for line in lines {
            assert_eq!(dump_line(line, &plausible()), expected, "{line:?}");
        }
        // The same with no space at all.
        let packed: Vec<u8> = lines[1]
            .iter()
            .copied()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        assert_eq!(packed.len(), 40);
        assert_eq!(dump_line(&packed, &plausible()), expected);
    }

    #[test]
    fn lines_that_are_not_hex_text() {
        let not_hex = [
            &b"0"[..],
            b"0a0",
            b"0 a",
            b"zz",
            b"0x0a",
            b"0a,00",
            b"\xff\xfe",
            b"0a00e903 # a header",
        ];
        for line in not_hex {
            assert_eq!(
                dump_line(line, &plausible()),
                r#"{"error":"not hex"}"#,
                "{line:?}"
            );
        }
    }

    #[test]
    fn one_line_out_for_each_line_in() {
        let input = b"0a00e903 080110021803 0a00ea03 080110021803\n\nzz\nfffe\r\n0800e903 08011002";
        let expected = concat!(
            r#"{"runs":[{"start":0,"frames":[[1001,"080110021803"],[1002,"080110021803"]]}]}"#,
            "\n",
            r#"{"runs":[]}"#,
            "\n",
            r#"{"error":"not hex"}"#,
            "\n",
            r#"{"runs":[]}"#,
            "\n",
            r#"{"runs":[]}"#,
            "\n",
        );
        assert_eq!(run_on(input, &plausible()), expected);
        // No input, no output. A line ending at the very end adds no line.
        assert_eq!(run_on(b"", &plausible()), "");
        assert_eq!(run_on(b"fffe\n", &plausible()), "{\"runs\":[]}\n");
        assert_eq!(run_on(b"\n", &plausible()), "{\"runs\":[]}\n");
    }

    #[test]
    fn arbitrary_lines_never_panic() {
        let alphabet = b"0123456789abcdefABCDEF  \t\rgz,\xff";
        let pieces: [&[u8]; 6] = [
            b"0a00e903",
            b"0800ea03",
            b"080110021803",
            b"08011002",
            b"fffe",
            b" ",
        ];
        let mut dice = Dice(12_289);
        let known = plausible();
        let mut with_runs = 0_u32;
        let mut without = 0_u32;
        let mut not_hex = 0_u32;
        for _ in 0..20_000 {
            // Headers and payloads in any order, and now and then a
            // character that may be no hex digit.
            let mut line = Vec::new();
            for _ in 0..dice.below(10) {
                if dice.below(10) == 0 {
                    line.push(alphabet[dice.below(alphabet.len())]);
                } else {
                    line.extend(pieces[dice.below(pieces.len())]);
                }
            }
            let dumped = dump_line(&line, &known);
            assert!(dumped.is_ascii());
            assert!(!dumped.contains('\n'));
            if dumped == r#"{"error":"not hex"}"# {
                not_hex += 1;
            } else if dumped == r#"{"runs":[]}"# {
                without += 1;
            } else {
                assert!(dumped.starts_with(r#"{"runs":[{"start":"#), "{dumped}");
                assert!(dumped.ends_with(r#""]]}]}"#), "{dumped}");
                with_runs += 1;
            }
        }
        assert!(with_runs > 1_000, "only {with_runs} lines held a run");
        assert!(without > 1_000, "only {without} lines held no run");
        assert!(not_hex > 1_000, "only {not_hex} lines were not hex");
    }
}
