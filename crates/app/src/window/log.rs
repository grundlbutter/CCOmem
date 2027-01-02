//! The page "Log": what happened, in sentences with the time of this PC's clock.

use super::ids::*;
use super::parts::{button, dim, plain, title};
use super::words::{row_time, Clock};
use crate::shown::Shown;
use ccomem_win_ui::{Id, LogRow, Part};

/// The most rows that are shown.
const MOST: usize = 200;

pub fn page(shown: &Shown, clock: Clock, note: Option<Part>) -> Vec<Part> {
    let rows: Vec<LogRow> = shown
        .log
        .iter()
        .take(MOST)
        .map(|entry| LogRow {
            time: row_time(shown.now, entry.time, clock),
            text: entry.text.clone(),
        })
        .collect();
    let what = match rows.is_empty() {
        true => plain("Nothing happened yet."),
        false => Part::Log {
            id: Id::new(ROWS),
            rows,
        },
    };
    let mut parts = vec![
        title("What happened"),
        dim("The newest stands at the top."),
        what,
        Part::Buttons(vec![
            button(COPY_REPORT, "Copy for a report"),
            button(LOOK_AGAIN, "Look again"),
        ]),
    ];
    parts.extend(note);
    parts.push(dim(
        "A report holds no names, no addresses and no keys. Of your characters it holds only how \
         many there are.",
    ));
    parts
}
