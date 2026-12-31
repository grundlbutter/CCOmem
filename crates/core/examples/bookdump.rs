//! Tries the book without the game: reads looks and events from standard
//! input, one step a line, and prints the characters of the book as JSON.
//!
//! ```text
//! $ cargo run --quiet --example bookdump < steps.txt
//! ```
//!
//! With these lines in `steps.txt`:
//!
//! ```text
//! # Alpha has two items in the bag, and wears a hat.
//! at 1900000000
//! bag 31:480031 32:480032:6
//! worn 1:113001:9:700:900:255:0:3:17:203 . . . . . . .
//! look 3300417 70 250 1002 Alpha
//! at 1900000002
//! look 3300417 70 250 1002 Alpha
//! list - 60 8:480008
//! gone 31
//! gone 32
//! bag
//! look 3300417 70 250 - Alpha
//! ```
//!
//! The steps, with `<n>` for a whole number and `-` for "not known":
//!
//! | step | what it does |
//! |---|---|
//! | `at <n>` | sets the time of the steps after it, 0 at the start |
//! | `client <n>` | the looks after it are at this game client, 0 at the start |
//! | `bag -` or `bag <item> ...` | what the looks after it find in the bag, `-` at the start; a `?` stands for an item that nobody could read |
//! | `worn -` or `worn` and 8 places | the same for the worn pieces: each is an item, `.` for an empty place, or `?` |
//! | `look <uid> <level> <silver or -> <map or -> <name>` | a look; the name is the rest of the line |
//! | `for <uid>` | the events after it are of this character; a look does the same |
//! | `backlog` and `live` | the events after it are backlog, or not |
//! | `list <map or -> <capacity or -> <item> ...` | a warehouse's whole list |
//! | `deposit <uid> <item or nothing>`, `withdraw <uid>` | one item in or out |
//! | `gold <n>`, `silver <n>`, `gone <uid>` | the warehouse gold, the silver, an item that left the bag |
//! | `begins`, `ends`, `menu` | a dialog begins or ends, the first line of the bank's menu |
//! | `count <which> <n>`, `said <which> <n>` | a count of the bank, with `meteors` or `dragonballs` |
//! | `compose <category>:<n> ...` | the Compose Bank's list |
//! | `closed <uid>`, `skip <uid>`, `unskip <uid>` | the game client is gone, skip a character, skip it no more |
//!
//! An `<item>` is its numbers with `:` between them, in this order: uid,
//! type, plus, durability, whole durability, first socket, second socket,
//! enchant, legendary, effect. Those left out at the end are 0.
//!
//! An empty line, and one that begins with `#`, does nothing. At a line that
//! is none of these the program stops, says the number of the line on
//! standard error, and prints no JSON.

use std::io::{self, Read, Write};
use std::process::ExitCode;

use ccomem_core::book::{Book, Seen};
use ccomem_core::kinds::{Event, ItemRec, Treasure};

fn main() -> ExitCode {
    let mut script = String::new();
    if io::stdin().lock().read_to_string(&mut script).is_err() {
        eprintln!("the input could not be read as text");
        return ExitCode::FAILURE;
    }
    match run(&script) {
        Ok(json) => match writeln!(io::stdout().lock(), "{json}") {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        },
        Err(line) => {
            eprintln!("line {line} is not a step");
            ExitCode::FAILURE
        }
    }
}

/// Takes all steps, and gives the JSON of the book, or the number of the
/// first line that is no step.
fn run(script: &str) -> Result<String, usize> {
    let mut stage = Stage::new();
    for (number, line) in (1_usize..).zip(script.lines()) {
        stage.step(line.trim()).ok_or(number)?;
    }
    Ok(stage.book.characters_json())
}

/// The book, and what the steps so far have set.
struct Stage {
    book: Book,
    now: u64,
    client: u32,
    uid: u64,
    backlog: bool,
    bag: Option<Vec<ItemRec>>,
    bag_holes: usize,
    worn: Option<[Option<ItemRec>; 8]>,
    worn_holes: [bool; 8],
}

impl Stage {
    fn new() -> Stage {
        Stage {
            book: Book::new(),
            now: 0,
            client: 0,
            uid: 0,
            backlog: false,
            bag: None,
            bag_holes: 0,
            worn: None,
            worn_holes: [false; 8],
        }
    }

