//! What the window shows and how it is set up, worked out from the notice. Nothing here calls
//! Windows, so tests hold all of it without opening a window.

#![forbid(unsafe_code)]

use ccomem_notice::{agreed_before, Answer, Notice};
use windows_sys::Win32::UI::Controls::{
    TDF_ALLOW_DIALOG_CANCELLATION, TDF_VERIFICATION_FLAG_CHECKED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::IDCANCEL;

use crate::UiError;

/// The id of the button that agrees. The ids 1 to 11 belong to buttons that Windows makes
/// itself, and this is none of them, so Windows gives it back only when this button was
/// pressed.
pub(crate) const AGREE: i32 = 100;

/// The id of the button that cancels. It is the id Windows gives back when a window is closed
/// by its X, by Escape or by Alt+F4, so each of those is a cancel.
pub(crate) const CANCEL: i32 = IDCANCEL;

/// The width of the window, in the units Windows measures a dialog in: a quarter of the width
/// of an average letter. At this width a line of the text holds about 80 characters. Left to
/// itself, Windows would put each paragraph on one line of about 190.
pub(crate) const WIDTH: u32 = 240;

/// The most characters a word of the text may have. Windows breaks a line only between words.
/// A word that is longer than a line is cut, and three dots stand for the rest. A word of this
/// length fits on a line whatever its letters are: measured with the widest letter, a line
/// holds 41.
pub(crate) const LONGEST_WORD: usize = 36;

/// The window as it will be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The words on the bar of the window.
    pub(crate) title: String,
    /// The large line at the top.
    pub(crate) main_line: String,
    /// The text below it. Its lines are parted by `\n`.
    pub(crate) content: String,
    /// The words beside the box.
    pub(crate) box_words: String,
    /// The line at the foot of the window.
    pub(crate) footer: String,
    /// The buttons from left to right: the id Windows gives back for each, and its words.
    pub(crate) buttons: [(i32, String); 2],
    /// The id of the button that Enter presses.
    pub(crate) default_button: i32,
    /// The switches of the task dialog, as Windows numbers them.
    pub(crate) flags: i32,
    /// The width of the window: see [`WIDTH`].
    pub(crate) width: u32,
}

/// How a person ended the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pressed {
    /// The id of the button, as Windows gave it back.
    pub(crate) button: i32,
    /// Whether the box was ticked at that moment.
    pub(crate) box_ticked: bool,
}

