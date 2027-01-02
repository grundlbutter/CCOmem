//! The words of the notice, as `docs/DESIGN.md` section 6 gives them, and the lines for a person
//! who looks at their choices again.

use std::fmt;

/// The version of the notice's words. It goes up when the words change what a person agrees
/// to, and a person who answered an older version is asked again.
pub const NOTICE_VERSION: u32 = 1;

/// The longest name of a site that a notice shows, in characters.
const LONGEST_SITE: usize = 253;

/// The notice, in parts, so that a window and a console can each lay it out.
///
/// Only [`notice`] makes one: with the words of the design, and the name of one site filled
/// in.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Notice {
    /// The title, as on the bar of a window.
    pub title: String,
    /// The line above the text.
    pub heading: String,
    /// What the program reads.
    pub reads: String,
    /// What it sends, and where.
    pub sends: String,
    /// What it sends to the person's own Home Assistant, which is a choice of its own.
    pub home: String,
    /// The one sentence that must stand out: the data stays the person's own.
    pub yours: String,
    /// How to delete data and how to stop the sending to the site. It follows `yours` in one paragraph.
    pub deleting: String,
    /// How to see exactly what would be sent to the site.
    pub preview: String,
    /// The title of the one optional choice. It stands above the box.
    pub share_title: String,
    /// The words beside the box.
    pub share: String,
    /// How to change these choices later.
    pub later: String,
    /// The words on the button that agrees.
    pub agree: String,
    /// The words on the button that cancels.
    pub cancel: String,
}

/// A site's name that a notice does not show, because a window or a console could show it as
/// something else. It does not hold the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadSite;

impl fmt::Display for BadSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the name of the site must be 1 to 253 letters, digits, dots and dashes")
    }
}

impl std::error::Error for BadSite {}

/// The notice for a site.
///
/// `site` is the site's host name as a person would read it, for example
/// `cco.ccoverwatch.com`. It must be 1 to 253 characters, each one a letter from a to z in
/// either case, a digit, a dot or a dash. Anything else is refused.
pub fn notice(site: &str) -> Result<Notice, BadSite> {
    // Each character that is let through is one byte, so the length in bytes is the number of
    // characters.
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-';
    if site.is_empty() || site.len() > LONGEST_SITE || !site.bytes().all(plain) {
        return Err(BadSite);
    }

    Ok(Notice {
        title: "CCOmem: your data and your choices".to_string(),
        heading: "Before this PC sends anything: what happens with your data".to_string(),
        reads: "What this program reads: your own characters in the game on this PC: their \
                equipment, bag, silver, warehouses and bank counts. It reads; it never changes \
                the game."
            .to_string(),
        sends: format!(
            "What it sends, and where: nothing, until you link this PC to your account at \
             {site} or set up your own Home Assistant. Once this PC is linked, it sends those \
             lists about once a minute while you play, signed, over an encrypted connection, to \
             {site} only. You choose which characters are sent, in the CCOmem window (it opens \
             from the Start menu) or with \"ccomem characters\": a new character waits for your \
             yes, unless you yourself switch on \"Send new characters without asking me\". \
             Closing the CCOmem window does not end the sending. \"Quit CCOmem\" in the menu of \
             its icon or \"ccomem stop\" ends it until CCOmem starts again: when you open it, or \
             when you sign in, if it starts with Windows."
        ),
        home: "Home Assistant is a choice of its own and needs no link. Once you set it up, in \
               the CCOmem window or with \"ccomem ha setup\", this PC sends to the address you \
               give, and nowhere else: the names, levels and silver of all your characters (also \
               of those you do not send to the site), who is online, and your totals. \"Turn \
               off\" on the page Home Assistant or \"ccomem ha off\" stops that."
            .to_string(),
        yours: "Your data stays yours, and deleting it is in your hands.".to_string(),
        deleting: format!(
            "You can delete one character or everything at any time, yourself, in your \
             account: sign in at {site}, open My data, then Options. Deleting everything also \
             unlinks your PCs. \"Unlink this PC\" in the CCOmem window, under Settings, or \
             \"ccomem unlink\" stops all sending to {site} at once. A PC that you unlink in your \
             account stops at its next upload, which the site refuses."
        ),
        preview: "You can see exactly what goes to your account: in the CCOmem window with \
                  \"See first what would be sent\" beside a new character and \"See it\" beside \
                  the last upload, or with \"ccomem preview\" and \"ccomem sent\"."
            .to_string(),
        share_title: "Contribute to Known Players".to_string(),
        share: "Also share what my characters see of other players (name, level, guild, \
                legendary gear) with the site's Known Players list. Optional. Off unless you \
                tick it. Never about your own characters. This version keeps your choice and \
                sends nothing of this yet."
            .to_string(),
        later: "You can change these choices at any time: open CCOmem from the Start menu and \
                choose Settings, or type \"ccomem consent\"."
            .to_string(),
        agree: "I agree".to_string(),
        cancel: "Cancel".to_string(),
    })
}