    /// Takes one step. `None` when the line is none.
    fn step(&mut self, line: &str) -> Option<()> {
        if line.is_empty() || line.starts_with('#') {
            return Some(());
        }
        let (step, rest) = line.split_once(' ').unwrap_or((line, ""));
        let words: Vec<&str> = rest.split_whitespace().collect();
        match (step, words.as_slice()) {
            ("at", [now]) => self.now = number(now)?,
            ("client", [client]) => self.client = number(client)?.try_into().ok()?,
            ("bag", ["-"]) => (self.bag, self.bag_holes) = (None, 0),
            ("bag", places) => {
                let read = places.iter().filter(|&&place| place != "?");
                let items: Option<Vec<ItemRec>> = read.map(|place| item(place)).collect();
                self.bag = Some(items?);
                self.bag_holes = places.iter().filter(|&&place| place == "?").count();
            }
            ("worn", ["-"]) => (self.worn, self.worn_holes) = (None, [false; 8]),
            ("worn", places) => {
                let places: [&str; 8] = places.try_into().ok()?;
                let mut worn = [None; 8];
                for (piece, place) in worn.iter_mut().zip(places) {
                    if place != "." && place != "?" {
                        *piece = Some(item(place)?);
                    }
                }
                self.worn = Some(worn);
                self.worn_holes = places.map(|place| place == "?");
            }
            ("look", _) => self.look(rest)?,
            ("for", [uid]) => self.uid = number(uid)?,
            ("backlog", []) => self.backlog = true,
            ("live", []) => self.backlog = false,
            ("closed", [uid]) => self.book.client_gone(number(uid)?),
            ("skip", [uid]) => {
                self.book.skip(number(uid)?);
            }
            ("unskip", [uid]) => {
                self.book.unskip(number(uid)?);
            }
            ("list", [map, capacity, items @ ..]) => {
                let items: Option<Vec<ItemRec>> = items.iter().map(|word| item(word)).collect();
                let event = Event::WarehouseListed {
                    capacity: small(capacity)?,
                    items: items?,
                };
                self.feed(event, small(map)?);
            }
            (step, words) => self.feed(event(step, words)?, None),
        }
        Some(())
    }

    fn look(&mut self, rest: &str) -> Option<()> {
        let mut words = rest.splitn(5, ' ');
        let uid = number(words.next()?)?;
        let level = number(words.next()?)?.try_into().ok()?;
        let silver = match words.next()? {
            "-" => None,
            amount => Some(number(amount)?),
        };
        let seen = Seen {
            uid,
            level,
            silver,
            map_id: small(words.next()?)?,
            name: words.next().unwrap_or("").to_owned(),
            bag: self.bag.clone(),
            bag_holes: self.bag_holes,
            worn: self.worn,
            worn_holes: self.worn_holes,
        };
        self.book.look_from(self.client, &seen, self.now);
        self.uid = uid;
        Some(())
    }

    fn feed(&mut self, event: Event, map: Option<u32>) {
        self.book
            .feed(self.uid, &[event], self.now, map, self.backlog);
    }
}

fn event(step: &str, words: &[&str]) -> Option<Event> {
    Some(match (step, words) {
        ("deposit", [uid, record @ ..]) => Event::WarehouseDeposit {
            uid: number(uid)?,
            item: match record {
                [] => None,
                [record] => Some(item(record)?),
                _ => return None,
            },
        },
        ("withdraw", [uid]) => Event::WarehouseWithdraw { uid: number(uid)? },
        ("gold", [amount]) => Event::WarehouseGold {
            amount: number(amount)?,
        },
        ("silver", [amount]) => Event::Silver {
            amount: number(amount)?,
        },
        ("gone", [uid]) => Event::BagItemGone { uid: number(uid)? },
        ("begins", []) => Event::DialogBegins,
        ("ends", []) => Event::DialogEnds,
        ("menu", []) => Event::BankMenu,
        ("count", [which, total]) => Event::BankCount {
            which: treasure(which)?,
            total: number(total)?,
        },
        ("said", [which, total]) => Event::BankSaid {
            which: treasure(which)?,
            total: number(total)?,
        },
        ("compose", pairs) => {
            let pair = |word: &&str| {
                let (category, amount) = word.split_once(':')?;
                Some((number(category)?.try_into().ok()?, number(amount)?))
            };
            let amounts: Option<Vec<(u32, u64)>> = pairs.iter().map(pair).collect();
            Event::ComposeBank { amounts: amounts? }
        }
        _ => return None,
    })
}

