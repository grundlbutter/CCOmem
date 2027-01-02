//! The notice as a form for a console, for a session that cannot show a window.

use ccomem_ports::Console;

use crate::decision::Answer;
use crate::run::NoticeUi;
use crate::words::{agreed_before, whole_text, Notice};

/// The widest line the form prints, in characters. A console is at least 80 wide.
const WIDTH: usize = 78;

/// The question in place of the box. Enter leaves the box empty.
const SHARE_QUESTION: &str =
    "Also share what your characters see of other players with the site's Known Players list? \
     Type yes to share, or press Enter for no:";

/// The question in place of the two buttons. Enter cancels.
const AGREE_QUESTION: &str = "Type agree to go on, or press Enter to cancel:";

/// The notice at a console: the same words as in the window, then two questions in place of
/// the box and the buttons.
///
/// Sharing is on only for a typed `yes` or `y`. Agreeing takes the typed word `agree`. Capital
/// letters and spaces around the word do not matter. Anything else, an empty line and the end
/// of the input included, shares nothing and cancels.
pub struct ConsoleForm<'a> {
    console: &'a mut dyn Console,
}

impl<'a> ConsoleForm<'a> {
    /// A form that speaks through this console.
    pub fn new(console: &'a mut dyn Console) -> Self {
        ConsoleForm { console }
    }
}

impl NoticeUi for ConsoleForm<'_> {
    /// Prints the notice and asks the two questions. A console form can always be shown, so
    /// the answer is never `None`.
    fn show(&mut self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer> {
        if again {
            for line in agreed_before(share_now) {
                self.console.say(line);
            }
            self.console.say("");
        }
        self.console.say(&printed(notice));
        self.console.say("");

        let Some(typed) = self.console.ask(&wrapped(SHARE_QUESTION)) else {
            return Some(Answer::CANCELLED);
        };
        let share = is_word(&typed, "yes") || is_word(&typed, "y");

        let Some(typed) = self.console.ask(&wrapped(AGREE_QUESTION)) else {
            return Some(Answer::CANCELLED);
        };
        if !is_word(&typed, "agree") {
            return Some(Answer::CANCELLED);
        }
        Some(Answer {
            agreed: true,
            share,
        })
    }
}

/// Whether a typed line is this word. The white space around it does not matter, and neither
/// does which of its letters are capitals.
fn is_word(typed: &str, word: &str) -> bool {
    typed.trim().eq_ignore_ascii_case(word)
}

/// The notice as a console shows it: the whole text, each paragraph wrapped. A console has no
/// bold, so the sentence that must stand out is put on a line of its own in capital letters.
fn printed(notice: &Notice) -> String {
    // The sentence opens its paragraph. The rest of the paragraph goes below it.
    let stands_out = format!("{} ", notice.yours);
    let paragraphs: Vec<String> = whole_text(notice)
        .split("\n\n")
        .map(|paragraph| match paragraph.strip_prefix(&stands_out) {
            Some(rest) => format!(
                "{}\n{}",
                wrapped(&notice.yours.to_uppercase()),
                wrapped(rest)
            ),
            None => wrapped(paragraph),
        })
        .collect();
    paragraphs.join("\n\n")
}

/// A text on lines no wider than the form prints.
fn wrapped(text: &str) -> String {
    wrap(text, WIDTH).join("\n")
}

/// Breaks a text into lines of at most `width` characters. It breaks only at a space and
/// takes that one space away. A word that is longer than a line is not cut: it gets a line to
/// itself.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut length = 0;
    // Whether the line has a word yet. Between two spaces in a row there is an empty word, so
    // an empty line is not always a new one.
    let mut started = false;
    for word in text.split(' ') {
        let word_length = word.chars().count();
        if started && length + 1 + word_length > width {
            lines.push(std::mem::take(&mut line));
            length = 0;
            started = false;
        }
        if started {
            line.push(' ');
            length += 1;
        }
        line.push_str(word);
        length += word_length;
        started = true;
    }
    lines.push(line);
    lines
}

