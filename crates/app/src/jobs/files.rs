//! The answers that only change a file, and every wish to stop. They are done in their order, and
//! nothing of it waits for the reader, a site or another job.

use super::worker::Work;
use super::{Done, Ending, Inside, Job, Telling};
use crate::gate;
use crate::link;
use crate::outside::Outside;
use crate::ports::{keep_setting, Asking, HaKeyFile};
use crate::program::Silent;
use crate::show::{self, Chosen};
use crate::state::{Home, Link, StateError};
use ccomem_ha::{ha_off, OffOutcome};
use ccomem_ports::{Store, StoreError};
use serde_json::{json, Value};
use std::sync::mpsc::{Receiver, Sender};

/// The keys of `settings.json` for what the window asks.
const TELL_OF_NEW: &str = "tell_of_new";
const TOLD_OF_CLOSING: &str = "told_of_closing";

/// A job for this thread. For an answer about a character, `turn` tells which of the person's
/// answers about that one it is.
pub(super) struct Wish {
    job: Job,
    turn: u64,
}

/// An answer about a character, as it was given.
#[derive(Clone)]
pub(super) struct Choice {
    pub key_id: String,
    pub uid: u64,
    pub send: bool,
    pub turn: u64,
}

impl Inside {
    /// Takes a wish at the moment when the person has it: what was asked before, and is still at
    /// work, does not undo it from now on.
    pub(super) fn wish(&self, job: Job) -> Wish {
        self.change(|now| {
            now.filing += 1;
            let turn = match &job {
                Job::HomeAssistantOff => {
                    now.offs += 1;
                    0
                }
                Job::Choose { uid, .. } => {
                    let turn = now.answers.entry(*uid).or_default();
                    *turn += 1;
                    *turn
                }
                _ => 0,
            };
            Wish { job, turn }
        })
    }

    /// Whether this is still the person's last answer about that character.
    fn is_last(&self, choice: &Choice) -> bool {
        self.lock().answers.get(&choice.uid) == Some(&choice.turn)
    }

    pub(super) fn write(
        &self,
        wishes: &Receiver<Wish>,
        worker: &Sender<Work>,
        sites: &Sender<Telling>,
    ) {
        self.around.with(&Ending(self), &mut |_, home| {
            // Before the first wish: one to unlink writes the name of its own key there.
            if home.new_key() != Ok(None) {
                let _without_that_thread_the_next_start_does_it = sites.send(Telling::Unfinished);
            }
        });
        self.each(wishes, |outside, home, Wish { job, turn }| {
            let done = match job {
                Job::Unlink { key_id } => match link::cut(home, Some(&key_id)) {
                    // What came of it is said when the site was told.
                    Ok(Some(cut)) => {
                        self.change(|now| now.cuts += 1);
                        let waits = sites.send(Telling::Cut(Box::new(cut))).is_ok();
                        if !waits {
                            self.change(|now| now.cuts -= 1);
                        }
                        // Without that thread the next start tells the site.
                        (!waits).then_some(Done::Kept)
                    }
                    Ok(None) => Some(Done::OtherLink),
                    Err(error) => Some(Done::File(error)),
                },
                Job::Choose { key_id, uid, send } => {
                    let choice = Choice {
                        key_id,
                        uid,
                        send,
                        turn,
                    };
                    self.choose_or_hand_on(outside, home, choice, worker)
                }
                job => Some(written(outside, home, self, job)),
            };
            self.change(|now| {
                now.filing -= 1;
                now.done.extend(done);
            });
            self.loops.look_again();
        });
    }

    /// A yes to a character that the reader keeps away is for the worker: the reader is asked.
    fn choose_or_hand_on(
        &self,
        outside: &Outside,
        home: &Home,
        choice: Choice,
        worker: &Sender<Work>,
    ) -> Option<Done> {
        let for_reader = choice.send
            && match show::is_kept_away(home, choice.uid) {
                Ok(kept_away) => kept_away,
                Err(error) => return Some(Done::File(error)),
            };
        if !for_reader {
            return Some(self.choose(outside, home, &choice));
        }
        self.change(|now| now.working += 1);
        if worker.send(Work::BringBack(choice)).is_err() {
            self.change(|now| now.working -= 1);
        }
        None
    }

    /// Keeps an answer about a character, when it still is the last one.
    pub(super) fn choose(&self, outside: &Outside, home: &Home, choice: &Choice) -> Done {
        let Choice {
            key_id, uid, send, ..
        } = choice;
        let stands = || self.is_last(choice);
        match show::choose(outside, home, key_id, *uid, *send, &stands) {
            Ok(Chosen::Kept | Chosen::Outdated) => Done::Kept,
            Ok(Chosen::OtherLink) => Done::OtherLink,
            Ok(Chosen::NoReader(why)) => Done::StaysAway { uid: *uid, why },
            Err(error) => Done::File(error),
        }
    }
}

fn written(outside: &Outside, home: &Home, inside: &Inside, job: Job) -> Done {
    let kept = match job {
        Job::Agree { site, answer } => gate::answered(outside, home, &site, answer)
            .map(|agreed| agreed.map_or(Done::OtherSite, |_| Done::Kept)),
        Job::Share(on) => gate::set_share(home, on).map(|kept| match kept {
            true => Done::Kept,
            false => Done::NotAgreed,
        }),
        Job::SendNew { key_id, on } => send_new(home, inside, &key_id, on),
        Job::HomeAssistantOff => Ok(Done::HomeAssistantOff(home_assistant_off(home))),
        Job::TellOfNew(on) => keep(home, TELL_OF_NEW, json!(on)),
        Job::ToldOfClosing => keep(home, TOLD_OF_CLOSING, json!(true)),
        // No other job comes this way.
        _ => Ok(Done::Kept),
    };
    kept.unwrap_or_else(Done::File)
}

fn keep(home: &Home, key: &str, value: Value) -> Result<Done, StateError> {
    keep_setting(home, key, value).map(|()| Done::Kept)
}

/// Switches the box for new characters. Whoever is on the screen at that moment is none: they
/// waited for an answer before, and go on waiting for it.
fn send_new(home: &Home, inside: &Inside, key_id: &str, on: bool) -> Result<Done, StateError> {
    let shown = inside.loops.shown();
    let mut ids: Vec<u64> = shown.characters.iter().map(|one| one.uid).collect();
    ids.extend(shown.facts.characters.iter().map(|one| one.uid));
    ids.extend(&shown.facts.in_world);
    let change = |link: &mut Link| {
        if on && !link.send_new {
            link.meet(&ids, &[]);
        }
        link.send_new = on;
    };
    let changed = home.change_link(key_id, change)?;
    Ok(changed.map_or(Done::OtherLink, |()| Done::Kept))
}

/// Settings that cannot be used. The key goes all the same.
struct NoStore;

impl Store for NoStore {
    fn get(&self, _: &str) -> Option<Value> {
        None
    }

    fn set(&mut self, _: &str, _: Option<Value>) -> Result<(), StoreError> {
        Err(StoreError::CouldNotRead)
    }
}

/// Removes the key and the address of Home Assistant, and what came of the last message there.
pub(super) fn home_assistant_off(home: &Home) -> OffOutcome {
    let (mut console, mut key_file) = (Asking(&Silent), HaKeyFile(home));
    let came = match home.store() {
        Ok(mut store) => ha_off(&mut console, &mut store, &mut key_file),
        Err(_) => ha_off(&mut console, &mut NoStore, &mut key_file),
    };
    home.forget_tried();
    came
}
