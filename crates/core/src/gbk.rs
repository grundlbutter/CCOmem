//! GBK text. Some of the text in the game client's messages is not UTF-8 but
//! GBK, an older encoding of Chinese with one or two bytes for a character.
//!
//! A byte below 0x80 is one ASCII character. Any other byte is the first of a
//! pair: a lead byte from 0x81 to 0xFE, then a trail byte from 0x40 to 0xFE
//! that is not 0x7F.
//!
//! [`decode`] is strict: bytes that are not GBK from the first to the last
//! are refused, so that the caller can read them another way.
//!
//! The table has 21,791 pairs. It is the table of Windows code page 936
//! without two things, which are refused here: the pairs that the code page
//! gives private-use code points, and its euro sign at byte 0x80.

mod table;

/// The lead byte of the first row of the table.
const FIRST_LEAD: u8 = 0x81;

/// The trail byte of the first column of the table.
const FIRST_TRAIL: u8 = 0x40;

/// Reads `bytes` as GBK text. `None` when they are not GBK all the way
/// through: a pair that has no character, or a lead byte with nothing after
/// it.
pub(crate) fn decode(bytes: &[u8]) -> Option<String> {
    let mut text = String::with_capacity(bytes.len());
    let mut rest = bytes.iter().copied();
    while let Some(lead) = rest.next() {
        if lead < 0x80 {
            text.push(char::from(lead));
        } else {
            text.push(pair(lead, rest.next()?)?);
        }
    }
    Some(text)
}