#[cfg(test)]
mod tests {
    use ccomem_ports::testkit::{FakeConsole, Line};

    use super::{wrap, ConsoleForm};
    use crate::arbitrary::Lines;
    use crate::decision::Answer;
    use crate::run::NoticeUi;
    use crate::words::{agreed_before, notice, whole_text};

    /// What a person sees at a console the first time, for the site example.com: everything
    /// the form prints, each text on its own lines. What they type is not in it.
    const FIRST_TIME: &str = "\
CCOmem: your data and your choices\n\
\n\
Before this PC sends anything: what happens with your data\n\
\n\
What this program reads: your own characters in the game on this PC: their\n\
equipment, bag, silver, warehouses and bank counts. It reads; it never changes\n\
the game.\n\
\n\
What it sends, and where: nothing, until you link this PC to your account at\n\
example.com or set up your own Home Assistant. Once this PC is linked, it\n\
sends those lists about once a minute while you play, signed, over an\n\
encrypted connection, to example.com only. You choose which characters are\n\
sent, in the CCOmem window (it opens from the Start menu) or with \"ccomem\n\
characters\": a new character waits for your yes, unless you yourself switch on\n\
\"Send new characters without asking me\". Closing the CCOmem window does not\n\
end the sending. \"Quit CCOmem\" in the menu of its icon or \"ccomem stop\" ends\n\
it until CCOmem starts again: when you open it, or when you sign in, if it\n\
starts with Windows.\n\
\n\
Home Assistant is a choice of its own and needs no link. Once you set it up,\n\
in the CCOmem window or with \"ccomem ha setup\", this PC sends to the address\n\
you give, and nowhere else: the names, levels and silver of all your\n\
characters (also of those you do not send to the site), who is online, and\n\
your totals. \"Turn off\" on the page Home Assistant or \"ccomem ha off\" stops\n\
that.\n\
\n\
YOUR DATA STAYS YOURS, AND DELETING IT IS IN YOUR HANDS.\n\
You can delete one character or everything at any time, yourself, in your\n\
account: sign in at example.com, open My data, then Options. Deleting\n\
everything also unlinks your PCs. \"Unlink this PC\" in the CCOmem window, under\n\
Settings, or \"ccomem unlink\" stops all sending to example.com at once. A PC\n\
that you unlink in your account stops at its next upload, which the site\n\
refuses.\n\
\n\
You can see exactly what goes to your account: in the CCOmem window with \"See\n\
first what would be sent\" beside a new character and \"See it\" beside the last\n\
upload, or with \"ccomem preview\" and \"ccomem sent\".\n\
\n\
Contribute to Known Players\n\
\n\
[ ] Also share what my characters see of other players (name, level, guild,\n\
legendary gear) with the site's Known Players list. Optional. Off unless you\n\
tick it. Never about your own characters. This version keeps your choice and\n\
sends nothing of this yet.\n\
\n\
You can change these choices at any time: open CCOmem from the Start menu and\n\
choose Settings, or type \"ccomem consent\".\n\
\n\
[ I agree ]   [ Cancel ]\n\
\n\
Also share what your characters see of other players with the site's Known\n\
Players list? Type yes to share, or press Enter for no:\n\
Type agree to go on, or press Enter to cancel:";

    const AGREED: Answer = Answer {
        agreed: true,
        share: false,
    };
    const AGREED_AND_SHARED: Answer = Answer {
        agreed: true,
        share: true,
    };

    /// Shows the form for a site at a console where these lines are typed.
    fn show_for(
        site: &str,
        typed: &[&str],
        share_now: bool,
        again: bool,
    ) -> (Option<Answer>, FakeConsole) {
        let notice = notice(site).expect("a good name for a site");
        let mut console = FakeConsole::new(typed);
        let answer = ConsoleForm::new(&mut console).show(&notice, share_now, again);
        (answer, console)
    }

