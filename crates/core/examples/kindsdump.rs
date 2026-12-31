//! Shows which events the reader makes of the game's messages.
//!
//! Give it lines on standard input. A line is the number of a message and
//! then its payload as hex text:
//!
//! ```text
//! $ echo "1009 10bc1e2809" | cargo run --quiet --example kindsdump
//! {"event":"warehouse_gold","amount":3900}
//! ```
//!
//! For each event it prints one line of JSON on standard output, and nothing
//! else. A message that gives no event prints nothing. Most messages give
//! none: only five kinds are looked into.
//!
//! Message 1017 is read for the own character only. A line `own <uid>` says
//! which character that is, for all the lines after it. A line `own` with no
//! id says that it is not known, as it is at the start.
//!
//! The lines of JSON, with invented numbers:
//!
//! ```text
//! {"event":"warehouse_listed","capacity":80,"items":[<item>,<item>]}
//! {"event":"warehouse_deposit","uid":7,"item":<item>}
//! {"event":"warehouse_withdraw","uid":7}
//! {"event":"warehouse_gold","amount":3900}
//! {"event":"bag_item_gone","uid":7}
//! {"event":"silver","amount":3900}
//! {"event":"dialog_begins"}
//! {"event":"dialog_ends"}
//! {"event":"bank_menu"}
//! {"event":"bank_count","which":"meteors","total":3580}
//! {"event":"bank_said","which":"dragonballs","total":46}
//! {"event":"compose_bank","amounts":[[111,0],[113,25],<19 more pairs>]}
//! ```
//!
//! An `<item>` is
//! `{"uid":7,"type":9,"plus":0,"dura":0,"max_dura":0,"socket1":0,"socket2":0,"enchant":0}`.
//! A capacity that is not known and an item that is not there are `null`.
//! The amounts of the Compose Bank are 21 pairs of a category and its
//! amount, always the same categories in the same order.
//!
//! Every value is a whole decimal number, up to the largest that 64 bits
//! hold, or one of the two names of a treasure. No text of a message is ever
//! printed. The output has no spaces and always the same order of keys, so
//! the output for two inputs, or of two programs, can be compared line by
//! line.
//!
//! The hex text may be upper or lower case, with spaces between the bytes.
//! An empty line is skipped. A line that is neither of the two kinds prints
//! nothing, and the lines after it are read as before. When there was such a
//! line, or when the output could not be written, the program ends with a
//! failure. It prints nothing about that either.

use std::io::{self, BufRead, BufWriter, Write};
use std::process::ExitCode;

use ccomem_core::kinds::{self, Event, ItemRec, Treasure};

fn main() -> ExitCode {
    // Nothing but events is ever printed. That a line was not understood, or
    // that the output could not be written, shows only in how the program
    // ends.
    match run(io::stdin().lock(), io::stdout().lock()) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) | Err(_) => ExitCode::FAILURE,
    }
}

/// What one line of input says.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    /// Nothing: the line is empty.
    Empty,
    /// Who the own character is from here on, or that it is not known.
    Own(Option<u64>),
    /// One message: its number and its payload.
    Message(u32, Vec<u8>),
}

/// Reads every line of `input` and writes one line of JSON for each event.
/// Gives the number of lines that were not understood.
fn run(input: impl BufRead, output: impl Write) -> io::Result<u64> {
    let mut output = BufWriter::new(output);
    let mut own_uid = None;
    let mut not_understood = 0_u64;
    for line in input.split(b'\n') {
        match read_line(&line?) {
            Some(Line::Empty) => {}
            Some(Line::Own(uid)) => own_uid = uid,
            Some(Line::Message(number, payload)) => {
                for event in kinds::event(number, &payload, own_uid) {
                    output.write_all(json(&event).as_bytes())?;
                    output.write_all(b"\n")?;
                }
            }
            None => not_understood += 1,
        }
    }
    output.flush()?;
    Ok(not_understood)
}

