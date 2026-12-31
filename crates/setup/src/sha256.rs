//! SHA-256, written here so that the setup program needs no library of Windows for it.
//!
//! The setup program compares each file it has written with this hash of the file it
//! carries. The build script uses this same file to make that list, so the two cannot differ.
//!
//! This follows the standard for the hash (FIPS 180-4). The tests hold its own examples.

#![forbid(unsafe_code)]

/// What the eight words of a hash start as.
const START: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// The 64 numbers of the standard, one for each round of a block.
#[rustfmt::skip]
const ROUNDS: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

/// The state of a hash over all the bytes given so far.
#[derive(Clone)]
pub struct Sha256 {
    /// The eight words that the standard calls the hash value.
    words: [u32; 8],
    /// The bytes that do not fill a block of 64 yet.
    block: [u8; 64],
    /// How many bytes of `block` are in use. It is always less than 64.
    filled: usize,
    /// How many bytes were given in all.
    length: u64,
}

impl Sha256 {
    /// A hash over no bytes yet.
    pub fn new() -> Sha256 {
        Sha256 {
            words: START,
            block: [0; 64],
            filled: 0,
            length: 0,
        }
    }

    /// Takes more bytes into the hash. Giving the bytes in pieces is the same as giving them
    /// at once.
    pub fn update(&mut self, bytes: &[u8]) {
        self.length = self.length.wrapping_add(bytes.len() as u64);
        let mut rest = bytes;

        // First the block that was begun before, if there is one.
        if self.filled > 0 {
            let room = self.block.get_mut(self.filled..).unwrap_or_default();
            let (now, later) = rest.split_at_checked(room.len()).unwrap_or((rest, &[]));
            for (place, byte) in room.iter_mut().zip(now) {
                *place = *byte;
            }
            self.filled += now.len();
            rest = later;
            if self.filled < 64 {
                return;
            }
            mix(&mut self.words, &self.block);
        }

        // Then every whole block, and what is left over is kept for the next time.
        let (blocks, left_over) = rest.as_chunks::<64>();
        for block in blocks {
            mix(&mut self.words, block);
        }
        for (place, byte) in self.block.iter_mut().zip(left_over) {
            *place = *byte;
        }
        self.filled = left_over.len();
    }

    /// The hash of all the bytes that were given.
    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.length.wrapping_mul(8);

        // The end of a message: one byte with only its top bit set, then zeros up to 8 bytes
        // before the end of a block, then the length of the message in bits.
        let mut end = [0_u8; 64];
        end[0] = 0x80;
        let zeros = (119 - self.filled) % 64;
        self.update(end.get(..=zeros).unwrap_or_default());
        self.update(&bits.to_be_bytes());

        let mut hash = [0_u8; 32];
        let (parts, _) = hash.as_chunks_mut::<4>();
        for (part, word) in parts.iter_mut().zip(self.words) {
            *part = word.to_be_bytes();
        }
        hash
    }
}

impl Default for Sha256 {
    fn default() -> Self {
        Sha256::new()
    }
}

/// Mixes one block of 64 bytes into the eight words: the 64 rounds of the standard.
fn mix(words: &mut [u32; 8], block: &[u8; 64]) {
    // The 16 words that the next rounds use. They start as the block itself.
    let mut window = [0_u32; 16];
    let (parts, _) = block.as_chunks::<4>();
    for (word, part) in window.iter_mut().zip(parts) {
        *word = u32::from_be_bytes(*part);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *words;
    for round in ROUNDS {
        // This round uses the first word of the window. The window then moves on by one, and
        // its new last word is made from four of the old ones.
        let [w0, w1, _, _, _, _, _, _, _, w9, _, _, _, _, w14, _] = window;
        let next = (w14.rotate_right(17) ^ w14.rotate_right(19) ^ (w14 >> 10))
            .wrapping_add(w9)
            .wrapping_add(w1.rotate_right(7) ^ w1.rotate_right(18) ^ (w1 >> 3))
            .wrapping_add(w0);
        window.rotate_left(1);
        window[15] = next;

        let first = h
            .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
            .wrapping_add((e & f) ^ (!e & g))
            .wrapping_add(round)
            .wrapping_add(w0);
        let second = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
            .wrapping_add((a & b) ^ (a & c) ^ (b & c));
        (h, g, f, e) = (g, f, e, d.wrapping_add(first));
        (d, c, b, a) = (c, b, a, first.wrapping_add(second));
    }

    for (word, mixed) in words.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *word = word.wrapping_add(mixed);
    }
}

#[cfg(test)]
mod tests {
    use super::Sha256;

    fn hash(bytes: &[u8]) -> [u8; 32] {
        let mut sha256 = Sha256::new();
        sha256.update(bytes);
        sha256.finish()
    }

    /// The standard's example of a message with no bytes at all.
    #[test]
    fn the_empty_message() {
        #[rustfmt::skip]
        let expected = [
            0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14,
            0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9, 0x24,
            0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c,
            0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52, 0xb8, 0x55,
        ];

        assert_eq!(hash(b""), expected);
        assert_eq!(Sha256::new().finish(), expected);
        assert_eq!(Sha256::default().finish(), expected);
    }

