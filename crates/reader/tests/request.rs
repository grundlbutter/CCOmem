//! Reading a request. Each rule of `docs/LOCAL-API.md` has a request here that keeps it and
//! one that breaks it.

use ccomem_reader::json::ErrorWord;
use ccomem_reader::request::{parse, Range, Request, MAX_RANGES, MAX_READ, MAX_READ_MANY};

/// The request that a text is read as.
#[track_caller]
fn read(text: &str) -> Request {
    match parse(text.as_bytes()) {
        Ok(request) => request,
        Err(bad) => panic!("{text:?} was refused: {bad:?}"),
    }
}

/// The error word that bytes are refused with.
#[track_caller]
fn refused(bytes: &[u8]) -> ErrorWord {
    match parse(bytes) {
        Ok(request) => panic!(
            "{:?} was read as {request:?}",
            bytes.escape_ascii().to_string()
        ),
        Err(bad) => {
            // What is said back is fixed text in plain words, which needs no escaping.
            assert!(bad.msg.len() > 10, "{:?}", bad.msg);
            let plain = |byte: u8| byte.is_ascii_alphanumeric() || b" ,:".contains(&byte);
            assert!(bad.msg.bytes().all(plain), "{:?}", bad.msg);
            bad.word
        }
    }
}

#[track_caller]
fn bad(text: &str) {
    assert_eq!(refused(text.as_bytes()), ErrorWord::BadRequest, "{text:?}");
}

#[track_caller]
fn too_large(text: &str) {
    assert_eq!(refused(text.as_bytes()), ErrorWord::TooLarge, "{text:?}");
}

#[track_caller]
fn unknown(text: &str) {
    assert_eq!(refused(text.as_bytes()), ErrorWord::UnknownOp, "{text:?}");
}

/// The request `read_many` for one process and these ranges.
fn read_many(ranges: &[(u64, u32)]) -> String {
    let mut text = format!("read_many 1234 {}", ranges.len());
    for (addr, len) in ranges {
        text.push_str(&format!(" {addr:x} {len}"));
    }
    text
}

#[test]
fn every_operation_is_read() {
    assert_eq!(read("info"), Request::Info);
    assert_eq!(read("clients"), Request::Clients);
    assert_eq!(read("book"), Request::Book);
    assert_eq!(read("skip 1000001"), Request::Skip { uid: 1_000_001 });
    assert_eq!(read("unskip 1000001"), Request::Unskip { uid: 1_000_001 });
    assert_eq!(read("procs"), Request::Procs);
    assert_eq!(read("regions 1234"), Request::Regions { pid: 1234 });
    assert_eq!(
        read("read 1234 7ff6a0001000 64"),
        Request::Read {
            pid: 1234,
            addr: 0x7ff6_a000_1000,
            len: 64
        }
    );
    assert_eq!(
        read("read_many 1234 2 7ff6a0001000 64 10 8"),
        Request::ReadMany {
            pid: 1234,
            ranges: vec![
                Range {
                    addr: 0x7ff6_a000_1000,
                    len: 64
                },
                Range { addr: 0x10, len: 8 },
            ],
        }
    );
}

#[test]
fn a_request_is_ascii_text() {
    read("info");
    // Bytes above the ASCII range: a letter of UTF-8, of Latin-1, and what is no text at all.
    assert_eq!(refused("inf\u{f6}".as_bytes()), ErrorWord::BadRequest);
    assert_eq!(refused(b"inf\xf6"), ErrorWord::BadRequest);
    assert_eq!(refused(b"\xff\xfe\xfd"), ErrorWord::BadRequest);
    assert_eq!(refused(b"info\x80"), ErrorWord::BadRequest);
    // A digit that is not an ASCII digit, and a space that is not the ASCII space.
    assert_eq!(refused("skip \u{ff15}".as_bytes()), ErrorWord::BadRequest);
    assert_eq!(refused("skip\u{a0}5".as_bytes()), ErrorWord::BadRequest);
    // ASCII that is not text: a line ending, a tab, a zero, and the last one of the range.
    for end in ["\n", "\r\n", "\r", "\t", "\0", "\x7f", "\x1b"] {
        bad(&format!("info{end}"));
        bad(&format!("{end}info"));
        bad(&format!("skip{end}5"));
        bad(&format!("skip 5{end}"));
    }
    // Also when the word is not an operation: what is not text is not looked at further.
    assert_eq!(refused(b"nothing\n"), ErrorWord::BadRequest);
}