    /// Shows the form for the first time, for example.com, and gives the answer.
    fn answer_to(typed: &[&str]) -> Option<Answer> {
        show_for("example.com", typed, false, false).0
    }

    /// Everything a console showed, each text on its own lines.
    fn screen(console: &FakeConsole) -> String {
        let texts: Vec<&str> = console
            .record()
            .iter()
            .map(|line| match line {
                Line::Said(text) | Line::Asked(text) | Line::AskedSecret(text) => text.as_str(),
            })
            .collect();
        texts.join("\n")
    }

    /// The rule for a typed word in the plainest words: without the white space around it,
    /// the line is this word, in any mix of capital and small letters.
    fn is_the_word(line: &str, word: &str) -> bool {
        line.trim().to_ascii_lowercase() == word
    }

    #[test]
    fn the_first_time_they_see_exactly_this() {
        let (_, console) = show_for("example.com", &["", ""], false, false);

        assert_eq!(screen(&console), FIRST_TIME);
    }

    /// The form prints the whole text with only the line breaks changed, and one sentence in
    /// capitals.
    #[test]
    fn the_form_prints_the_whole_text() {
        for site in ["example.com", "cco.ccoverwatch.com"] {
            let notice = notice(site).expect("a good name for a site");
            let (_, console) = show_for(site, &[], false, false);

            let printed = console.said()[0];
            let unwrapped: Vec<String> = printed
                .split("\n\n")
                .map(|paragraph| paragraph.replace('\n', " "))
                .collect();

            let capitals = notice.yours.to_uppercase();
            let expected = whole_text(&notice).replace(&notice.yours, &capitals);
            assert_eq!(unwrapped.join("\n\n"), expected);
        }
    }

    #[test]
    fn no_line_is_longer_than_78() {
        for site in ["example.com", "cco.ccoverwatch.com", "homeassistant.local"] {
            for again in [false, true] {
                let (_, console) = show_for(site, &["yes", "agree"], again, again);

                let screen = screen(&console);
                assert!(screen.lines().count() > 25);
                for line in screen.lines() {
                    assert!(line.chars().count() <= 78, "{line:?}");
                    assert_eq!(line.trim_end(), line, "{line:?} ends with a space");
                }
            }
        }
    }

    /// The sentence that the data stays theirs is on a line of its own, in capitals, and it is
    /// the only line in capitals.
    #[test]
    fn yours_stands_alone_in_capitals() {
        let (_, console) = show_for("example.com", &[], false, false);

        let screen = screen(&console);
        let lines: Vec<&str> = screen.lines().collect();
        let at = lines
            .iter()
            .position(|line| *line == "YOUR DATA STAYS YOURS, AND DELETING IT IS IN YOUR HANDS.")
            .expect("the sentence is on a line of its own");

        assert_eq!(lines[at - 1], "");
        assert!(lines[at + 1].starts_with("You can delete one character or everything"));
        assert!(!screen.contains("Your data stays yours"));
        let in_capitals = lines
            .iter()
            .filter(|line| line.chars().any(char::is_alphabetic) && **line == line.to_uppercase())
            .count();
        assert_eq!(in_capitals, 1, "only that sentence is in capitals");
    }

    /// The title of the optional choice stands on a line of its own, right above the box.
    #[test]
    fn the_choice_has_its_title_above_it() {
        let (_, console) = show_for("example.com", &[], false, false);

        let screen = screen(&console);
        let lines: Vec<&str> = screen.lines().collect();
        let at = lines
            .iter()
            .position(|line| *line == "Contribute to Known Players")
            .expect("the title is on a line of its own");

        assert_eq!((lines[at - 1], lines[at + 1]), ("", ""));
        assert!(lines[at + 2].starts_with("[ ] Also share what my characters see"));
    }