/// The whole notice as plain text, in the order of the design: one paragraph on each line,
/// an empty line between two paragraphs, the box as `[ ]`, and the two buttons last.
pub fn whole_text(notice: &Notice) -> String {
    [
        notice.title.clone(),
        notice.heading.clone(),
        notice.reads.clone(),
        notice.sends.clone(),
        notice.home.clone(),
        format!("{} {}", notice.yours, notice.deleting),
        notice.preview.clone(),
        notice.share_title.clone(),
        format!("[ ] {}", notice.share),
        notice.later.clone(),
        format!("[ {} ]   [ {} ]", notice.agree, notice.cancel),
    ]
    .join("\n\n")
}

/// What a person who agreed before is told first, when they look at their choices again: how
/// their optional choice stands, and what Cancel does. Three lines, in this order: the second
/// and the third are one sentence.
///
/// `share_now` is the choice they made last.
pub fn agreed_before(share_now: bool) -> [&'static str; 3] {
    [
        if share_now {
            "You agreed before. \"Contribute to Known Players\" is ticked."
        } else {
            "You agreed before. \"Contribute to Known Players\" is not ticked."
        },
        "Cancel changes nothing. To stop all sending: \"Unlink this PC\" (Settings) and",
        "\"Turn off\" (Home Assistant) in the window, or ccomem unlink and ccomem ha off",
    ]
}

/// What stands beside the empty box when the notice is shown as new to a person who ticked the
/// box once before. Nothing is ticked for them, so they are told.
pub const TICKED_BEFORE: &str = "You ticked this before. Tick it again if you still want it.";

#[cfg(test)]
mod tests {
    use super::{
        agreed_before, notice, whole_text, BadSite, Notice, NOTICE_VERSION, TICKED_BEFORE,
    };

    /// The whole notice for the site example.com, written out.
    ///
    /// When a word here has to change, the notice has changed: see whether `NOTICE_VERSION`
    /// has to go up with it, so that people are asked again.
    const WHOLE_TEXT_FOR_EXAMPLE_COM: &str = "\
CCOmem: your data and your choices\n\
\n\
Before this PC sends anything: what happens with your data\n\
\n\
What this program reads: your own characters in the game on this PC: their equipment, bag, \
silver, warehouses and bank counts. It reads; it never changes the game.\n\
\n\
What it sends, and where: nothing, until you link this PC to your account at example.com or \
set up your own Home Assistant. Once this PC is linked, it sends those lists about once a \
minute while you play, signed, over an encrypted connection, to example.com only. You choose \
which characters are sent, in the CCOmem window (it opens from the Start menu) or with \
\"ccomem characters\": a new character waits for your yes, unless you yourself switch on \
\"Send new characters without asking me\". Closing the CCOmem window does not end the \
sending. \"Quit CCOmem\" in the menu of its icon or \"ccomem stop\" ends it until CCOmem \
starts again: when you open it, or when you sign in, if it starts with Windows.\n\
\n\
Home Assistant is a choice of its own and needs no link. Once you set it up, in the CCOmem \
window or with \"ccomem ha setup\", this PC sends to the address you give, and nowhere else: \
the names, levels and silver of all your characters (also of those you do not send to the \
site), who is online, and your totals. \"Turn off\" on the page Home Assistant or \"ccomem \
ha off\" stops that.\n\
\n\
Your data stays yours, and deleting it is in your hands. You can delete one character or \
everything at any time, yourself, in your account: sign in at example.com, open My data, \
then Options. Deleting everything also unlinks your PCs. \"Unlink this PC\" in the CCOmem \
window, under Settings, or \"ccomem unlink\" stops all sending to example.com at once. A PC \
that you unlink in your account stops at its next upload, which the site refuses.\n\
\n\
You can see exactly what goes to your account: in the CCOmem window with \"See first what \
would be sent\" beside a new character and \"See it\" beside the last upload, or with \
\"ccomem preview\" and \"ccomem sent\".\n\
\n\
Contribute to Known Players\n\
\n\
[ ] Also share what my characters see of other players (name, level, guild, legendary gear) \
with the site's Known Players list. Optional. Off unless you tick it. Never about your own \
characters. This version keeps your choice and sends nothing of this yet.\n\
\n\
You can change these choices at any time: open CCOmem from the Start menu and choose \
Settings, or type \"ccomem consent\".\n\
\n\
[ I agree ]   [ Cancel ]";