#[test]
fn words_are_set_apart_by_single_spaces() {
    read("skip 5");
    bad("skip  5");
    bad("read 1234  7ff6a0001000 64");
    bad("read 1234 7ff6a0001000  64");
    // No space before the first word and none after the last.
    bad(" info");
    bad("info ");
    bad(" skip 5");
    bad("skip 5 ");
    bad(" ");
    bad("  ");
    // A request of nothing has no operation.
    bad("");
}

#[test]
fn an_unknown_word_is_an_unknown_operation() {
    for text in [
        "nothing",
        "nothing 1 2 3",
        "INFO",
        "Info",
        "inf",
        "infos",
        "info_",
        "read_man",
        "readmany 1 1 0 1",
        "read-many 1 1 0 1",
        "write 1234 7ff6a0001000 64",
        "help",
        "?",
        "0",
        "1234",
    ] {
        unknown(text);
    }
}

#[test]
fn an_operation_has_its_own_arguments() {
    for text in [
        "info 1",
        "clients 1",
        "book 1",
        "procs 1",
        "skip",
        "skip 1 2",
        "unskip",
        "unskip 1 2",
        "regions",
        "regions 1 2",
        "where",
        "where 1 2",
        "read",
        "read 1234",
        "read 1234 7ff6a0001000",
        "read 1234 7ff6a0001000 64 1",
        "read_many",
        "read_many 1234",
        "read_many 1234 1",
        "read_many 1234 1 7ff6a0001000",
    ] {
        bad(text);
    }
}

#[test]
fn a_number_is_decimal_and_plain() {
    assert_eq!(read("regions 1234"), Request::Regions { pid: 1234 });
    // No sign.
    bad("regions +1234");
    bad("regions -1234");
    bad("regions -0");
    // No zero in front. A zero alone is a number.
    bad("regions 01234");
    bad("regions 00");
    bad("regions 000");
    assert_eq!(read("regions 0"), Request::Regions { pid: 0 });
    assert_eq!(read("regions 10"), Request::Regions { pid: 10 });
    assert_eq!(read("regions 100"), Request::Regions { pid: 100 });
    // Nothing but digits.
    for text in [
        "regions 12a4",
        "regions a",
        "regions 0x4d2",
        "regions 4d2",
        "regions 1e3",
        "regions 1.0",
        "regions 1,234",
        "regions 1_234",
        "regions #1",
        "skip 5a",
        "skip five",
        "read 1234 7ff6a0001000 0x40",
        "read 1234 7ff6a0001000 4o",
        "read_many 1234 one 7ff6a0001000 64",
        "read_many 1234 1 7ff6a0001000 x",
    ] {
        bad(text);
    }
}

#[test]
fn a_process_id_may_be_any_number() {
    assert_eq!(
        read("regions 4294967295"),
        Request::Regions { pid: u32::MAX }
    );
    // No process has the largest number. One that is larger still stands for the same: it is
    // not one of the caller's own clients, and that is not a fault in the request's form.
    let nobody = Request::Regions { pid: u32::MAX };
    assert_eq!(read("regions 4294967296"), nobody);
    assert_eq!(read("where 4294967296"), Request::Where { pid: u32::MAX });
    bad("where 01234");
    bad("where a");
    assert_eq!(read("where 1234"), Request::Where { pid: 1234 });
    assert_eq!(read("regions 18446744073709551616"), nobody);
    assert_eq!(read(&format!("regions {}", "9".repeat(4000))), nobody);
    assert_eq!(
        read("read 4294967296 7ff6a0001000 64"),
        read("read 4294967295 7ff6a0001000 64")
    );
    assert_eq!(
        read("read_many 4294967296 1 7ff6a0001000 64"),
        read("read_many 4294967295 1 7ff6a0001000 64")
    );
}

#[test]
fn a_character_id_is_from_1_to_the_largest() {
    assert_eq!(read("skip 1"), Request::Skip { uid: 1 });
    assert_eq!(read("unskip 1"), Request::Unskip { uid: 1 });
    assert_eq!(read("skip 4294967295"), Request::Skip { uid: u32::MAX });
    assert_eq!(read("unskip 4294967295"), Request::Unskip { uid: u32::MAX });
    bad("skip 0");
    bad("unskip 0");
    bad("skip 4294967296");
    bad("unskip 4294967296");
    bad("skip 99999999999999999999999999");
}