    /// A name too long for a line is printed whole, on a line of its own.
    #[test]
    fn a_very_long_site_name_is_not_cut() {
        let site = "a".repeat(253);
        let (answer, console) = show_for(&site, &["", "agree"], false, false);

        let screen = screen(&console);
        assert_eq!(answer, Some(AGREED));
        assert_eq!(screen.matches(site.as_str()).count(), 4);
        for line in screen.lines() {
            assert!(
                line.chars().count() <= 78 || !line.contains(' '),
                "{line:?}"
            );
        }
    }

    #[test]
    fn two_questions_follow_in_this_order() {
        let (_, console) = show_for("example.com", &["", ""], false, false);

        let record = console.record();
        let first_question = record
            .iter()
            .position(|line| matches!(line, Line::Asked(_)))
            .expect("a question was asked");
        assert!(record[..first_question]
            .iter()
            .all(|line| matches!(line, Line::Said(_))));
        assert_eq!(record.len(), first_question + 2);

        let asked: Vec<String> = console
            .asked()
            .iter()
            .map(|prompt| prompt.replace('\n', " "))
            .collect();
        assert_eq!(
            asked,
            [
                "Also share what your characters see of other players with the site's Known \
                 Players list? Type yes to share, or press Enter for no:",
                "Type agree to go on, or press Enter to cancel:",
            ]
        );
    }

    #[test]
    fn the_form_never_asks_for_a_secret() {
        for typed in [&[][..], &["yes"], &["yes", "agree"]] {
            let (_, console) = show_for("example.com", typed, true, true);

            assert!(console
                .record()
                .iter()
                .all(|line| !matches!(line, Line::AskedSecret(_))));
        }
    }

    /// Enter at both questions shares nothing and cancels.
    #[test]
    fn enter_and_enter_cancels() {
        assert_eq!(answer_to(&["", ""]), Some(Answer::CANCELLED));
    }

    #[test]
    fn yes_then_agree_shares_and_agrees() {
        assert_eq!(answer_to(&["yes", "agree"]), Some(AGREED_AND_SHARED));
    }

    #[test]
    fn capitals_and_spaces_do_not_matter() {
        assert_eq!(answer_to(&["YES", "  Agree  "]), Some(AGREED_AND_SHARED));
        assert_eq!(answer_to(&[" Yes\r", "AGREE\r\n"]), Some(AGREED_AND_SHARED));
        assert_eq!(answer_to(&["\tyEs ", "\taGrEe"]), Some(AGREED_AND_SHARED));
    }

    #[test]
    fn y_is_a_yes() {
        assert_eq!(answer_to(&["y", "agree"]), Some(AGREED_AND_SHARED));
        assert_eq!(answer_to(&[" Y ", "agree"]), Some(AGREED_AND_SHARED));
    }

    #[test]
    fn enter_then_agree_does_not_share() {
        assert_eq!(answer_to(&["", "agree"]), Some(AGREED));
    }

    /// The word agree, typed at the question about sharing, is not a yes to sharing.
    #[test]
    fn agree_at_the_first_question_is_no_yes() {
        assert_eq!(answer_to(&["agree", "agree"]), Some(AGREED));
    }

    #[test]
    fn only_yes_and_y_share() {
        let not_a_yes = [
            "yes please",
            "yes yes",
            "yes.",
            "yes!",
            "yess",
            "ye",
            "yy",
            "yeah",
            "ok",
            "sure",
            "true",
            "1",
            "on",
            "no",
            "n",
            "x",
            "[x]",
            "share",
            "y e s",
            "\"yes\"",
            "ye\u{17f}",
            "\u{ff59}",
            "yes\u{200b}",
            "\u{feff}yes",
            "yes\u{0}",
        ];

        for typed in not_a_yes {
            assert_eq!(answer_to(&[typed, "agree"]), Some(AGREED), "{typed:?}");
        }
    }

