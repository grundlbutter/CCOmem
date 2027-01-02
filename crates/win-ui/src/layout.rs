//! What the window of the notice says, worked out from the notice. Nothing here calls Windows,
//! so tests hold all of it without opening a window. Where each text stands is worked out in
//! `notice_places.rs`.

#![forbid(unsafe_code)]

use ccomem_notice::{agreed_before, Answer, Notice, TICKED_BEFORE};
use windows_sys::Win32::UI::WindowsAndMessaging::IDCANCEL;

use crate::UiError;

/// The id of the button that agrees. The ids 1 to 11 belong to buttons that Windows makes
/// itself, and this is none of them, so Windows gives it back only when this button was
/// pressed.
pub(crate) const AGREE: i32 = 100;

/// The id of the button that cancels. It is the id Windows gives back when a window is closed
/// by its X, by Escape or by Alt+F4, so each of those is a cancel.
pub(crate) const CANCEL: i32 = IDCANCEL;

/// The width of a task dialog of this crate, in the units Windows measures a dialog in: a
/// quarter of the width of an average letter. At this width a line of the text holds about 80
/// characters. Left to itself, Windows would put each paragraph on one line of about 190.
pub(crate) const WIDTH: u32 = 240;

/// The most characters a word of a text may have. A task dialog breaks a line only between
/// words, and cuts a word that is longer than a line. The window of the notice would break
/// such a word in the middle, where a person cannot tell one name of a site from two. A word
/// of this length fits on a line whatever its letters are: measured with the widest letter, a
/// line holds 41.
pub(crate) const LONGEST_WORD: usize = 36;

/// What a person answered before the notice is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Before {
    /// The notice is new to them. With `ticked_once` they ticked the box some time ago, for an
    /// answer that does not count any more.
    New {
        /// They ticked the box then.
        ticked_once: bool,
    },
    /// They agreed, and look at their choices again.
    Agreed {
        /// The box as they left it.
        share_now: bool,
    },
}

/// One paragraph of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Paragraph {
    /// It stands out.
    pub(crate) bold: bool,
    /// Its words. Lines that belong together are parted by `\n`.
    pub(crate) text: String,
}

/// The window as it will be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The words on the bar of the window.
    pub(crate) title: String,
    /// The large line at the top.
    pub(crate) main_line: String,
    /// The text below it, from top to bottom.
    pub(crate) paragraphs: Vec<Paragraph>,
    /// The bold line above the box.
    pub(crate) box_title: String,
    /// The words beside the box.
    pub(crate) box_words: String,
    /// The line below the box, when there is one.
    pub(crate) below_box: Option<String>,
    /// Whether the box starts ticked.
    pub(crate) box_ticked: bool,
    /// The line at the foot of the window.
    pub(crate) footer: String,
    /// The buttons from left to right: the id of each, and its words.
    pub(crate) buttons: [(i32, String); 2],
    /// The id of the button that Enter presses.
    pub(crate) default_button: i32,
}

/// How a person ended the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pressed {
    /// The id of the button.
    pub(crate) button: i32,
    /// Whether the box was ticked at that moment.
    pub(crate) box_ticked: bool,
}

/// The window for a notice.
///
/// The sentence that the data stays the person's own is the large line. The text below it is
/// the heading and then what the program reads, what it sends, how to delete and how to see
/// what would be sent. A person who agreed before reads first how their choice stands and what
/// Cancel does. The optional choice has its title in bold and below it the box, how to change
/// the choices later is the line at the foot, and the two buttons are the only ones.
///
/// The box starts ticked only for a person who agreed before and ticked it then. To anybody
/// else it is shown empty. Who ticked it once before is told so beside it.
///
/// A notice with a word of more than [`LONGEST_WORD`] characters is refused. Only the name of
/// a site can be that long.
pub(crate) fn layout(notice: &Notice, before: Before) -> Result<Layout, UiError> {
    let plain = |text: &String| Paragraph {
        bold: false,
        text: text.clone(),
    };
    let mut paragraphs = Vec::new();
    if let Before::Agreed { share_now } = before {
        paragraphs.push(Paragraph {
            bold: false,
            text: agreed_before(share_now).join("\n"),
        });
    }
    paragraphs.push(Paragraph {
        bold: true,
        text: notice.heading.clone(),
    });
    paragraphs.extend(
        [
            &notice.reads,
            &notice.sends,
            &notice.home,
            &notice.deleting,
            &notice.preview,
        ]
        .map(plain),
    );
    let too_long = |text: &str| {
        text.split_whitespace()
            .any(|word| word.chars().count() > LONGEST_WORD)
    };
    if paragraphs.iter().any(|one| too_long(&one.text)) {
        return Err(UiError::WordTooLong);
    }

    Ok(Layout {
        title: notice.title.clone(),
        main_line: notice.yours.clone(),
        paragraphs,
        box_title: notice.share_title.clone(),
        box_words: notice.share.clone(),
        below_box: (before == Before::New { ticked_once: true }).then(|| TICKED_BEFORE.to_string()),
        box_ticked: before == Before::Agreed { share_now: true },
        footer: notice.later.clone(),
        buttons: [
            (AGREE, notice.agree.clone()),
            (CANCEL, notice.cancel.clone()),
        ],
        default_button: CANCEL,
    })
}