#[test]
fn an_address_is_hex_without_a_prefix() {
    let addr = |text: &str| match read(&format!("read 1234 {text} 64")) {
        Request::Read { addr, .. } => addr,
        other => panic!("{other:?}"),
    };
    // From 1 digit to 16, in small or capital letters, zeros in front or not.
    assert_eq!(addr("0"), 0);
    assert_eq!(addr("a"), 10);
    assert_eq!(addr("7ff6a0001000"), 0x7ff6_a000_1000);
    assert_eq!(addr("7FF6A0001000"), 0x7ff6_a000_1000);
    assert_eq!(addr("7Ff6a0001000"), 0x7ff6_a000_1000);
    assert_eq!(addr("00007ff6a0001000"), 0x7ff6_a000_1000);
    assert_eq!(addr("0000000000000000"), 0);
    assert_eq!(addr("ffffffffffffffff"), u64::MAX);
    assert_eq!(addr("10"), 16);
    // 17 digits are one too many, also when the first is a zero.
    bad("read 1234 00000000000000000 64");
    bad("read 1234 10000000000000000 64");
    bad("read 1234 07ff6a00010000000 64");
    // No prefix, no sign, nothing that is not a hexadecimal digit.
    for text in [
        "0x7ff6a0001000",
        "0X7ff6a0001000",
        "x7ff6a0001000",
        "7ff6a0001000h",
        "$7ff6",
        "+7ff6",
        "-7ff6",
        "7ff6g",
        "7ff6_a000",
        "7ff6`a000",
        "g",
        "@",
        "G",
        "/",
        ":",
    ] {
        bad(&format!("read 1234 {text} 64"));
        bad(&format!("read_many 1234 1 {text} 64"));
    }
}

#[test]
fn one_read_is_at_most_65536_bytes() {
    assert_eq!(MAX_READ, 65536);
    let len = |text: &str| match read(&format!("read 1234 7ff6a0001000 {text}")) {
        Request::Read { len, .. } => len,
        other => panic!("{other:?}"),
    };
    assert_eq!(len("65536"), 65536);
    assert_eq!(len("65535"), 65535);
    assert_eq!(len("1"), 1);
    // The document sets no least length, so a read of nothing is a request.
    assert_eq!(len("0"), 0);
    too_large("read 1234 7ff6a0001000 65537");
    too_large("read 1234 7ff6a0001000 4294967296");
    too_large("read 1234 7ff6a0001000 18446744073709551616");
    too_large(&format!("read 1234 7ff6a0001000 {}", "9".repeat(4000)));
}

#[test]
fn many_reads_are_at_most_64() {
    assert_eq!(MAX_RANGES, 64);
    let ranges: Vec<(u64, u32)> = (0..65).map(|at| (0x1000 * at, 16)).collect();
    match read(&read_many(&ranges[..64])) {
        Request::ReadMany { pid, ranges: read } => {
            assert_eq!(pid, 1234);
            assert_eq!(read.len(), 64);
            for (at, range) in read.iter().enumerate() {
                assert_eq!((range.addr, range.len), ranges[at]);
            }
        }
        other => panic!("{other:?}"),
    }
    too_large(&read_many(&ranges));
    // The count is refused for itself, whatever follows it.
    too_large("read_many 1234 65 0 16");
    too_large("read_many 1234 4294967296 0 16");
    too_large(&format!("read_many 1234 {} 0 16", "9".repeat(3000)));
    // A request for no range at all is not one.
    bad("read_many 1234 0");
    bad("read_many 1234 0 0 16");
}

#[test]
fn the_count_is_the_number_of_ranges() {
    read("read_many 1234 1 7ff6a0001000 64");
    read("read_many 1234 2 7ff6a0001000 64 7ff6a0002000 64");
    // More ranges than the count says, fewer, and half a range.
    bad("read_many 1234 1 7ff6a0001000 64 7ff6a0002000 64");
    bad("read_many 1234 2 7ff6a0001000 64");
    bad("read_many 1234 3 7ff6a0001000 64 7ff6a0002000 64");
    bad("read_many 1234 1 7ff6a0001000 64 7ff6a0002000");
    bad("read_many 1234 2 7ff6a0001000 64 7ff6a0002000");
    bad("read_many 1234 64 7ff6a0001000 64");
}

