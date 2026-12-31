//! Shows the notice for the site example.com in a window, and prints the answer as one line:
//! `agreed share=false`, `agreed share=true` or `cancelled`. Nothing is stored and nothing is
//! sent.
//!
//! ```text
//! cargo run -p ccomem-win-ui --example notice
//! ```

use std::process::ExitCode;

use ccomem_notice::{notice, Answer};
use ccomem_win_ui::show_notice;

fn main() -> ExitCode {
    let notice = match notice("example.com") {
        Ok(notice) => notice,
        Err(why) => {
            eprintln!("no notice: {why}");
            return ExitCode::FAILURE;
        }
    };
    match show_notice(&notice, false, false) {
        Ok(answer) => {
            println!("{}", line(answer));
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("no window: {why}");
            ExitCode::FAILURE
        }
    }
}

/// An answer as one line.
fn line(answer: Answer) -> String {
    if answer.agreed {
        format!("agreed share={}", answer.share)
    } else {
        "cancelled".to_string()
    }
}

#[cfg(test)]
mod tests {
    use ccomem_notice::Answer;

    use super::line;

    #[test]
    fn an_agreement_says_what_is_shared() {
        let agreed = |share| Answer {
            agreed: true,
            share,
        };

        assert_eq!(line(agreed(false)), "agreed share=false");
        assert_eq!(line(agreed(true)), "agreed share=true");
    }

    /// A cancel is one word, whatever the box was.
    #[test]
    fn a_cancel_is_one_word() {
        let cancelled = |share| Answer {
            agreed: false,
            share,
        };

        assert_eq!(line(Answer::CANCELLED), "cancelled");
        assert_eq!(line(cancelled(false)), "cancelled");
        assert_eq!(line(cancelled(true)), "cancelled");
    }
}