fn number(word: &str) -> Option<u64> {
    word.parse().ok()
}

/// A number of 32 bits, or `-` for one that is not known.
fn small(word: &str) -> Option<Option<u32>> {
    match word {
        "-" => Some(None),
        word => word.parse().ok().map(Some),
    }
}

fn treasure(word: &str) -> Option<Treasure> {
    match word {
        "meteors" => Some(Treasure::Meteors),
        "dragonballs" => Some(Treasure::DragonBalls),
        _ => None,
    }
}

/// An item: at least its uid and its type, and at most ten numbers.
fn item(word: &str) -> Option<ItemRec> {
    let mut numbers = [0; 10];
    let mut count = 0;
    for part in word.split(':') {
        *numbers.get_mut(count)? = number(part)?;
        count += 1;
    }
    let [uid, kind, plus, dura, max_dura, socket1, socket2, enchant, legendary, effect] = numbers;
    (count >= 2).then_some(ItemRec {
        uid,
        kind,
        plus,
        dura,
        max_dura,
        socket1,
        socket2,
        enchant,
        legendary,
        effect,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps that the head of this file shows.
    fn shown_steps() -> String {
        let source = include_str!("bookdump.rs");
        let from = source.find("//! # Alpha has").expect("the steps are there");
        let shown = source[from..].lines().take_while(|&line| line != "//! ```");
        shown
            .map(|line| format!("{}\n", line.trim_start_matches("//! ")))
            .collect()
    }

    #[test]
    fn the_steps_of_the_head_work() {
        let json = run(&shown_steps()).expect("each line is a step");
        let begins = concat!(
            r#"[{"uid":3300417,"name":"Alpha","level":70,"seen":1900000002,"sections":"#,
            r#"{"worn":{"ts":1900000002,"pieces":[{"uid":1,"type":113001,"plus":9,"#
        );
        assert!(json.starts_with(begins), "{json}");
        assert!(json.contains(r#""legendary":17,"effect":203},null,"#));
        assert!(json.contains(r#""bag":{"ts":1900000002,"items":[]}"#));
        assert!(json.contains(r#""warehouse:1002":{"ts":1900000002,"npc":0,"capacity":60,"#));
    }

    #[test]
    fn every_other_step_works() {
        let steps = "
            client 4
            bag 31:480031 ?
            worn 5:900 . . . . . . .
            look 7 20 - - Bravo the Second
            look 7 20 - - Bravo the Second
            worn ? 6:901 . . . . . .
            look 7 20 - - Bravo the Second
            backlog
            gold 1
            live
            gold 81000
            silver 0
            list 1020 -
            deposit 8 8:480008
            deposit 9
            withdraw 9
            begins
            menu
            count meteors 5
            ends
            count meteors 6
            said dragonballs 46
            compose 113:25 900:2
            closed 7
            bag -
            worn -
            for 7
            skip 9
            unskip 9
        ";
        let json = run(steps).expect("each line is a step");
        for part in [
            r#""name":"Bravo the Second""#,
            r#""pieces":[{"uid":5,"type":900,"#,
            r#"{"uid":6,"type":901,"#,
            r#""warehouse_gold":{"ts":0,"amount":81000}"#,
            r#""items":[{"uid":8,"type":480008,"plus":0,"dura":0,"max_dura":0,"socket1":0,"socket2":0,"enchant":0,"legendary":0,"slot":0}]},"warehouse_gold""#,
            r#""meteors":5,"#,
            r#""dragonballs":46,"#,
            r#""113":25,"#,
        ] {
            assert!(json.contains(part), "{part} in {json}");
        }
        assert_eq!(run(&format!("{steps}\nskip 7")), Ok(String::from("[]")));
        assert_eq!(run(""), Ok(String::from("[]")));
    }

    #[test]
    fn a_wrong_line_is_named_by_its_number() {
        for bad in [
            "jump",
            "at",
            "at noon",
            "at 1 2",
            "bag 31",
            "bag 1:2:3:4:5:6:7:8:9:10:11",
            "worn . .",
            "look 7 20 5",
            "look 7 20 many 5 Bravo",
            "list 5",
            "deposit 1 2:3 4:5",
            "count silver 5",
            "compose 113",
            "gold -1",
            "gold 99999999999999999999",
        ] {
            assert_eq!(run(&format!("at 5\n\n{bad}\nat 6")), Err(3), "{bad}");
        }
    }
}