/// The answer that a pressed button and the box stand for. Only the button that agrees
/// agrees, and the choice about sharing is the state of the box at that moment. Whatever else
/// ended the window is a cancel, which shares nothing.
pub(crate) fn answer(pressed: Pressed) -> Answer {
    if pressed.button == AGREE {
        Answer {
            agreed: true,
            share: pressed.box_ticked,
        }
    } else {
        Answer::CANCELLED
    }
}

/// A text as Windows reads it: in UTF-16, ended by a zero. A zero inside a text would end it
/// early and hide the rest, so one is left out.
pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16()
        .filter(|unit| *unit != 0)
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use ccomem_notice::{agreed_before, notice, whole_text, Answer, Notice, TICKED_BEFORE};

    use super::{
        answer, layout, wide, Before, Layout, Paragraph, Pressed, AGREE, CANCEL, LONGEST_WORD,
    };
    use crate::UiError;

    /// The three sites a notice in this repository is ever made for.
    const SITES: [&str; 3] = ["example.com", "cco.ccoverwatch.com", "homeassistant.local"];

    /// Every way a person can come to the notice.
    const BEFORE: [Before; 4] = [
        Before::New { ticked_once: false },
        Before::New { ticked_once: true },
        Before::Agreed { share_now: false },
        Before::Agreed { share_now: true },
    ];

    /// Texts with letters of every kind, and none with a zero in it.
    const TEXTS: [&str; 10] = [
        "",
        "a",
        "I agree",
        "A text with \"ccomem preview\".",
        "two\nlines",
        "caf\u{e9}",
        "\u{1f600} and \u{10ffff}",
        "\u{1}\u{7f}\u{80}\u{7ff}\u{800}",
        "\u{d7ff}\u{e000}\u{ffff}\u{10000}",
        "   ",
    ];

    fn notice_for(site: &str) -> Notice {
        notice(site).expect("a good name for a site")
    }

    fn window_for(notice: &Notice, before: Before) -> Layout {
        layout(notice, before).expect("a notice the window can show")
    }

    /// The window for example.com, as a person sees it the first time.
    fn first_time() -> Layout {
        window_for(&notice_for("example.com"), BEFORE[0])
    }

    /// Every word of these texts, sorted, without the marks that the whole text draws a box
    /// and two buttons with. Two lists are equal when the same words stand in both, each as
    /// often, whatever the order of the parts.
    fn words(texts: &[String]) -> Vec<String> {
        let mut words: Vec<String> = texts
            .iter()
            .flat_map(|text| text.split_whitespace())
            .filter(|word| *word != "[" && *word != "]")
            .map(str::to_string)
            .collect();
        words.sort();
        words
    }

    /// Every text of a window that a person reads.
    fn texts(window: &Layout) -> Vec<String> {
        let mut texts = vec![
            window.title.clone(),
            window.main_line.clone(),
            window.box_title.clone(),
            window.box_words.clone(),
            window.footer.clone(),
            window.buttons[0].1.clone(),
            window.buttons[1].1.clone(),
        ];
        texts.extend(window.paragraphs.iter().map(|one| one.text.clone()));
        texts.extend(window.below_box.clone());
        texts
    }

    /// The bar, the large line, the text in the order of the design, and the bold heading.
    #[test]
    fn each_part_stands_in_its_place() {
        for site in SITES {
            let notice = notice_for(site);
            let window = window_for(&notice, BEFORE[0]);

            assert_eq!(window.title, notice.title);
            assert_eq!(window.main_line, notice.yours);
            let parts = [
                (true, &notice.heading),
                (false, &notice.reads),
                (false, &notice.sends),
                (false, &notice.home),
                (false, &notice.deleting),
                (false, &notice.preview),
            ];
            let expected = parts.map(|(bold, text)| Paragraph {
                bold,
                text: text.clone(),
            });
            assert_eq!(window.paragraphs, expected);
            assert_eq!(window.box_title, notice.share_title);
            assert_eq!(window.box_words, notice.share);
            assert_eq!(window.footer, notice.later);
            assert_eq!(
                window.buttons,
                [(100, "I agree".to_string()), (2, "Cancel".to_string())]
            );
        }
        assert_eq!(
            first_time().main_line,
            "Your data stays yours, and deleting it is in your hands."
        );
        assert_eq!(first_time().box_title, "Contribute to Known Players");
    }

    /// A person who agreed before reads first how their choice stands and what Cancel does:
    /// the lines the console form says first. Nobody else reads them.
    #[test]
    fn who_agreed_before_reads_that_first() {
        for site in SITES {
            let notice = notice_for(site);
            let first_time = window_for(&notice, BEFORE[0]).paragraphs;

            for share_now in [false, true] {
                let again = window_for(&notice, Before::Agreed { share_now }).paragraphs;
                assert_eq!(again[0].text, agreed_before(share_now).join("\n"));
                assert!(!again[0].bold);
                assert_eq!(again[1..], first_time);
            }
            for text in texts(&window_for(&notice, BEFORE[1])) {
                assert!(!text.contains("You agreed before"), "{text:?}");
            }
        }
    }

    /// Who ticked the box once, for an answer that does not count any more, is told so. The
    /// box is empty all the same.
    #[test]
    fn a_tick_of_long_ago_is_told_and_not_made() {
        for before in BEFORE {
            let window = window_for(&notice_for("example.com"), before);

            let told = before == Before::New { ticked_once: true };
            assert_eq!(window.below_box.as_deref(), told.then_some(TICKED_BEFORE));
        }
    }

    /// The box starts ticked only for a person who agreed before and ticked it themselves.
    #[test]
    fn the_box_is_ticked_only_as_they_left_it() {
        let ticked = BEFORE.map(|before| window_for(&notice_for("example.com"), before).box_ticked);

        assert_eq!(ticked, [false, false, false, true]);
    }

    /// Enter presses the default button, and that is Cancel, however the window is shown. It
    /// has the id that Windows gives when a window is closed by its X, by Escape or by Alt+F4.
    #[test]
    fn enter_presses_cancel() {
        for before in BEFORE {
            let window = window_for(&notice_for("example.com"), before);

            assert_eq!(window.default_button, CANCEL);
            assert_eq!(window.buttons[1], (CANCEL, "Cancel".to_string()));
        }
        assert_eq!(CANCEL, 2);
    }

    /// The ids 1 to 11 belong to buttons that Windows makes itself (OK, Cancel, Yes, Close and
    /// so on), and 0 is what it gives when nothing was pressed.
    #[test]
    fn agree_is_no_id_of_windows_own() {
        assert_eq!(AGREE, 100);
        assert!(!(0..=11).contains(&AGREE));
    }

    /// The window says what the whole text of the notice says: the same words, each as often.
    /// Only the order of the parts differs, and the marks drawn for the box and the buttons.
    #[test]
    fn the_window_says_all_of_the_notice() {
        for site in SITES {
            let notice = notice_for(site);
            let whole = whole_text(&notice);

            for before in BEFORE {
                let more: Vec<&str> = match before {
                    Before::New { ticked_once: false } => Vec::new(),
                    Before::New { ticked_once: true } => vec![TICKED_BEFORE],
                    Before::Agreed { share_now } => agreed_before(share_now).to_vec(),
                };
                assert_eq!(
                    words(&texts(&window_for(&notice, before))),
                    words(&[whole.clone(), more.join(" ")]),
                    "{site} {before:?}"
                );
            }
        }
    }

    /// The name of the site stands whole in the text, with the full stop or the comma after
    /// it, as long as a word may be.
    #[test]
    fn a_word_may_have_36_characters() {
        assert_eq!(LONGEST_WORD, 36);

        for site in ["W".repeat(35), "a".repeat(35), "-".repeat(35)] {
            let notice = notice_for(&site);
            for before in BEFORE {
                let text = texts(&window_for(&notice, before)).join(" ");

                assert_eq!(text.matches(site.as_str()).count(), 4);
            }
        }
    }

    /// The window is not shown with a name of a site that it would have to break.
    #[test]
    fn a_site_too_long_to_show_is_refused() {
        let too_long = [
            "W".repeat(36),
            "a".repeat(37),
            "a".repeat(253),
            format!("cco.ccoverwatch.com.{}.example.com", "a".repeat(40)),
        ];

        for site in too_long {
            let notice = notice_for(&site);
            for before in BEFORE {
                assert_eq!(layout(&notice, before), Err(UiError::WordTooLong), "{site}");
            }
        }
    }

    #[test]
    fn only_the_agree_button_agrees() {
        for button in (-20..=300).chain([i32::MIN, i32::MAX, 65_536 + 100, -100]) {
            for box_ticked in [false, true] {
                let answer = answer(Pressed { button, box_ticked });

                if button == 100 {
                    assert!(answer.agreed, "{button}");
                } else {
                    assert_eq!(answer, Answer::CANCELLED, "{button} {box_ticked}");
                }
            }
        }
    }

    /// The choice about sharing is the state of the box at the moment of agreeing.
    #[test]
    fn the_box_counts_as_it_was_when_agreeing() {
        let ticked = Pressed {
            button: AGREE,
            box_ticked: true,
        };
        let empty = Pressed {
            button: AGREE,
            box_ticked: false,
        };

        assert_eq!(
            answer(ticked),
            Answer {
                agreed: true,
                share: true
            }
        );
        assert_eq!(
            answer(empty),
            Answer {
                agreed: true,
                share: false
            }
        );
    }

    /// A ticked box in a window that was cancelled or closed shares nothing.
    #[test]
    fn a_cancel_with_the_box_shares_nothing() {
        for button in [CANCEL, 0, 1, 8] {
            let pressed = Pressed {
                button,
                box_ticked: true,
            };

            assert_eq!(answer(pressed), Answer::CANCELLED);
            assert!(!answer(pressed).share);
        }
    }

    /// Windows reads a text up to its first zero. Each text ends with one, and has no other.
    #[test]
    fn wide_text_ends_with_its_only_zero() {
        let with_zeros = ["\0", "a\0b", "\0a", "a\0", "\0\0a\0\0b\0"];

        for text in TEXTS.iter().chain(&with_zeros) {
            let wide = wide(text);

            assert_eq!(wide.last(), Some(&0), "{text:?}");
            let zeros = wide.iter().filter(|unit| **unit == 0).count();
            assert_eq!(zeros, 1, "{text:?}");
        }
    }

    /// What Windows reads is the text itself, in UTF-16.
    #[test]
    fn wide_text_reads_back_as_it_was() {
        for text in TEXTS {
            let wide = wide(text);
            let (zero, units) = wide.split_last().expect("at least the ending zero");

            assert_eq!(*zero, 0);
            assert_eq!(String::from_utf16(units).ok().as_deref(), Some(text));
            assert_eq!(units, text.encode_utf16().collect::<Vec<u16>>());
        }
    }

    /// A zero inside a text would end it early in the window and hide the rest. It is left
    /// out, and everything else stays.
    #[test]
    fn a_zero_inside_a_text_is_left_out() {
        let shown = [
            ("\0", ""),
            ("a\0b", "ab"),
            ("\0a", "a"),
            ("a\0", "a"),
            ("\0\0a\0\0b\0", "ab"),
            ("I agree\0 (not)", "I agree (not)"),
        ];

        for (text, rest) in shown {
            let wide = wide(text);
            let (_, units) = wide.split_last().expect("at least the ending zero");

            assert_eq!(String::from_utf16(units).ok().as_deref(), Some(rest));
        }
    }
}
