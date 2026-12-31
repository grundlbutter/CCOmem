//! The words of the notice, as `docs/DESIGN.md` section 6 gives them, and the two lines for a
//! person who looks at their choices again.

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
    /// The words beside the one optional box.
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
             {site} only. You choose which characters are sent."
        ),
        home: "Home Assistant is a choice of its own and needs no link. Once you set it up with \
               \"ccomem ha setup\", this PC sends the names, levels and silver of all your \
               characters, who is online, and your totals to the address you give, and nowhere \
               else. \"ccomem ha off\" stops that."
            .to_string(),
        yours: "Your data stays yours, and deleting it is in your hands.".to_string(),
        deleting: format!(
            "You can delete one character or everything at any time, yourself, in your \
             account: sign in at {site}, open My data, then Options. Deleting everything also \
             unlinks your PCs. \"ccomem unlink\" stops all sending to {site} at once. A PC that \
             is unlinked there stops at its next upload, which the site refuses."
        ),
        preview: "You can see exactly what would be sent to your account with \"ccomem preview\"."
            .to_string(),
        share: "Also share what my characters see of other players (name, level, guild, \
                legendary gear) with the site's Known Players list. Optional. Off unless you \
                tick it. Never about your own characters."
            .to_string(),
        later: "You can change these choices at any time with \"ccomem consent\".".to_string(),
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
        format!("[ ] {}", notice.share),
        notice.later.clone(),
        format!("[ {} ]   [ {} ]", notice.agree, notice.cancel),
    ]
    .join("\n\n")
}

/// What a person who agreed before is told first, when they look at their choices again: how
/// their optional choice stands, and what Cancel does. Two lines, in this order.
///
/// `share_now` is the choice they made last.
pub fn agreed_before(share_now: bool) -> [&'static str; 2] {
    [
        if share_now {
            "You agreed before. Sharing sightings is on."
        } else {
            "You agreed before. Sharing sightings is off."
        },
        "Cancel changes nothing. To stop all sending: ccomem unlink and ccomem ha off",
    ]
}

#[cfg(test)]
mod tests {
    use super::{agreed_before, notice, whole_text, BadSite, Notice, NOTICE_VERSION};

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
What it sends, and where: nothing, until you link this PC to your account at example.com \
or set up your own Home Assistant. Once this PC is linked, it sends those lists about once a \
minute while you play, signed, over an encrypted connection, to example.com only. You choose \
which characters are sent.\n\
\n\
Home Assistant is a choice of its own and needs no link. Once you set it up with \"ccomem ha \
setup\", this PC sends the names, levels and silver of all your characters, who is online, and \
your totals to the address you give, and nowhere else. \"ccomem ha off\" stops that.\n\
\n\
Your data stays yours, and deleting it is in your hands. You can delete one character or \
everything at any time, yourself, in your account: sign in at example.com, open My data, then \
Options. Deleting everything also unlinks your PCs. \"ccomem unlink\" stops all sending to \
example.com at once. A PC that is unlinked there stops at its next upload, which the site \
refuses.\n\
\n\
You can see exactly what would be sent to your account with \"ccomem preview\".\n\
\n\
[ ] Also share what my characters see of other players (name, level, guild, legendary gear) \
with the site's Known Players list. Optional. Off unless you tick it. Never about your own \
characters.\n\
\n\
You can change these choices at any time with \"ccomem consent\".\n\
\n\
[ I agree ]   [ Cancel ]";

    fn for_example_com() -> Notice {
        notice("example.com").expect("example.com is a good name for a site")
    }

    /// Every part of a notice with its name, in the order of the design.
    fn parts(notice: &Notice) -> [(&'static str, &str); 12] {
        [
            ("title", &notice.title),
            ("heading", &notice.heading),
            ("reads", &notice.reads),
            ("sends", &notice.sends),
            ("home", &notice.home),
            ("yours", &notice.yours),
            ("deleting", &notice.deleting),
            ("preview", &notice.preview),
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

        assert_eq!(paragraphs.len(), 10);
        assert_eq!(
            paragraphs.join("\n\n").replace("{site}", "example.com"),
            whole_text(&for_example_com())
        );
    }

    /// The design prints three parts in bold: the title, the heading and the sentence `yours`.
    #[test]
    fn bold_in_the_design_title_heading_yours() {
        let (_, bold) = notice_in_the_design();
        let notice = for_example_com();

        assert_eq!(bold, [notice.title, notice.heading, notice.yours]);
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
            .ends_with("You choose which characters are sent."));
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
            "You can see exactly what would be sent to your account with \"ccomem preview\"."
        );
        assert!(notice
            .share
            .starts_with("Also share what my characters see of other players "));
        assert!(notice
            .share
            .ends_with("Off unless you tick it. Never about your own characters."));
        assert_eq!(
            notice.later,
            "You can change these choices at any time with \"ccomem consent\"."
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
            "\"ccomem unlink\" stops all sending to example.com at once.",
            "A PC that is unlinked there stops at its next upload, which the site refuses.",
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
    fn who_agreed_before_is_told_two_lines() {
        assert_eq!(
            agreed_before(true),
            [
                "You agreed before. Sharing sightings is on.",
                "Cancel changes nothing. To stop all sending: ccomem unlink and ccomem ha off",
            ]
        );
        assert_eq!(
            agreed_before(false),
            [
                "You agreed before. Sharing sightings is off.",
                "Cancel changes nothing. To stop all sending: ccomem unlink and ccomem ha off",
            ]
        );
    }

    /// Each of the two lines fits a console as it is, and neither names a site.
    #[test]
    fn the_two_lines_are_short_and_tidy() {
        for share_now in [false, true] {
            for line in agreed_before(share_now) {
                assert!(!line.is_empty());
                assert!(line.chars().count() <= 78, "{line:?}");
                assert_eq!(line.trim(), line);
                assert!(!line.contains('\n') && !line.contains("  "), "{line:?}");
                assert!(!line.contains('{') && !line.contains('}'), "{line:?}");
            }
        }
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
        for line in [agreed_before(false)[1], agreed_before(true)[1]] {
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