    /// The standard's example of a message of one block.
    #[test]
    fn the_message_abc() {
        #[rustfmt::skip]
        let expected = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea,
            0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
            0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c,
            0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
        ];

        assert_eq!(hash(b"abc"), expected);
    }

    /// The standard's example of a message of 448 bits, which needs a second block for its
    /// length: "abcd", "bcde", "cdef" and so on up to "nopq", written one after the other.
    #[test]
    fn the_message_of_448_bits() {
        let message: Vec<u8> = (0..14_u8)
            .flat_map(|start| (0..4).map(move |step| b'a' + start + step))
            .collect();
        assert_eq!(message.len() * 8, 448);
        assert!(message.starts_with(b"abcdbcdecdef") && message.ends_with(b"mnopnopq"));
        #[rustfmt::skip]
        let expected = [
            0x24, 0x8d, 0x6a, 0x61, 0xd2, 0x06, 0x38, 0xb8,
            0xe5, 0xc0, 0x26, 0x93, 0x0c, 0x3e, 0x60, 0x39,
            0xa3, 0x3c, 0xe4, 0x59, 0x64, 0xff, 0x21, 0x67,
            0xf6, 0xec, 0xed, 0xd4, 0x19, 0xdb, 0x06, 0xc1,
        ];

        assert_eq!(hash(&message), expected);
    }

    /// The standard's example of a long message: the letter "a", one million times.
    #[test]
    fn one_million_letters_a() {
        #[rustfmt::skip]
        let expected = [
            0xcd, 0xc7, 0x6e, 0x5c, 0x99, 0x14, 0xfb, 0x92,
            0x81, 0xa1, 0xc7, 0xe2, 0x84, 0xd7, 0x3e, 0x67,
            0xf1, 0x80, 0x9a, 0x48, 0xa4, 0x97, 0x20, 0x0e,
            0x04, 0x6d, 0x39, 0xcc, 0xc7, 0x11, 0x2c, 0xd0,
        ];

        assert_eq!(hash(&vec![b'a'; 1_000_000]), expected);

        // And the same given in pieces of a size that is not a whole number of blocks.
        let mut sha256 = Sha256::new();
        for piece in vec![b'a'; 1_000_000].chunks(999) {
            sha256.update(piece);
        }
        assert_eq!(sha256.finish(), expected);
    }

    /// 1,000 made-up bytes: every one of them differs from the one before it.
    fn made_up() -> Vec<u8> {
        (0..1_000_u32).map(|at| (at * 7 + 3) as u8).collect()
    }

    /// A message of many blocks that is not one letter repeated. The expected hash was made
    /// with another program.
    #[test]
    fn a_made_up_message_of_many_blocks() {
        #[rustfmt::skip]
        let expected = [
            0x1e, 0x9b, 0xc3, 0x8c, 0xbf, 0x86, 0x0b, 0x9e,
            0xc3, 0x19, 0x18, 0xb0, 0x65, 0xf9, 0xb5, 0x24,
            0x76, 0xc5, 0x49, 0xa7, 0x82, 0xe0, 0xe7, 0x99,
            0x0b, 0xed, 0x8c, 0xe3, 0x86, 0x8d, 0x23, 0x71,
        ];

        assert_eq!(hash(&made_up()), expected);
    }

    /// Given in pieces of every size from 1 to 130, the hash is the same as in one call.
    #[test]
    fn pieces_of_every_size_give_the_same() {
        let message = made_up();
        let at_once = hash(&message);

        for size in 1..=130 {
            let mut sha256 = Sha256::new();
            for piece in message.chunks(size) {
                sha256.update(piece);
            }
            assert_eq!(sha256.finish(), at_once, "in pieces of {size}");
        }
    }

    /// Pieces of sizes that change, and empty pieces among them.
    #[test]
    fn pieces_of_mixed_sizes_give_the_same() {
        let message = made_up();
        let mut sha256 = Sha256::new();
        let mut rest = message.as_slice();
        let mut size = 0;

        while !rest.is_empty() {
            let (piece, later) = rest.split_at(size.min(rest.len()));
            sha256.update(piece);
            sha256.update(&[]);
            rest = later;
            size = (size * 3 + 1) % 150;
        }

        assert_eq!(sha256.finish(), hash(&message));
    }

    /// Every length around the places where the padding changes: one block, and two.
    #[test]
    fn every_length_up_to_three_blocks() {
        let message = made_up();
        let mut seen = Vec::new();

        for length in 0..=200 {
            let part = &message[..length];
            let at_once = hash(part);
            let (first, second) = part.split_at(length / 2);
            let mut sha256 = Sha256::new();
            sha256.update(first);
            sha256.update(second);
            assert_eq!(sha256.finish(), at_once, "{length} bytes in two pieces");
            assert!(
                !seen.contains(&at_once),
                "{length} bytes: a hash came twice"
            );
            seen.push(at_once);
        }
    }

    /// A state can be copied, and the two then go their own ways.
    #[test]
    fn a_copied_state_goes_its_own_way() {
        let mut first = Sha256::new();
        first.update(b"ab");
        let mut second = first.clone();
        first.update(b"c");
        second.update(b"d");

        assert_eq!(first.finish(), hash(b"abc"));
        assert_eq!(second.finish(), hash(b"abd"));
    }
}