    #[test]
    fn only_the_word_agree_agrees() {
        let not_agree = [
            "",
            " ",
            "yes",
            "y",
            "ok",
            "agreed",
            "agre",
            "agree.",
            "agree!",
            "I agree",
            "i agree",
            "agree agree",
            "agree yes",
            "a gree",
            "disagree",
            "not agree",
            "\"agree\"",
            "[ I agree ]",
            "\u{430}gree",
            "agr\u{435}e",
            "\u{ff41}gree",
            "agree\u{200b}",
            "\u{feff}agree",
            "agree\u{0}",
            "cancel",
        ];

        for typed in not_agree {
            assert_eq!(
                answer_to(&["yes", typed]),
                Some(Answer::CANCELLED),
                "{typed:?}"
            );
        }
    }

    #[test]
    fn a_cancel_after_yes_shares_nothing() {
        assert_eq!(answer_to(&["yes", ""]), Some(Answer::CANCELLED));
        assert_eq!(answer_to(&["y", "no"]), Some(Answer::CANCELLED));
    }

    #[test]
    fn input_ending_at_question_one_cancels() {
        let (answer, console) = show_for("example.com", &[], false, false);

        assert_eq!(answer, Some(Answer::CANCELLED));
        assert_eq!(console.asked().len(), 1, "nothing more is asked");
    }

    #[test]
    fn input_ending_at_question_two_cancels() {
        let (answer, console) = show_for("example.com", &["yes"], false, false);

        assert_eq!(answer, Some(Answer::CANCELLED));
        assert_eq!(console.asked().len(), 2);
    }

    #[test]
    fn nothing_is_said_after_the_last_answer() {
        for typed in [&["yes", "agree"][..], &["", ""], &["yes"], &[]] {
            let (_, console) = show_for("example.com", typed, false, false);

            assert!(matches!(console.record().last(), Some(Line::Asked(_))));
        }
    }

    #[test]
    fn the_first_time_says_nothing_of_before() {
        for share_now in [false, true] {
            let (_, console) = show_for("example.com", &["", ""], share_now, false);

            assert_eq!(screen(&console), FIRST_TIME);
        }
    }

    #[test]
    fn again_with_sharing_on_says_so_first() {
        let (_, console) = show_for("example.com", &["", ""], true, true);

        assert_eq!(
            screen(&console),
            format!(
                "You agreed before. \"Contribute to Known Players\" is ticked.\n\
                 Cancel changes nothing. To stop all sending: \"Unlink this PC\" (Settings) and\n\
                 \"Turn off\" (Home Assistant) in the window, or ccomem unlink and ccomem ha off\n\
                 \n\
                 {FIRST_TIME}"
            )
        );
        assert_eq!(console.said()[..3], agreed_before(true));
    }

    #[test]
    fn again_with_sharing_off_says_so_first() {
        let (_, console) = show_for("example.com", &["", ""], false, true);

        assert_eq!(
            screen(&console),
            format!(
                "You agreed before. \"Contribute to Known Players\" is not ticked.\n\
                 Cancel changes nothing. To stop all sending: \"Unlink this PC\" (Settings) and\n\
                 \"Turn off\" (Home Assistant) in the window, or ccomem unlink and ccomem ha off\n\
                 \n\
                 {FIRST_TIME}"
            )
        );
        assert_eq!(console.said()[..3], agreed_before(false));
    }

    /// Enter is a no to sharing even when sharing was on before: nothing is kept on by itself.
    #[test]
    fn again_enter_is_still_a_no_to_sharing() {
        let (answer, _) = show_for("example.com", &["", "agree"], true, true);
        assert_eq!(answer, Some(AGREED));

        let (answer, _) = show_for("example.com", &["yes", "agree"], false, true);
        assert_eq!(answer, Some(AGREED_AND_SHARED));

        let (answer, _) = show_for("example.com", &["", ""], true, true);
        assert_eq!(answer, Some(Answer::CANCELLED));
    }