/// What one line of input says, without its line ending. `None` for a line
/// that is not understood.
fn read_line(line: &[u8]) -> Option<Line> {
    let line = line.trim_ascii();
    if line.is_empty() {
        return Some(Line::Empty);
    }
    let end_of_word = line
        .iter()
        .position(u8::is_ascii_whitespace)
        .unwrap_or(line.len());
    let (word, rest) = line.split_at_checked(end_of_word)?;
    let rest = rest.trim_ascii();
    if word == b"own" {
        if rest.is_empty() {
            return Some(Line::Own(None));
        }
        return Some(Line::Own(Some(decimal(rest)?)));
    }
    let number = u32::try_from(decimal(word)?).ok()?;
    Some(Line::Message(number, hex_bytes(rest)?))
}

/// A whole number that is written with decimal digits only. `None` for
/// anything else, and for a number that 64 bits do not hold.
fn decimal(digits: &[u8]) -> Option<u64> {
    if digits.is_empty() {
        return None;
    }
    digits.iter().try_fold(0_u64, |number, &byte| {
        let digit = char::from(byte).to_digit(10)?;
        number.checked_mul(10)?.checked_add(u64::from(digit))
    })
}

/// The bytes that hex text stands for: two hex digits for a byte. Spaces are
/// allowed around the bytes, not inside one. `None` when the text is
/// anything else.
fn hex_bytes(text: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 2);
    let mut rest = text.iter().copied();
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