    fn for_example_com() -> Notice {
        notice("example.com").expect("example.com is a good name for a site")
    }

    /// Every part of a notice with its name, in the order of the design.
    fn parts(notice: &Notice) -> [(&'static str, &str); 13] {
        [
            ("title", &notice.title),
            ("heading", &notice.heading),
            ("reads", &notice.reads),
            ("sends", &notice.sends),
            ("home", &notice.home),
            ("yours", &notice.yours),
            ("deleting", &notice.deleting),
            ("preview", &notice.preview),
            ("share_title", &notice.share_title),
            ("share", &notice.share),
            ("later", &notice.later),
            ("agree", &notice.agree),
            ("cancel", &notice.cancel),
        ]
    }

    /// The notice as section 6 of the design document quotes it: its paragraphs without the
    /// marks for bold, and the parts that are bold.
    fn notice_in_the_design() -> (Vec<String>, Vec<String>) {
        let design = include_str!("../../../docs/DESIGN.md");
        let section = design
            .lines()
            .skip_while(|line| !line.starts_with("## 6. "))
            .skip(1)
            .take_while(|line| !line.starts_with("## "));
        let mut paragraphs: Vec<String> = Vec::new();
        let mut paragraph = String::new();
        for line in section {
            let Some(quoted) = line.strip_prefix('>') else {
                continue;
            };
            let quoted = quoted.trim();
            if quoted.is_empty() {
                if !paragraph.is_empty() {
                    paragraphs.push(std::mem::take(&mut paragraph));
                }
            } else {
                if !paragraph.is_empty() {
                    paragraph.push(' ');
                }
                paragraph.push_str(quoted);
            }
        }
        if !paragraph.is_empty() {
            paragraphs.push(paragraph);
        }

        let bold = paragraphs
            .iter()
            .flat_map(|paragraph| paragraph.split("**").skip(1).step_by(2))
            .map(str::to_string)
            .collect();
        let plain = paragraphs
            .iter()
            .map(|paragraph| paragraph.replace("**", ""))
            .collect();
        (plain, bold)
    }

    #[test]
    fn this_is_version_1_of_the_notice() {
        assert_eq!(NOTICE_VERSION, 1);
    }

    /// The whole text for example.com is exactly the text written out above.
    #[test]
    fn the_whole_text_word_for_word() {
        assert_eq!(whole_text(&for_example_com()), WHOLE_TEXT_FOR_EXAMPLE_COM);
    }

    /// The whole text is also what section 6 of the design document quotes.
    #[test]
    fn the_whole_text_is_what_the_design_says() {
        let (paragraphs, _) = notice_in_the_design();

        assert_eq!(paragraphs.len(), 11);
        assert_eq!(
            paragraphs.join("\n\n").replace("{site}", "example.com"),
            whole_text(&for_example_com())
        );
    }

    /// The design prints four parts in bold: the title, the heading, the sentence `yours` and the
    /// title of the optional choice.
    #[test]
    fn bold_in_the_design_are_these_four() {
        let (_, bold) = notice_in_the_design();
        let notice = for_example_com();

        assert_eq!(
            bold,
            [
                notice.title,
                notice.heading,
                notice.yours,
                notice.share_title
            ]
        );
    }

    #[test]
    fn the_parts_are_as_the_design_names() {
        let notice = for_example_com();

        assert_eq!(notice.title, "CCOmem: your data and your choices");
        assert_eq!(
            notice.heading,
            "Before this PC sends anything: what happens with your data"
        );
        assert!(notice.reads.starts_with("What this program reads: "));
        assert!(notice.reads.ends_with("it never changes the game."));
        assert!(notice.sends.starts_with("What it sends, and where: "));
        assert!(notice
            .sends
            .ends_with("when you sign in, if it starts with Windows."));
        assert_eq!(
            notice.yours,
            "Your data stays yours, and deleting it is in your hands."
        );
        assert!(notice.deleting.starts_with("You can delete one character"));
        assert!(notice
            .deleting
            .ends_with("stops at its next upload, which the site refuses."));
        assert_eq!(
            notice.preview,
            "You can see exactly what goes to your account: in the CCOmem window with \"See first \
             what would be sent\" beside a new character and \"See it\" beside the last upload, or \
             with \"ccomem preview\" and \"ccomem sent\"."
        );
        assert_eq!(notice.share_title, "Contribute to Known Players");
        assert!(notice
            .share
            .starts_with("Also share what my characters see of other players "));
        assert!(notice.share.ends_with(
            "Off unless you tick it. Never about your own characters. This version keeps your \
             choice and sends nothing of this yet."
        ));
        assert_eq!(
            notice.later,
            "You can change these choices at any time: open CCOmem from the Start menu and choose \
             Settings, or type \"ccomem consent\"."
        );
        assert_eq!(notice.agree, "I agree");
        assert_eq!(notice.cancel, "Cancel");
    }

    /// No part is empty, begins or ends with a space, or holds a line break or two spaces in a
    /// row.
    #[test]
    fn every_part_has_words_and_is_tidy() {
        let notice = for_example_com();

        for (name, text) in parts(&notice) {
            assert!(!text.is_empty(), "{name} is empty");
            assert_eq!(text.trim(), text, "{name}");
            assert!(!text.contains('\n'), "{name} has a line break");
            assert!(!text.contains("  "), "{name} has two spaces in a row");
        }
    }

    /// What a person has to know about deleting and unlinking, in four short sentences.
    #[test]
    fn deleting_and_unlinking_are_told() {
        let deleting = for_example_com().deleting;

        for told in [
            "delete one character or everything at any time, yourself, in your account",
            "Deleting everything also unlinks your PCs.",
            "\"Unlink this PC\" in the CCOmem window, under Settings, or \"ccomem unlink\" stops all \
             sending to example.com at once.",
            "A PC that you unlink in your account stops at its next upload, which the site refuses.",
        ] {
            assert!(deleting.contains(told), "{told}");
        }
        assert_eq!(deleting.matches(". ").count() + 1, 4);
    }

    #[test]
    fn the_site_is_filled_in_everywhere() {
        for site in ["example.com", "cco.ccoverwatch.com", "homeassistant.local"] {
            let notice = notice(site).expect("a good name for a site");

            for (name, text) in parts(&notice) {
                assert!(!text.contains('{') && !text.contains('}'), "{name}");
                let times = match name {
                    "sends" | "deleting" => 2,
                    _ => 0,
                };
                assert_eq!(text.matches(site).count(), times, "{name} for {site}");
            }
            assert_eq!(whole_text(&notice).matches(site).count(), 4, "{site}");
            assert!(notice
                .sends
                .contains(&format!("to your account at {site} or set up ")));
            assert!(notice.sends.contains(&format!(", to {site} only. ")));
            assert!(notice
                .deleting
                .contains(&format!("sign in at {site}, open ")));
        }
    }

    /// Between two sites, only the two parts that name the site differ, and only in the name.
    #[test]
    fn only_two_parts_differ_between_sites() {
        let one = for_example_com();
        let other = notice("cco.ccoverwatch.com").expect("a good name for a site");

        for ((name, here), (_, there)) in parts(&one).into_iter().zip(parts(&other)) {
            match name {
                "sends" | "deleting" => assert_eq!(
                    here.replace("example.com", "cco.ccoverwatch.com"),
                    there,
                    "{name}"
                ),
                _ => assert_eq!(here, there, "{name}"),
            }
        }
    }

    /// A name of 1 to 253 letters, digits, dots and dashes is put into the notice as it is.
    #[test]
    fn a_plain_site_name_is_accepted() {
        let longest = "a".repeat(253);
        let capitals = "example.com".to_uppercase();
        let good = [
            "example.com",
            capitals.as_str(),
            "cco.ccoverwatch.com",
            "homeassistant.local",
            "a",
            "7",
            "a-b",
            "A-1",
            "-",
            ".",
            longest.as_str(),
        ];

        for site in good {
            let notice = notice(site).unwrap_or_else(|_| panic!("{site:?} was refused"));
            let named = format!("to your account at {site} or set up");
            assert!(notice.sends.contains(&named), "{site:?}");
        }
    }

    /// Anything else is refused: a window or a console could show it as something it is not.
    #[test]
    fn a_misreadable_site_is_refused() {
        let too_long = "a".repeat(254);
        let much_too_long = "a".repeat(100_000);
        let bad = [
            "",
            too_long.as_str(),
            much_too_long.as_str(),
            " ",
            "example .com",
            " example.com",
            "example.com ",
            "example.com\u{7}",
            "example.com\u{0}",
            "example.com\u{1b}[2J",
            "example.com\n",
            "example.com\r\n",
            "example\ncom",
            "example\tcom",
            "100%.example.com",
            "example.com%20",
            "<example.com>",
            "<b>example.com</b>",
            "example.com/my-data",
            "https://example.com",
            "example.com:8443",
            "example.com@",
            "example_com",
            "example.com?",
            "example.com&amp;",
            "\"example.com\"",
            "{site}",
            "example.com\u{e4}",
            "\u{435}example.com",
            "example\u{3002}com",
            "\u{202e}example.com",
            "example.com\u{200b}",
            "example\u{ff0e}com",
        ];

        for site in bad {
            assert_eq!(notice(site), Err(BadSite), "{site:?} was accepted");
        }
    }

    /// A person who agreed before is told two things first: how their optional choice stands,
    /// and what Cancel does and does not do.
    #[test]
    fn who_agreed_before_is_told_three_lines() {
        let cancel = [
            "Cancel changes nothing. To stop all sending: \"Unlink this PC\" (Settings) and",
            "\"Turn off\" (Home Assistant) in the window, or ccomem unlink and ccomem ha off",
        ];

        let ticked = agreed_before(true);
        assert_eq!(
            ticked[0],
            "You agreed before. \"Contribute to Known Players\" is ticked."
        );
        assert_eq!(ticked[1..], cancel);
        let empty = agreed_before(false);
        assert_eq!(
            empty[0],
            "You agreed before. \"Contribute to Known Players\" is not ticked."
        );
        assert_eq!(empty[1..], cancel);
    }

    /// The first line calls the choice by its title, and so does the line for the box.
    #[test]
    fn the_choice_has_one_name() {
        let title = for_example_com().share_title;

        for share_now in [false, true] {
            assert!(agreed_before(share_now)[0].contains(&format!("\"{title}\"")));
        }
        assert_eq!(
            TICKED_BEFORE,
            "You ticked this before. Tick it again if you still want it."
        );
    }

    /// Each of the lines fits a console as it is, and none names a site.
    #[test]
    fn the_lines_are_short_and_tidy() {
        for share_now in [false, true] {
            for line in agreed_before(share_now).into_iter().chain([TICKED_BEFORE]) {
                assert!(!line.is_empty());
                assert!(line.chars().count() <= 78, "{line:?}");
                assert_eq!(line.trim(), line);
                assert!(!line.contains('\n') && !line.contains("  "), "{line:?}");
                assert!(!line.contains('{') && !line.contains('}'), "{line:?}");
            }
        }
    }

    /// Whoever reads the notice has a window, or a console, or both. Each sentence that says
    /// how to do something names the button and the command.
    #[test]
    fn each_way_is_told_for_window_and_console() {
        let notice = for_example_com();

        for (part, button, command) in [
            (
                &notice.sends,
                "in the CCOmem window",
                "\"ccomem characters\"",
            ),
            (&notice.sends, "\"Quit CCOmem\"", "\"ccomem stop\""),
            (&notice.home, "in the CCOmem window", "\"ccomem ha setup\""),
            (&notice.home, "\"Turn off\"", "\"ccomem ha off\""),
            (&notice.deleting, "\"Unlink this PC\"", "\"ccomem unlink\""),
            (
                &notice.preview,
                "\"See first what would be sent\"",
                "\"ccomem preview\"",
            ),
            (&notice.preview, "\"See it\"", "\"ccomem sent\""),
            (&notice.later, "choose Settings", "\"ccomem consent\""),
        ] {
            assert!(part.contains(button), "{button} in {part}");
            assert!(part.contains(command), "{command} in {part}");
        }
    }

    /// No choice of the notice promises more than this version does, and the one box that
    /// sends without a question is named where the question is promised.
    #[test]
    fn the_notice_says_what_is_not_asked_and_not_sent() {
        let notice = for_example_com();

        assert!(notice.sends.contains(
            "a new character waits for your yes, unless you yourself switch on \"Send new \
             characters without asking me\"."
        ));
        assert!(notice
            .share
            .ends_with("This version keeps your choice and sends nothing of this yet."));
    }

    /// Home Assistant needs no link and goes on after an unlink. So the notice never says that
    /// the link is all there is, and names the command that stops each of the two.
    #[test]
    fn the_notice_is_true_with_home_assistant() {
        let notice = for_example_com();

        assert!(notice.sends.contains("or set up your own Home Assistant"));
        for part in ["names, levels and silver", "who is online", "totals"] {
            assert!(notice.home.contains(part), "{part}");
        }
        assert!(notice.home.contains("\"ccomem ha off\" stops that"));
        assert!(!whole_text(&notice).contains("stops all sending."));
        for line in [agreed_before(false)[2], agreed_before(true)[2]] {
            assert!(line.contains("ccomem unlink") && line.contains("ccomem ha off"));
        }
    }

    #[test]
    fn a_refused_site_is_told_the_rule() {
        assert_eq!(
            BadSite.to_string(),
            "the name of the site must be 1 to 253 letters, digits, dots and dashes"
        );
    }
}