/// The character for a lead byte and a trail byte, if GBK has one.
fn pair(lead: u8, trail: u8) -> Option<char> {
    let row = table::TABLE.get(usize::from(lead.checked_sub(FIRST_LEAD)?))?;
    let code = *row.get(usize::from(trail.checked_sub(FIRST_TRAIL)?))?;
    if code == 0 {
        return None;
    }
    char::from_u32(u32::from(code))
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

    #[test]
    fn ascii_bytes_are_themselves() {
        let ascii: Vec<u8> = (0..0x80).collect();
        let text = decode(&ascii).expect("ASCII is GBK");
        assert_eq!(text.as_bytes(), ascii);
        assert_eq!(decode(b""), Some(String::new()));
    }

    #[test]
    fn pairs_give_their_characters() {
        // "hello" and "Chinese", two characters each.
        assert_eq!(
            decode(&[0xC4, 0xE3, 0xBA, 0xC3]).as_deref(),
            Some("\u{4F60}\u{597D}")
        );
        assert_eq!(
            decode(&[0xD6, 0xD0, 0xCE, 0xC4]).as_deref(),
            Some("\u{4E2D}\u{6587}")
        );
        // A Greek letter: not every pair is a Chinese character.
        assert_eq!(decode(&[0xA6, 0xA1]).as_deref(), Some("\u{0391}"));
    }

    #[test]
    fn pairs_and_ascii_mix() {
        assert_eq!(
            decode(&[b'A', 0xD6, 0xD0, b' ', b'B', 0xCE, 0xC4, b'.']).as_deref(),
            Some("A\u{4E2D} B\u{6587}.")
        );
        // A trail byte may be an ASCII letter. Here 0x73 is the second half
        // of a pair, not the letter "s".
        assert_eq!(decode(&[0xE9, 0x73]).as_deref(), Some("\u{959F}"));
    }

    #[test]
    fn corners_of_the_table() {
        assert_eq!(pair(0x81, 0x40), Some('\u{4E02}'));
        assert_eq!(pair(0xA1, 0xA1), Some('\u{3000}'));
        assert_eq!(pair(0xB0, 0xA1), Some('\u{554A}'));
        assert_eq!(pair(0xD7, 0xF9), Some('\u{5EA7}'));
        assert_eq!(pair(0xF7, 0xFE), Some('\u{9F44}'));
        assert_eq!(pair(0xFE, 0x4F), Some('\u{FA29}'));
    }

    #[test]
    fn three_pairs_that_gbk_tables_do_not_all_agree_on() {
        assert_eq!(pair(0xA1, 0xA4), Some('\u{00B7}'));
        assert_eq!(pair(0xA1, 0xAA), Some('\u{2014}'));
        assert_eq!(pair(0xA8, 0x44), Some('\u{2015}'));
    }

    #[test]
    fn pairs_without_a_character_are_refused() {
        let empty = [
            (0xD7, 0xFA), // the end of a row that is not full
            (0xAA, 0xA1), // an area left free for private characters
            (0xA2, 0xE3), // where some tables put the euro sign
            (0xFE, 0x50), // after the last character
            (0x81, 0x7F), // 0x7F is never a trail byte
            (0x81, 0x3F), // below the first trail byte
            (0x81, 0xFF), // above the last trail byte
            (0x80, 0x40), // below the first lead byte
            (0xFF, 0x40), // above the last lead byte
        ];
        for (lead, trail) in empty {
            assert_eq!(pair(lead, trail), None, "{lead:#04X} {trail:#04X}");
            assert_eq!(decode(&[lead, trail]), None, "{lead:#04X} {trail:#04X}");
            assert_eq!(
                decode(&[b'A', lead, trail, b'B']),
                None,
                "{lead:#04X} {trail:#04X}"
            );
        }
    }

    #[test]
    fn a_lead_byte_with_nothing_after_it_is_refused() {
        assert_eq!(decode(&[0xC4]), None);
        assert_eq!(decode(&[b'A', 0xC4]), None);
        assert_eq!(decode(&[0xC4, 0xE3, 0xBA]), None);
        // 0x80 is not a character on its own.
        assert_eq!(decode(&[0x80]), None);
        assert_eq!(decode(&[0xFF]), None);
    }

    #[test]
    fn table_has_21791_pairs_each_with_a_character_of_its_own() {
        let mut seen = vec![false; 0x1_0000];
        let mut count = 0_u32;
        let mut sum = 0_u64;
        for lead in 0..=0xFF_u8 {
            for trail in 0..=0xFF_u8 {
                let Some(character) = pair(lead, trail) else {
                    continue;
                };
                assert!((0x81..=0xFE).contains(&lead), "lead {lead:#04X}");
                assert!((0x40..=0xFE).contains(&trail), "trail {trail:#04X}");
                assert_ne!(trail, 0x7F);
                let code = u32::from(character);
                assert!(code >= 0x80, "a pair gave the ASCII character {code:#X}");
                assert!(
                    !(0xE000..=0xF8FF).contains(&code),
                    "a pair gave the private-use code point {code:#X}"
                );
                let index = usize::try_from(code).expect("a code point fits");
                assert!(!seen[index], "two pairs give U+{code:04X}");
                seen[index] = true;
                count += 1;
                sum += u64::from(code);
            }
        }
        assert_eq!(count, 21_791);
        // The sum of all the code points: a change to the table shows here.
        assert_eq!(sum, 653_241_050);
    }

    #[test]
    fn every_entry_of_the_table_is_reached_by_its_pair() {
        assert_eq!(table::ROWS, 0xFE - 0x81 + 1);
        assert_eq!(table::COLUMNS, 0xFE - 0x40 + 1);
        for (row, lead) in table::TABLE.iter().zip(FIRST_LEAD..) {
            for (&code, trail) in row.iter().zip(FIRST_TRAIL..) {
                let expected = if code == 0 {
                    None
                } else {
                    char::from_u32(u32::from(code))
                };
                assert_eq!(pair(lead, trail), expected, "{lead:#04X} {trail:#04X}");
                // A filled entry is always a character, never half of one.
                assert_eq!(expected.is_some(), code != 0);
            }
        }
    }

    #[test]
    fn decode_agrees_with_pair_on_every_two_bytes() {
        for lead in 0..=0xFF_u8 {
            for trail in 0..=0xFF_u8 {
                let expected = if lead < 0x80 {
                    // One ASCII character, then whatever the second byte is.
                    if trail < 0x80 {
                        Some(format!("{}{}", char::from(lead), char::from(trail)))
                    } else {
                        None
                    }
                } else {
                    pair(lead, trail).map(String::from)
                };
                assert_eq!(decode(&[lead, trail]), expected, "{lead:#04X} {trail:#04X}");
            }
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut dice = Dice(2_026);
        let mut accepted = 0_u32;
        let mut refused = 0_u32;
        for round in 0..20_000_u32 {
            let length = dice.below(12);
            let bytes: Vec<u8> = (0..length)
                .map(|_| {
                    let byte = (dice.roll() >> 24) as u8;
                    // Every second input is high bytes only, so that many
                    // inputs are pairs all the way and not refused at once.
                    if round % 2 == 0 {
                        byte | 0x80
                    } else {
                        byte
                    }
                })
                .collect();
            match decode(&bytes) {
                Some(text) => {
                    accepted += 1;
                    // Each character took one byte or two.
                    let characters = text.chars().count();
                    assert!(characters <= bytes.len());
                    assert!(characters >= bytes.len().div_ceil(2));
                }
                None => refused += 1,
            }
        }
        assert!(accepted > 1_000, "only {accepted} inputs were accepted");
        assert!(refused > 1_000, "only {refused} inputs were refused");
    }
}