/// The line of JSON for one event, without the line ending.
fn json(event: &Event) -> String {
    match event {
        Event::WarehouseListed { capacity, items } => {
            let capacity = capacity.map_or_else(|| String::from("null"), |known| known.to_string());
            let items: Vec<String> = items.iter().map(item_json).collect();
            format!(
                r#"{{"event":"warehouse_listed","capacity":{capacity},"items":[{}]}}"#,
                items.join(",")
            )
        }
        Event::WarehouseDeposit { uid, item } => {
            let item = item
                .as_ref()
                .map_or_else(|| String::from("null"), item_json);
            format!(r#"{{"event":"warehouse_deposit","uid":{uid},"item":{item}}}"#)
        }
        Event::WarehouseWithdraw { uid } => {
            format!(r#"{{"event":"warehouse_withdraw","uid":{uid}}}"#)
        }
        Event::WarehouseGold { amount } => {
            format!(r#"{{"event":"warehouse_gold","amount":{amount}}}"#)
        }
        Event::BagItemGone { uid } => format!(r#"{{"event":"bag_item_gone","uid":{uid}}}"#),
        Event::Silver { amount } => format!(r#"{{"event":"silver","amount":{amount}}}"#),
        Event::DialogBegins => String::from(r#"{"event":"dialog_begins"}"#),
        Event::DialogEnds => String::from(r#"{"event":"dialog_ends"}"#),
        Event::BankMenu => String::from(r#"{"event":"bank_menu"}"#),
        Event::BankCount { which, total } => format!(
            r#"{{"event":"bank_count","which":"{}","total":{total}}}"#,
            treasure_name(*which)
        ),
        Event::BankSaid { which, total } => format!(
            r#"{{"event":"bank_said","which":"{}","total":{total}}}"#,
            treasure_name(*which)
        ),
        Event::ComposeBank { amounts } => {
            let pairs: Vec<String> = amounts
                .iter()
                .map(|(category, amount)| format!("[{category},{amount}]"))
                .collect();
            format!(
                r#"{{"event":"compose_bank","amounts":[{}]}}"#,
                pairs.join(",")
            )
        }
    }
}

/// One item as JSON.
fn item_json(item: &ItemRec) -> String {
    format!(
        concat!(
            r#"{{"uid":{},"type":{},"plus":{},"dura":{},"max_dura":{},"#,
            r#""socket1":{},"socket2":{},"enchant":{}}}"#
        ),
        item.uid,
        item.kind,
        item.plus,
        item.dura,
        item.max_dura,
        item.socket1,
        item.socket2,
        item.enchant
    )
}

/// The name that the output has for a treasure.
fn treasure_name(which: Treasure) -> &'static str {
    match which {
        Treasure::Meteors => "meteors",
        Treasure::DragonBalls => "dragonballs",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ccomem_core::pb::{self, Value};

    /// The own character of these tests, and somebody else.
    const ALPHA: u64 = 1_000_001;
    const BRAVO: u64 = 1_000_002;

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

    /// Bytes as lower-case hex text.
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// A line of input for one message.
    fn line(number: u32, fields: &[(u32, Value<'_>)]) -> String {
        format!("{number} {}\n", hex(&pb::encode(fields)))
    }

    /// The output for some input, and how many lines were not understood.
    fn run_on(input: &str) -> (String, u64) {
        let mut output = Vec::new();
        let not_understood =
            run(input.as_bytes(), &mut output).expect("reading and writing memory cannot fail");
        let output = String::from_utf8(output).expect("the output is ASCII");
        (output, not_understood)
    }

    /// The output for input in which every line is understood.
    fn dump(input: &str) -> String {
        let (output, not_understood) = run_on(input);
        assert_eq!(not_understood, 0, "{input}");
        output
    }

    /// An item record with every field: uid 7, type 9, and so on.
    fn full_record() -> Vec<u8> {
        pb::encode(&[
            (1, Value::Varint(7)),
            (2, Value::Varint(9)),
            (4, Value::Varint(31)),
            (5, Value::Varint(22)),
            (8, Value::Varint(5)),
            (10, Value::Varint(2_995)),
            (11, Value::Varint(4_200)),
            (12, Value::Varint(14)),
        ])
    }

    const FULL_ITEM: &str = concat!(
        r#"{"uid":7,"type":9,"plus":5,"dura":2995,"max_dura":4200,"#,
        r#""socket1":31,"socket2":22,"enchant":14}"#
    );

    const PLAIN_ITEM: &str = concat!(
        r#"{"uid":8,"type":10,"plus":0,"dura":0,"max_dura":0,"#,
        r#""socket1":0,"socket2":0,"enchant":0}"#
    );

    /// One record of message 1017.
    fn attribute(who: u64, which: u64, value: u64) -> Vec<u8> {
        pb::encode(&[
            (1, Value::Varint(who)),
            (2, Value::Varint(which)),
            (3, Value::Varint(value)),
        ])
    }

    /// A line of input with what an NPC says.
    fn says(words: &str) -> String {
        line(
            2032,
            &[(6, Value::Varint(1)), (7, Value::Bytes(words.as_bytes()))],
        )
    }

    #[test]
    fn the_example_of_the_header() {
        // Field 2 is 3,900 and field 5 is 9: the gold of the warehouse.
        assert_eq!(
            dump("1009 10bc1e2809\n"),
            "{\"event\":\"warehouse_gold\",\"amount\":3900}\n"
        );
    }

    #[test]
    fn a_warehouse_list() {
        let full = full_record();
        let plain = pb::encode(&[(1, Value::Varint(8)), (2, Value::Varint(10))]);
        let input = line(
            1102,
            &[
                (2, Value::Varint(1)),
                (5, Value::Bytes(&full)),
                (5, Value::Bytes(&plain)),
                (6, Value::Varint(80)),
            ],
        );
        assert_eq!(
            dump(&input),
            format!(
                "{{\"event\":\"warehouse_listed\",\"capacity\":80,\"items\":[{FULL_ITEM},{PLAIN_ITEM}]}}\n"
            )
        );
        // No capacity and no items.
        assert_eq!(
            dump(&line(1102, &[(2, Value::Varint(1))])),
            "{\"event\":\"warehouse_listed\",\"capacity\":null,\"items\":[]}\n"
        );
    }

    #[test]
    fn a_deposit_and_a_withdrawal() {
        let full = full_record();
        let deposit = line(
            1102,
            &[
                (2, Value::Varint(2)),
                (4, Value::Varint(7)),
                (5, Value::Bytes(&full)),
            ],
        );
        assert_eq!(
            dump(&deposit),
            format!("{{\"event\":\"warehouse_deposit\",\"uid\":7,\"item\":{FULL_ITEM}}}\n")
        );
        let bare = line(1102, &[(2, Value::Varint(2)), (4, Value::Varint(7))]);
        assert_eq!(
            dump(&bare),
            "{\"event\":\"warehouse_deposit\",\"uid\":7,\"item\":null}\n"
        );
        let withdrawal = line(1102, &[(2, Value::Varint(3)), (4, Value::Varint(7))]);
        assert_eq!(
            dump(&withdrawal),
            "{\"event\":\"warehouse_withdraw\",\"uid\":7}\n"
        );
    }

    #[test]
    fn gold_and_an_item_gone_from_the_bag() {
        let gold = line(1009, &[(2, Value::Varint(250_000)), (5, Value::Varint(9))]);
        assert_eq!(
            dump(&gold),
            "{\"event\":\"warehouse_gold\",\"amount\":250000}\n"
        );
        let gone = line(1009, &[(1, Value::Varint(77)), (5, Value::Varint(3))]);
        assert_eq!(dump(&gone), "{\"event\":\"bag_item_gone\",\"uid\":77}\n");
    }

    #[test]
    fn silver_needs_an_own_line() {
        let alphas = attribute(ALPHA, 5, 730_120);
        let bravos = attribute(BRAVO, 5, 99);
        let message = line(
            1017,
            &[(1, Value::Bytes(&alphas)), (1, Value::Bytes(&bravos))],
        );
        let alpha_line = "{\"event\":\"silver\",\"amount\":730120}\n";
        let bravo_line = "{\"event\":\"silver\",\"amount\":99}\n";

        // At the start nobody is the own character.
        assert_eq!(dump(&message), "");
        assert_eq!(dump(&format!("own {ALPHA}\n{message}")), alpha_line);
        assert_eq!(dump(&format!("own {BRAVO}\n{message}")), bravo_line);
        // An own line holds until the next one. A bare one takes it back.
        let input =
            format!("{message}own {ALPHA}\n{message}{message}own {BRAVO}\n{message}own\n{message}");
        assert_eq!(
            dump(&input),
            format!("{alpha_line}{alpha_line}{bravo_line}")
        );
        // Spaces around the id do not matter.
        assert_eq!(dump(&format!("  own \t {ALPHA} \r\n{message}")), alpha_line);
    }

    #[test]
    fn one_line_for_each_event() {
        let first = attribute(ALPHA, 5, 10);
        let other = attribute(ALPHA, 1, 20);
        let second = attribute(ALPHA, 5, 30);
        let message = line(
            1017,
            &[
                (1, Value::Bytes(&first)),
                (1, Value::Bytes(&other)),
                (1, Value::Bytes(&second)),
            ],
        );
        assert_eq!(
            dump(&format!("own {ALPHA}\n{message}")),
            "{\"event\":\"silver\",\"amount\":10}\n{\"event\":\"silver\",\"amount\":30}\n"
        );
    }

    #[test]
    fn a_dialog() {
        let begins = line(2032, &[(5, Value::Varint(255)), (6, Value::Varint(200))]);
        let ends = line(2032, &[(5, Value::Varint(255)), (6, Value::Varint(100))]);
        let input = [
            begins,
            says("You may deposit an unlimited amount of Meteors and DragonBalls."),
            says("Meteors: 3,580"),
            says("DragonBalls: 46"),
            says("You have withdrawn 20 Meteors. You have 3,560 left."),
            says("Come back when you have more."),
            ends,
        ]
        .concat();
        let expected = concat!(
            "{\"event\":\"dialog_begins\"}\n",
            "{\"event\":\"bank_menu\"}\n",
            "{\"event\":\"bank_count\",\"which\":\"meteors\",\"total\":3580}\n",
            "{\"event\":\"bank_count\",\"which\":\"dragonballs\",\"total\":46}\n",
            "{\"event\":\"bank_said\",\"which\":\"meteors\",\"total\":3560}\n",
            "{\"event\":\"dialog_ends\"}\n",
        );
        assert_eq!(dump(&input), expected);
    }

    #[test]
    fn no_text_of_a_message_is_printed() {
        let lines = [
            says("You may deposit an unlimited amount of Meteors and DragonBalls."),
            says("Meteors: 3,580"),
            says("You have 46 DragonBalls. How many would you like to withdraw?"),
            says("You have deposited 2 DragonBalls. You now have 48 in total."),
            says("Alpha told Bravo where Charlie went."),
        ];
        let output = dump(&lines.concat());
        assert_eq!(output.lines().count(), 4);
        for word in [
            "You",
            "deposit",
            "Meteors",
            "DragonBalls",
            "Alpha",
            "Charlie",
            "How",
        ] {
            assert!(!output.contains(word), "{word} in {output}");
        }
    }

    #[test]
    fn the_compose_bank() {
        let some = pb::encode(&[(1, Value::Varint(113)), (2, Value::Varint(25))]);
        let more = pb::encode(&[(1, Value::Varint(900)), (2, Value::Varint(4))]);
        let input = line(
            7015,
            &[
                (1, Value::Varint(1)),
                (2, Value::Bytes(&some)),
                (2, Value::Bytes(&more)),
            ],
        );
        let expected = concat!(
            "{\"event\":\"compose_bank\",\"amounts\":[",
            "[111,0],[113,25],[114,0],[117,0],[118,0],[120,0],[121,0],",
            "[130,0],[131,0],[132,0],[133,0],[134,0],[150,0],[151,0],[152,0],",
            "[160,0],[421,0],[444,0],[500,0],[555,0],[900,4]]}\n",
        );
        assert_eq!(dump(&input), expected);
    }

    #[test]
    fn numbers_up_to_the_largest() {
        let record = pb::encode(&[(1, Value::Varint(u64::MAX)), (2, Value::Varint(u64::MAX))]);
        let input = line(
            1102,
            &[
                (2, Value::Varint(2)),
                (4, Value::Varint(u64::MAX)),
                (5, Value::Bytes(&record)),
            ],
        );
        let largest = "18446744073709551615";
        assert_eq!(
            dump(&input),
            format!(
                concat!(
                    "{{\"event\":\"warehouse_deposit\",\"uid\":{0},\"item\":",
                    "{{\"uid\":{0},\"type\":{0},\"plus\":0,\"dura\":0,\"max_dura\":0,",
                    "\"socket1\":0,\"socket2\":0,\"enchant\":0}}}}\n"
                ),
                largest
            )
        );
    }

    #[test]
    fn messages_that_give_no_event_print_nothing() {
        let gold = [(2, Value::Varint(12)), (5, Value::Varint(9))];
        let input = [
            // Other numbers, with a payload that is an event under 1009.
            line(1008, &gold),
            line(1010, &gold),
            line(0, &gold),
            line(u32::MAX, &gold),
            // Another action.
            line(1009, &[(2, Value::Varint(12)), (5, Value::Varint(4))]),
            // No payload at all, and one that is not protobuf.
            String::from("1009\n"),
            String::from("1009 \n"),
            String::from("1009 ff\n"),
            // Empty lines.
            String::from("\n"),
            String::from("  \t\r\n"),
        ]
        .concat();
        assert_eq!(dump(&input), "");
        // The same payload under its own number is an event.
        assert_eq!(dump(&line(1009, &gold)).lines().count(), 1);
    }

    #[test]
    fn hex_text_in_both_cases_and_with_spaces() {
        let expected = "{\"event\":\"warehouse_gold\",\"amount\":3900}\n";
        for input in [
            "1009 10BC1E2809\n",
            "1009 10 bc 1e 28 09\n",
            "1009\t10bc1e2809\r\n",
            "  1009   10bc 1E28 09  \n",
            "1009 10bc1e2809",
        ] {
            assert_eq!(dump(input), expected, "{input:?}");
        }
    }

    #[test]
    fn lines_that_are_not_understood() {
        let not_understood = [
            "x",
            "1009 1",
            "1009 10bc1e280",
            "1009 1 0bc1e2809",
            "1009 zz",
            "1009 0x10",
            "1009,10bc1e2809",
            "10bc1e2809",
            "-1009 10bc1e2809",
            "+1009 10bc1e2809",
            "1009.0 10bc1e2809",
            "4294967296 10bc1e2809",
            "99999999999999999999999 10bc1e2809",
            "own x",
            "own -5",
            "own 1 2",
            "own 18446744073709551616",
            "owner 5",
            "Own 5",
            "\u{661}009 10bc1e2809",
        ];
        for input in not_understood {
            assert_eq!(read_line(input.as_bytes()), None, "{input:?}");
            assert_eq!(run_on(input), (String::new(), 1), "{input:?}");
        }
        // Such a line changes nothing for the lines around it.
        let (output, count) = run_on("own 5\nzz\n1009 10bc1e2809\nown x\n\n1009 zz\n");
        assert_eq!(output, "{\"event\":\"warehouse_gold\",\"amount\":3900}\n");
        assert_eq!(count, 3);
    }

    #[test]
    fn what_a_line_says() {
        assert_eq!(read_line(b""), Some(Line::Empty));
        assert_eq!(read_line(b" \t\r"), Some(Line::Empty));
        assert_eq!(read_line(b"own"), Some(Line::Own(None)));
        assert_eq!(read_line(b"own 0"), Some(Line::Own(Some(0))));
        assert_eq!(read_line(b"own 1000001\r"), Some(Line::Own(Some(ALPHA))));
        assert_eq!(
            read_line(b"own 18446744073709551615"),
            Some(Line::Own(Some(u64::MAX)))
        );
        assert_eq!(read_line(b"7015"), Some(Line::Message(7015, Vec::new())));
        assert_eq!(
            read_line(b"0 00ff"),
            Some(Line::Message(0, vec![0x00, 0xFF]))
        );
        assert_eq!(
            read_line(b"4294967295 0A"),
            Some(Line::Message(u32::MAX, vec![0x0A]))
        );
        assert_eq!(
            read_line(b"0002032 0a"),
            Some(Line::Message(2032, vec![0x0A]))
        );
    }

    #[test]
    fn arbitrary_lines_never_panic() {
        let alphabet = b"0123456789abcdefABCDEF  \townz,-\r\n\xff";
        let numbers = [
            "1102 ", "1009 ", "1017 ", "2032 ", "7015 ", "own ", "5 ", "",
        ];
        let record = full_record();
        let alphas = attribute(ALPHA, 5, 730_120);
        let pair = pb::encode(&[(1, Value::Varint(113)), (2, Value::Varint(25))]);
        // Lines that give events as they are.
        let good = [
            line(1102, &[(2, Value::Varint(1)), (5, Value::Bytes(&record))]),
            line(1102, &[(2, Value::Varint(3)), (4, Value::Varint(7))]),
            line(1009, &[(2, Value::Varint(12)), (5, Value::Varint(9))]),
            format!("own {ALPHA}\n{}", line(1017, &[(1, Value::Bytes(&alphas))])),
            says("Meteors: 3,580"),
            line(2032, &[(5, Value::Varint(255)), (6, Value::Varint(200))]),
            line(7015, &[(2, Value::Bytes(&pair))]),
        ];
        let mut dice = Dice(7_015);
        let mut with_events = 0_u32;
        let mut refused = 0_u32;
        for round in 0..20_000 {
            let mut input = Vec::new();
            if round % 2 == 0 {
                // A good line with a few characters changed.
                input.extend(good[dice.below(good.len())].as_bytes());
                for _ in 0..dice.below(3) {
                    let at = dice.below(input.len());
                    input[at] = alphabet[dice.below(alphabet.len())];
                }
            } else {
                input.extend(numbers[dice.below(numbers.len())].as_bytes());
                for _ in 0..dice.below(40) {
                    // Mostly hex digits, so that many lines are hex text.
                    let pick = if dice.below(12) == 0 {
                        dice.below(alphabet.len())
                    } else {
                        dice.below(16)
                    };
                    input.push(alphabet[pick]);
                }
            }
            let mut output = Vec::new();
            let count = run(&input[..], &mut output).expect("memory cannot fail");
            assert!(output.is_ascii());
            for dumped in output.split(|&byte| byte == b'\n') {
                if !dumped.is_empty() {
                    assert!(dumped.starts_with(b"{\"event\":\""));
                    assert!(dumped.ends_with(b"}"));
                }
            }
            with_events += u32::from(!output.is_empty());
            refused += u32::from(count > 0);
        }
        assert!(with_events > 1_000, "only {with_events} inputs gave events");
        assert!(refused > 1_000, "only {refused} inputs were not understood");
    }
}