#[test]
fn many_reads_are_at_most_1_mib_together() {
    assert_eq!(MAX_READ_MANY, 1024 * 1024);
    // Sixteen times the most that one read gives is the limit exactly.
    let mut ranges: Vec<(u64, u32)> = (0..16).map(|at| (0x10000 * at, 65536)).collect();
    read(&read_many(&ranges));
    ranges.push((0, 1));
    too_large(&read_many(&ranges));
    // Ranges of no length add nothing.
    ranges.pop();
    ranges.extend([(0, 0); 48]);
    read(&read_many(&ranges));
    // The document limits the ranges of this operation together and not each one, so a
    // single range may be the whole of it.
    assert_eq!(
        read("read_many 1234 1 7ff6a0001000 1048576"),
        Request::ReadMany {
            pid: 1234,
            ranges: vec![Range {
                addr: 0x7ff6_a000_1000,
                len: 1_048_576
            }]
        }
    );
    too_large("read_many 1234 1 7ff6a0001000 1048577");
    too_large("read_many 1234 2 7ff6a0001000 1048576 7ff6a0002000 1");
    too_large("read_many 1234 2 0 4294967295 0 4294967295");
    too_large("read_many 1234 2 0 18446744073709551615 0 18446744073709551615");
    too_large(&format!("read_many 1234 1 0 {}", "9".repeat(3000)));
}

#[test]
fn the_first_thing_that_is_wrong_is_named() {
    // Text that is not plain comes before everything.
    bad("nothing  1");
    assert_eq!(refused(b"read 1234 0 99999999\n"), ErrorWord::BadRequest);
    // Then the word, then its arguments from the left.
    unknown("nothing 99999999999");
    bad("read x 0 99999999");
    bad("read 1234 x 99999999");
    too_large("read 1234 0 99999999");
    bad("read_many 1234 2 x 2000000 0 1");
    bad("read_many 1234 2 0 1 x 2000000");
    too_large("read_many 1234 2 0 2000000 x 1");
    too_large("read_many 1234 2 0 2000000 0 x");
    too_large("read_many 1234 65 x");
}

/// A small generator of numbers that gives the same ones in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

/// Words that are operations, and some that are not.
const WORDS: [&str; 13] = [
    "info",
    "clients",
    "book",
    "skip",
    "unskip",
    "procs",
    "where",
    "regions",
    "read",
    "read_many",
    "nothing",
    "",
    "READ",
];

/// Arguments on both sides of every bound, and some that are none.
const ARGUMENTS: [&str; 22] = [
    "0",
    "1",
    "2",
    "3",
    "64",
    "65",
    "1234",
    "65536",
    "65537",
    "1048576",
    "1048577",
    "4294967295",
    "4294967296",
    "18446744073709551615",
    "18446744073709551616",
    "7ff6a0001000",
    "FFFFFFFFFFFFFFFF",
    "00000000000000000",
    "007",
    "-1",
    "x",
    "",
];

/// Process ids, addresses, lengths and counts: most of them good, some on the far side of
/// a bound.
const PIDS: [&str; 4] = ["0", "1234", "4294967295", "4294967296"];
const ADDRESSES: [&str; 4] = ["0", "7ff6a0001000", "FFFFFFFFFFFFFFFF", "00000000000000000"];
const LENGTHS: [&str; 8] = [
    "0",
    "1",
    "64",
    "65536",
    "65537",
    "1048576",
    "1048577",
    "18446744073709551616",
];
const COUNTS: [&str; 6] = ["0", "1", "2", "3", "64", "65"];

/// A request with the right number of arguments. Most of the arguments are of the kind
/// that belongs in their place, and now and then one is anything of the long list.
fn well_formed(numbers: &mut Numbers) -> String {
    let operation = numbers.pick(&WORDS[..10]);
    let kinds: Vec<&[&str]> = match operation {
        "skip" | "unskip" => vec![&LENGTHS],
        "where" | "regions" => vec![&PIDS],
        "read" => vec![&PIDS, &ADDRESSES, &LENGTHS],
        "read_many" => {
            let mut kinds: Vec<&[&str]> = vec![&PIDS, &COUNTS];
            for _ in 0..1 + numbers.below(3) {
                kinds.extend([&ADDRESSES[..], &LENGTHS[..]]);
            }
            kinds
        }
        _ => Vec::new(),
    };
    let mut text = operation.to_string();
    for kind in kinds {
        text.push(' ');
        text.push_str(match numbers.below(8) {
            0 => numbers.pick(&ARGUMENTS),
            _ => numbers.pick(kind),
        });
    }
    text
}

