//! Made-up lines of input, for tests. The lines differ from each other, and they are the same
//! on every run, so a test that fails once fails the same way the next time.

/// The words the console form listens for, and some it must not take for them.
const WORDS: [&str; 8] = ["agree", "agree", "yes", "y", "no", "n", "ok", ""];

/// What may stand around a typed word. The form cuts it off before it reads the word.
const BLANKS: [&str; 6] = [" ", "\t", "\r", "\n", "\u{a0}", "\u{3000}"];

/// Characters that are easy to get wrong: letters that look like the ones in "agree" and
/// "yes", characters that cannot be seen, control characters, and signs with a meaning in
/// other places.
const ODD: [char; 30] = [
    '\u{0}',
    '\u{7}',
    '\u{1b}',
    '\u{7f}',
    '\u{85}',
    '\u{430}',
    '\u{435}',
    '\u{443}',
    '\u{17f}',
    '\u{130}',
    '\u{131}',
    '\u{212a}',
    '\u{ff41}',
    '\u{ff59}',
    '\u{200b}',
    '\u{feff}',
    '\u{202e}',
    '\u{301}',
    '\u{e9}',
    '\u{df}',
    '\u{1f600}',
    '.',
    '!',
    '"',
    '%',
    '<',
    '>',
    '{',
    '}',
    '\\',
];

/// A source of made-up lines.
pub struct Lines {
    state: u64,
}

impl Lines {
    /// A source that gives the same lines for the same seed.
    pub fn new(seed: u64) -> Self {
        // The steps below never leave zero, so the start must not be zero.
        Lines { state: seed | 1 }
    }

    /// The next line: a word that matters, a word that almost is one, or anything at all.
    pub fn line(&mut self) -> String {
        match self.below(8) {
            0..=2 => self.word(),
            3 | 4 => self.near_miss(),
            5 => self.anything(40),
            6 => self.any_characters(40),
            _ => self.long_line(),
        }
    }

    /// The next number (xorshift, 64 bits).
    fn number(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state
    }

    /// A number from 0 up to, and not including, `limit`.
    fn below(&mut self, limit: usize) -> usize {
        (self.number() % limit as u64) as usize
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }

    /// One of the words, in a mix of capital and small letters, with blanks around it.
    fn word(&mut self) -> String {
        let word = self.pick(&WORDS);
        let mut line = self.blanks();
        for letter in word.chars() {
            if self.below(2) == 0 {
                line.push(letter.to_ascii_uppercase());
            } else {
                line.push(letter);
            }
        }
        line.push_str(&self.blanks());
        line
    }

    /// A word with one thing changed: a character put in, a letter left out or doubled, or
    /// more words after it.
    fn near_miss(&mut self) -> String {
        let mut letters: Vec<char> = self.word().chars().collect();
        let place = self.below(letters.len() + 1);
        match self.below(4) {
            0 => letters.insert(place, self.pick(&ODD)),
            1 if place < letters.len() => {
                letters.remove(place);
            }
            2 if place < letters.len() => letters.insert(place, letters[place]),
            _ => {
                letters.push(' ');
                letters.extend(self.word().chars());
            }
        }
        letters.into_iter().collect()
    }

    /// Up to `longest` characters: letters, digits and signs of a keyboard, blanks, and odd
    /// ones.
    fn anything(&mut self, longest: usize) -> String {
        let length = self.below(longest + 1);
        (0..length)
            .map(|_| match self.below(4) {
                0 => self.pick(&ODD),
                1 => self.pick(&[' ', '\t', '\r', '\n']),
                _ => char::from(b' ' + self.below(95) as u8),
            })
            .collect()
    }

    /// Up to `longest` characters from anywhere in Unicode.
    fn any_characters(&mut self, longest: usize) -> String {
        let length = self.below(longest + 1);
        (0..length)
            .map(|_| char::from_u32(self.below(0x11_0000) as u32).unwrap_or('\u{fffd}'))
            .collect()
    }

    /// A line much longer than anybody types.
    fn long_line(&mut self) -> String {
        match self.below(3) {
            0 => "agree".repeat(1 + self.below(2_000)),
            1 => format!("agree{}", " ".repeat(1 + self.below(10_000))),
            _ => self.anything(10_000),
        }
    }

    fn blanks(&mut self) -> String {
        let count = self.below(3);
        (0..count).map(|_| self.pick(&BLANKS)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Lines;

    #[test]
    fn the_same_seed_gives_the_same_lines() {
        let mut one = Lines::new(7);
        let mut other = Lines::new(7);

        for _ in 0..200 {
            assert_eq!(one.line(), other.line());
        }
    }

    /// The lines are worth testing with only if they hold what the form has to tell apart.
    #[test]
    fn the_lines_hold_what_must_be_told_apart() {
        let mut lines = Lines::new(7);
        let all: Vec<String> = (0..5_000).map(|_| lines.line()).collect();
        let count = |wanted: &dyn Fn(&str) -> bool| all.iter().filter(|line| wanted(line)).count();

        assert!(count(&|line| line == "agree") >= 1);
        assert!(count(&|line| line.trim().eq_ignore_ascii_case("agree")) > 500);
        assert!(count(&|line| line.trim().eq_ignore_ascii_case("yes")) > 200);
        assert!(count(&|line| line.trim().eq_ignore_ascii_case("y")) > 200);
        assert!(count(&|line| line.trim().is_empty()) > 200);
        assert!(count(&|line| !line.is_ascii()) > 2_000);
        assert!(count(&|line| line.chars().count() > 1_000) > 400);
        assert!(
            count(&|line| {
                line.to_lowercase().contains("agree") && !line.trim().eq_ignore_ascii_case("agree")
            }) > 300
        );
    }
}