    /// 5,000 made-up lines: none makes the form fail, none agrees unless it is the word agree,
    /// and none shares unless it is yes or y.
    #[test]
    fn no_agreement_without_the_word_agree() {
        let notice = notice("example.com").expect("a good name for a site");
        let mut lines = Lines::new(2026);
        let mut before = lines.line();
        let (mut agreed, mut shared, mut cancelled) = (0, 0, 0);

        for _ in 0..5_000 {
            let line = lines.line();

            // The line at the second question, after another made-up line at the first.
            let mut console = FakeConsole::new(&[before.as_str(), line.as_str()]);
            let answer = ConsoleForm::new(&mut console).show(&notice, false, false);
            let agrees = is_the_word(&line, "agree");
            let shares = is_the_word(&before, "yes") || is_the_word(&before, "y");
            let expected = Answer {
                agreed: agrees,
                share: agrees && shares,
            };
            assert_eq!(answer, Some(expected), "{before:?} then {line:?}");
            match (expected.agreed, expected.share) {
                (true, true) => shared += 1,
                (true, false) => agreed += 1,
                (false, _) => cancelled += 1,
            }

            // The same line at the first question, with the word agree after it.
            let mut console = FakeConsole::new(&[line.as_str(), "agree"]);
            let answer = ConsoleForm::new(&mut console).show(&notice, true, true);
            let expected = Answer {
                agreed: true,
                share: is_the_word(&line, "yes") || is_the_word(&line, "y"),
            };
            assert_eq!(answer, Some(expected), "{line:?} then agree");

            before = line;
        }

        assert!(agreed > 100, "{agreed} agreed without sharing");
        assert!(shared > 10, "{shared} agreed and shared");
        assert!(cancelled > 3_000, "{cancelled} cancelled");
    }

    #[test]
    fn wrap_leaves_a_text_that_fits_as_it_is() {
        assert_eq!(wrap("", 78), [""]);
        assert_eq!(wrap("one", 78), ["one"]);
        assert_eq!(wrap("one two", 7), ["one two"]);
        assert_eq!(
            wrap("[ I agree ]   [ Cancel ]", 78),
            ["[ I agree ]   [ Cancel ]"]
        );
    }

    #[test]
    fn wrap_breaks_at_the_last_fitting_space() {
        assert_eq!(wrap("one two", 6), ["one", "two"]);
        assert_eq!(wrap("aaa bb cc", 5), ["aaa", "bb cc"]);
        assert_eq!(wrap("aaa bb cc", 6), ["aaa bb", "cc"]);
        assert_eq!(wrap("a b c d e f", 3), ["a b", "c d", "e f"]);
        assert_eq!(wrap("a b c d e f", 1), ["a", "b", "c", "d", "e", "f"]);
    }

    #[test]
    fn wrap_counts_characters_and_not_bytes() {
        let text = "\u{e9}\u{e9}\u{e9} \u{e9}\u{e9}\u{e9} \u{1f600}";

        assert_eq!(
            wrap(text, 7),
            ["\u{e9}\u{e9}\u{e9} \u{e9}\u{e9}\u{e9}", "\u{1f600}"]
        );
    }

    /// A word that is too long for a line gets a line to itself.
    #[test]
    fn wrap_never_cuts_a_long_word() {
        assert_eq!(wrap("at abcdefghij only", 5), ["at", "abcdefghij", "only"]);
        assert_eq!(wrap("abcdefghij", 5), ["abcdefghij"]);
        assert_eq!(wrap("abcdefghij", 0), ["abcdefghij"]);
    }

    #[test]
    fn wrap_loses_nothing_of_any_text() {
        let mut lines = Lines::new(78);

        for _ in 0..2_000 {
            let text = lines.line().replace('\n', " ");
            for width in [0, 1, 7, 78] {
                let wrapped = wrap(&text, width);

                assert_eq!(wrapped.join(" "), text, "at {width}");
                for line in &wrapped {
                    assert!(
                        line.chars().count() <= width || !line.contains(' '),
                        "{line:?} at {width}"
                    );
                }
            }
        }
    }
}