/// An arbitrary request: sometimes any bytes, sometimes something close to a request.
fn arbitrary(numbers: &mut Numbers) -> Vec<u8> {
    match numbers.below(8) {
        // Any bytes at all.
        0 => {
            let len = numbers.below(48);
            (0..len).map(|_| numbers.next() as u8).collect()
        }
        // A word and arguments, in any number.
        1 | 2 => {
            let mut text = numbers.pick(&WORDS).to_string();
            for _ in 0..numbers.below(140) {
                text.push(' ');
                text.push_str(numbers.pick(&ARGUMENTS));
            }
            text.into_bytes()
        }
        // A request with the right number of arguments.
        3..=5 => well_formed(numbers).into_bytes(),
        // The same, and then a few bytes changed, put in or taken out.
        _ => {
            let mut bytes = well_formed(numbers).into_bytes();
            for _ in 0..1 + numbers.below(3) {
                let at = numbers.below(bytes.len() + 1);
                match numbers.below(3) {
                    0 => bytes.insert(at, numbers.next() as u8),
                    1 if at < bytes.len() => bytes[at] = numbers.next() as u8,
                    _ if at < bytes.len() => drop(bytes.remove(at)),
                    _ => {}
                }
            }
            bytes
        }
    }
}

#[test]
fn arbitrary_requests_are_read_or_refused() {
    let mut numbers = Numbers(0x2545_f491_4f6c_dd1d);
    let (mut read, mut refused) = (0, [0; 3]);
    for _ in 0..20_000 {
        let bytes = arbitrary(&mut numbers);
        // No panic, whatever the bytes are. And what is read keeps every bound.
        match parse(&bytes) {
            Ok(request) => {
                read += 1;
                assert!(bytes.is_ascii());
                match request {
                    Request::Skip { uid } | Request::Unskip { uid } => assert_ne!(uid, 0),
                    Request::Read { len, .. } => assert!(len <= MAX_READ),
                    Request::ReadMany { ranges, .. } => {
                        assert!((1..=MAX_RANGES).contains(&ranges.len()));
                        let together: u64 = ranges.iter().map(|range| u64::from(range.len)).sum();
                        assert!(together <= u64::from(MAX_READ_MANY));
                    }
                    _ => {}
                }
            }
            Err(bad) => {
                assert!(!bad.msg.is_empty());
                match bad.word {
                    ErrorWord::BadRequest => refused[0] += 1,
                    ErrorWord::UnknownOp => refused[1] += 1,
                    ErrorWord::TooLarge => refused[2] += 1,
                    other => panic!("{other:?} is not a word for a request that was not read"),
                }
            }
        }
    }
    // The generator is of use only if it reaches every outcome many times. It gives the
    // same requests in every run, so these counts do not change from run to run.
    let [bad_request, unknown_op, too_large] = refused;
    let counts = format!("{read} read, {refused:?} refused");
    assert!(read > 2000, "{counts}");
    assert!(bad_request > 2000, "{counts}");
    assert!(unknown_op > 500, "{counts}");
    assert!(too_large > 200, "{counts}");
}

#[test]
fn a_request_as_long_as_a_request_may_be() {
    // 4096 bytes are the most that the pipe gives to be read here. The longest lists of
    // ranges that fit are read or refused like short ones.
    let mut longest = String::from("read_many 1234 64");
    for at in 0..64 {
        longest.push_str(&format!(" {:016x} {}", 0x7ff6_a000_0000_u64 + at, 16384));
    }
    assert!(longest.len() < 4096);
    match read(&longest) {
        Request::ReadMany { ranges, .. } => assert_eq!(ranges.len(), 64),
        other => panic!("{other:?}"),
    }
    let many = format!("read_many 1234 64{}", " 0 0".repeat(1019));
    assert_eq!(many.len(), 4093);
    bad(&many);
    let spaces = " ".repeat(4096);
    bad(&spaces);
    let digits = format!("skip {}", "1".repeat(4091));
    assert_eq!(digits.len(), 4096);
    bad(&digits);
}