/// The window for a notice.
///
/// The sentence that the data stays the person's own is the large line. The text below it is
/// the heading and then what the program reads, what it sends, how to delete and how to see
/// what would be sent. A person who agreed before (`again`) reads two lines above that: how
/// their choice stands, and what Cancel does. The optional choice is the box, how to change
/// the choices later is the line at the foot, and the two buttons are the only ones.
///
/// The box starts ticked only for a person who agreed before and ticked it then. The first
/// time it is empty, whatever `share_now` says.
///
/// A notice with a word of more than [`LONGEST_WORD`] characters is refused, because the
/// window would not show that word whole. Only the name of a site can be that long.
pub(crate) fn layout(notice: &Notice, share_now: bool, again: bool) -> Result<Layout, UiError> {
    let mut paragraphs = Vec::new();
    if again {
        paragraphs.push(agreed_before(share_now).join("\n"));
    }
    for part in [
        &notice.heading,
        &notice.reads,
        &notice.sends,
        &notice.home,
        &notice.deleting,
        &notice.preview,
    ] {
        paragraphs.push(part.clone());
    }
    let content = paragraphs.join("\n\n");
    if content
        .split_whitespace()
        .any(|word| word.chars().count() > LONGEST_WORD)
    {
        return Err(UiError::WordTooLong);
    }

    // The first switch lets the window be closed by its X, by Escape and by Alt+F4.
    let mut flags = TDF_ALLOW_DIALOG_CANCELLATION;
    if share_now && again {
        flags |= TDF_VERIFICATION_FLAG_CHECKED;
    }

    Ok(Layout {
        title: notice.title.clone(),
        main_line: notice.yours.clone(),
        content,
        box_words: notice.share.clone(),
        footer: notice.later.clone(),
        buttons: [
            (AGREE, notice.agree.clone()),
            (CANCEL, notice.cancel.clone()),
        ],
        default_button: CANCEL,
        flags,
        width: WIDTH,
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
    use ccomem_notice::{agreed_before, notice, whole_text, Answer, Notice};
    use windows_sys::Win32::UI::Controls::{
        TDF_CALLBACK_TIMER, TDF_ENABLE_HYPERLINKS, TDF_USE_COMMAND_LINKS,
        TDF_USE_COMMAND_LINKS_NO_ICON, TDF_USE_HICON_FOOTER, TDF_USE_HICON_MAIN,
        TDF_VERIFICATION_FLAG_CHECKED,
    };

    use super::{answer, layout, wide, Layout, Pressed, AGREE, CANCEL, LONGEST_WORD, WIDTH};
    use crate::UiError;

    /// The text of the window for the site example.com, written out. The large line above it
    /// and the box below it are not part of it.
    const TEXT_FOR_EXAMPLE_COM: &str = "\
Before this PC sends anything: what happens with your data\n\
\n\
What this program reads: your own characters in the game on this PC: their equipment, bag, \
silver, warehouses and bank counts. It reads; it never changes the game.\n\
\n\
What it sends, and where: nothing, until you link this PC to your account at example.com \
or set up your own Home Assistant. Once this PC is linked, it sends those lists about once a \
minute while you play, signed, over an encrypted connection, to example.com only. You choose \
which characters are sent.\n\
\n\
Home Assistant is a choice of its own and needs no link. Once you set it up with \"ccomem ha \
setup\", this PC sends the names, levels and silver of all your characters, who is online, and \
your totals to the address you give, and nowhere else. \"ccomem ha off\" stops that.\n\
\n\
You can delete one character or everything at any time, yourself, in your account: sign in at \
example.com, open My data, then Options. Deleting everything also unlinks your PCs. \"ccomem \
unlink\" stops all sending to example.com at once. A PC that is unlinked there stops at its next \
upload, which the site refuses.\n\
\n\
You can see exactly what would be sent to your account with \"ccomem preview\".";

    /// The three sites a notice in this repository is ever made for.
    const SITES: [&str; 3] = ["example.com", "cco.ccoverwatch.com", "homeassistant.local"];

    /// Every way the box and the word "again" can be set.
    const BOX_AND_AGAIN: [(bool, bool); 4] =
        [(false, false), (false, true), (true, false), (true, true)];

    /// Texts with letters of every kind, and none with a zero in it.
    const TEXTS: [&str; 10] = [
        "",
        "a",
        "I agree",
        "You can see exactly what would be sent to your account with \"ccomem preview\".",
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

    fn for_example_com() -> Notice {
        notice_for("example.com")
    }

    fn window_for(notice: &Notice, share_now: bool, again: bool) -> Layout {
        layout(notice, share_now, again).expect("a notice the window can show")
    }

    /// The window for example.com, as a person sees it the first time.
    fn first_time() -> Layout {
        window_for(&for_example_com(), false, false)
    }

    /// Every word of these texts, sorted, without the marks that the whole text draws a box
    /// and two buttons with. Two lists are equal when the same words stand in both, each as
    /// often, whatever the order of the parts.
    fn words(texts: &[&str]) -> Vec<String> {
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
    fn texts(window: &Layout) -> [&str; 7] {
        [
            &window.title,
            &window.main_line,
            &window.content,
            &window.box_words,
            &window.footer,
            &window.buttons[0].1,
            &window.buttons[1].1,
        ]
    }

    #[test]
    fn the_bar_has_the_title_of_the_notice() {
        assert_eq!(first_time().title, "CCOmem: your data and your choices");
        for site in SITES {
            let notice = notice_for(site);
            assert_eq!(window_for(&notice, false, false).title, notice.title);
        }
    }

    /// The line that stands out most is the one about the person's right to their data.
    #[test]
    fn the_large_line_says_the_data_is_theirs() {
        assert_eq!(
            first_time().main_line,
            "Your data stays yours, and deleting it is in your hands."
        );
        for site in SITES {
            let notice = notice_for(site);
            for (share_now, again) in BOX_AND_AGAIN {
                assert_eq!(
                    window_for(&notice, share_now, again).main_line,
                    notice.yours
                );
            }
        }
    }

    #[test]
    fn the_text_the_first_time_word_for_word() {
        for share_now in [false, true] {
            let window = window_for(&for_example_com(), share_now, false);

            assert_eq!(window.content, TEXT_FOR_EXAMPLE_COM);
        }
    }

    /// The text is six parts of the notice in the order of the design, with an empty line
    /// between two of them.
    #[test]
    fn the_text_is_six_parts_of_the_notice() {
        for site in SITES {
            let notice = notice_for(site);
            let parts = [
                notice.heading.as_str(),
                notice.reads.as_str(),
                notice.sends.as_str(),
                notice.home.as_str(),
                notice.deleting.as_str(),
                notice.preview.as_str(),
            ];

            assert_eq!(
                window_for(&notice, false, false).content,
                parts.join("\n\n")
            );
        }
    }

    /// A person who agreed before reads first how their choice stands and what Cancel does:
    /// the two lines the console form says first. An empty line parts them from the rest.
    #[test]
    fn again_two_lines_come_first() {
        let on = window_for(&for_example_com(), true, true);
        assert_eq!(
            on.content,
            format!(
                "You agreed before. Sharing sightings is on.\n\
                 Cancel changes nothing. To stop all sending: ccomem unlink and ccomem ha off\n\
                 \n\
                 {TEXT_FOR_EXAMPLE_COM}"
            )
        );

        let off = window_for(&for_example_com(), false, true);
        assert_eq!(
            off.content,
            format!(
                "You agreed before. Sharing sightings is off.\n\
                 Cancel changes nothing. To stop all sending: ccomem unlink and ccomem ha off\n\
                 \n\
                 {TEXT_FOR_EXAMPLE_COM}"
            )
        );
    }

    /// The two lines are the ones the notice itself gives, so a console and a window say the
    /// same.
    #[test]
    fn the_two_lines_are_those_of_the_notice() {
        for site in SITES {
            let notice = notice_for(site);
            let first_time = window_for(&notice, false, false).content;

            for share_now in [false, true] {
                let [stands, cancel] = agreed_before(share_now);
                assert_eq!(
                    window_for(&notice, share_now, true).content,
                    format!("{stands}\n{cancel}\n\n{first_time}")
                );
            }
        }
    }

    #[test]
    fn the_first_time_says_nothing_of_before() {
        for share_now in [false, true] {
            let window = window_for(&for_example_com(), share_now, false);

            for text in texts(&window) {
                assert!(!text.contains("You agreed before"), "{text:?}");
                assert!(!text.contains("Cancel changes nothing"), "{text:?}");
            }
        }
    }

    #[test]
    fn the_box_has_the_words_of_the_choice() {
        let window = first_time();
        assert!(window
            .box_words
            .starts_with("Also share what my characters see of other players "));
        assert!(window
            .box_words
            .ends_with("Off unless you tick it. Never about your own characters."));

        for site in SITES {
            let notice = notice_for(site);
            for (share_now, again) in BOX_AND_AGAIN {
                assert_eq!(
                    window_for(&notice, share_now, again).box_words,
                    notice.share
                );
            }
        }
    }

    #[test]
    fn the_foot_says_how_to_change_it_later() {
        assert_eq!(
            first_time().footer,
            "You can change these choices at any time with \"ccomem consent\"."
        );
        for site in SITES {
            let notice = notice_for(site);
            assert_eq!(window_for(&notice, true, true).footer, notice.later);
        }
    }

    /// Two buttons and no other: the one that agrees on the left, Cancel on the right.
    #[test]
    fn two_buttons_agree_then_cancel() {
        for (share_now, again) in BOX_AND_AGAIN {
            let window = window_for(&for_example_com(), share_now, again);

            assert_eq!(
                window.buttons,
                [(100, "I agree".to_string()), (2, "Cancel".to_string())]
            );
            assert_eq!(window.buttons[0].0, AGREE);
            assert_eq!(window.buttons[1].0, CANCEL);
        }
    }

    /// Enter presses the default button, and that is Cancel, however the window is shown.
    #[test]
    fn enter_presses_cancel() {
        for site in SITES {
            for (share_now, again) in BOX_AND_AGAIN {
                let window = window_for(&notice_for(site), share_now, again);

                assert_eq!(window.default_button, CANCEL);
                assert_eq!(window.default_button, window.buttons[1].0);
                assert_ne!(window.default_button, window.buttons[0].0);
                assert_eq!(window.buttons[1].1, "Cancel");
            }
        }
    }

    /// Windows gives the id 2 when a window is closed by its X, by Escape or by Alt+F4. The
    /// Cancel button has that id, so each of those is a cancel.
    #[test]
    fn cancel_is_what_a_closed_window_gives() {
        assert_eq!(CANCEL, 2);
    }

    /// The ids 1 to 11 belong to buttons that Windows makes itself (OK, Cancel, Yes, Close and
    /// so on), and 0 is what it gives when nothing was pressed. The button that agrees has
    /// none of those, so Windows gives its id back only when that button was pressed.
    #[test]
    fn agree_is_no_id_of_windows_own() {
        assert_eq!(AGREE, 100);
        assert!(!(0..=11).contains(&AGREE));
        assert_ne!(AGREE, CANCEL);
    }

    /// The box starts ticked only for a person who agreed before and ticked it themselves.
    #[test]
    fn the_box_is_ticked_only_as_they_left_it() {
        for site in SITES {
            for (share_now, again) in BOX_AND_AGAIN {
                let window = window_for(&notice_for(site), share_now, again);

                let ticked = window.flags & TDF_VERIFICATION_FLAG_CHECKED != 0;
                assert_eq!(ticked, share_now && again, "{share_now} {again}");
            }
        }
    }

    /// The first time the box is empty, whatever the caller says about it: nothing is ticked
    /// for a person.
    #[test]
    fn the_first_time_the_box_is_empty() {
        for share_now in [false, true] {
            let window = window_for(&for_example_com(), share_now, false);

            assert_eq!(window.flags & TDF_VERIFICATION_FLAG_CHECKED, 0);
            assert_eq!(window.flags & 0x100, 0);
        }
    }

    /// The switches as numbers: 8 lets the window be closed by its X, by Escape and by
    /// Alt+F4, and 0x100 ticks the box. Nothing else is switched on.
    #[test]
    fn the_switches_are_these_and_no_other() {
        let notice = for_example_com();

        assert_eq!(window_for(&notice, false, false).flags, 0x8);
        assert_eq!(window_for(&notice, true, false).flags, 0x8);
        assert_eq!(window_for(&notice, false, true).flags, 0x8);
        assert_eq!(window_for(&notice, true, true).flags, 0x108);
    }

    /// No links (so the text is shown as it is), no timer, no picture of the program's own,
    /// and no buttons drawn as links.
    #[test]
    fn no_links_no_timer_no_picture() {
        let off = [
            TDF_ENABLE_HYPERLINKS,
            TDF_CALLBACK_TIMER,
            TDF_USE_HICON_MAIN,
            TDF_USE_HICON_FOOTER,
            TDF_USE_COMMAND_LINKS,
            TDF_USE_COMMAND_LINKS_NO_ICON,
        ];

        for (share_now, again) in BOX_AND_AGAIN {
            let window = window_for(&for_example_com(), share_now, again);
            for switch in off {
                assert_eq!(window.flags & switch, 0, "{switch:#x}");
            }
        }
    }

    #[test]
    fn the_width_is_240_units() {
        assert_eq!(WIDTH, 240);
        for (share_now, again) in BOX_AND_AGAIN {
            assert_eq!(window_for(&for_example_com(), share_now, again).width, 240);
        }
    }

    /// The window says what the whole text of the notice says: the same words, each as often.
    /// Only the order of the parts differs, and the marks drawn for the box and the buttons.
    #[test]
    fn the_window_says_all_of_the_notice() {
        for site in SITES {
            let notice = notice_for(site);
            let whole = whole_text(&notice);

            for share_now in [false, true] {
                let window = window_for(&notice, share_now, false);
                assert_eq!(words(&texts(&window)), words(&[&whole]), "{site}");
            }
        }
    }

    /// Looking again, the window says all of the notice and the two lines, and nothing more.
    #[test]
    fn again_it_says_the_notice_and_two_lines() {
        for site in SITES {
            let notice = notice_for(site);
            let whole = whole_text(&notice);

            for share_now in [false, true] {
                let window = window_for(&notice, share_now, true);
                let [stands, cancel] = agreed_before(share_now);
                assert_eq!(
                    words(&texts(&window)),
                    words(&[&whole, stands, cancel]),
                    "{site}"
                );
            }
        }
    }

    /// Each part of the notice stands in one place of the window.
    #[test]
    fn each_part_stands_in_its_place() {
        let notice = for_example_com();
        let window = first_time();

        assert_eq!(window.title, notice.title);
        assert_eq!(window.main_line, notice.yours);
        for part in [
            &notice.heading,
            &notice.reads,
            &notice.sends,
            &notice.home,
            &notice.deleting,
            &notice.preview,
        ] {
            assert_eq!(window.content.matches(part.as_str()).count(), 1, "{part}");
        }
        assert!(!window.content.contains(&notice.yours));
        assert!(!window.content.contains(&notice.share));
        assert!(!window.content.contains(&notice.later));
        assert_eq!(window.box_words, notice.share);
        assert_eq!(window.footer, notice.later);
        assert_eq!(window.buttons[0].1, notice.agree);
        assert_eq!(window.buttons[1].1, notice.cancel);
    }

    /// In the words of a button and beside the box, Windows does not show an `&`: it takes it
    /// as the mark of a key. The notice has none there, so those words are shown as they are.
    #[test]
    fn no_word_is_read_as_the_mark_of_a_key() {
        for site in SITES {
            for (share_now, again) in BOX_AND_AGAIN {
                let window = window_for(&notice_for(site), share_now, again);

                assert!(!window.box_words.contains('&'));
                assert!(!window.buttons[0].1.contains('&'));
                assert!(!window.buttons[1].1.contains('&'));
            }
        }
    }

    /// The large line, the box and the foot have less room for a word than the text has, and
    /// their words do not depend on the site. None of them is long.
    #[test]
    fn the_words_around_the_text_are_short() {
        for site in SITES {
            let window = window_for(&notice_for(site), true, true);

            for text in [&window.main_line, &window.box_words, &window.footer] {
                for word in text.split_whitespace() {
                    assert!(word.chars().count() <= 20, "{word:?}");
                }
                assert!(!text.contains(site));
            }
        }
    }

    /// Windows breaks a line only between words. A word of up to 36 characters fits on a line
    /// whatever its letters are: measured with the widest letter, 41 characters still fit.
    #[test]
    fn a_word_may_have_36_characters() {
        assert_eq!(LONGEST_WORD, 36);

        // In the text, the name of the site is followed by a full stop or a comma.
        for site in ["W".repeat(35), "a".repeat(35), "-".repeat(35)] {
            let notice = notice_for(&site);
            for (share_now, again) in BOX_AND_AGAIN {
                let window = window_for(&notice, share_now, again);

                assert_eq!(window.content.matches(site.as_str()).count(), 4);
                let longest = window
                    .content
                    .split_whitespace()
                    .map(|word| word.chars().count())
                    .max();
                assert_eq!(longest, Some(36));
            }
        }
    }

    /// A longer word would be cut by Windows, with three dots in its place. The window is
    /// not shown with a name of a site that a person could not read whole.
    #[test]
    fn a_site_too_long_to_show_is_refused() {
        let too_long = [
            "W".repeat(36),
            "a".repeat(36),
            "a".repeat(37),
            "a".repeat(100),
            "a".repeat(253),
            format!("cco.ccoverwatch.com.{}.example.com", "a".repeat(40)),
        ];

        for site in too_long {
            let notice = notice_for(&site);
            for (share_now, again) in BOX_AND_AGAIN {
                assert_eq!(
                    layout(&notice, share_now, again),
                    Err(UiError::WordTooLong),
                    "{site}"
                );
            }
        }
    }

    /// The three sites of this repository are far from that limit.
    #[test]
    fn the_sites_of_this_repository_fit() {
        for site in SITES {
            for (share_now, again) in BOX_AND_AGAIN {
                assert!(
                    layout(&notice_for(site), share_now, again).is_ok(),
                    "{site}"
                );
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

    /// Every text of every window goes to Windows whole.
    #[test]
    fn no_text_of_the_window_has_a_zero() {
        for site in SITES {
            for (share_now, again) in BOX_AND_AGAIN {
                let window = window_for(&notice_for(site), share_now, again);

                for text in texts(&window) {
                    assert!(!text.is_empty());
                    assert!(!text.contains('\0'));
                    assert_eq!(wide(text).len(), text.encode_utf16().count() + 1);
                }
            }
        }
    }
}
