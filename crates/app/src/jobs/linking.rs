//! A link that is being made for a person in front of the window. What they click goes into
//! [`Try`] at once, and the thread of the link hears it from there.

use super::{gated, thread, Done, Inside, Linking, Secret};
use crate::gate;
use crate::link::{self, link_with, NotLinked, Person, ANSWER, HAND_OVER, LOOK};
use crate::outside::{Outside, Stop};
use crate::ports::keep_setting;
use crate::proto;
use crate::send::End;
use crate::state::{Home, Link};
use serde_json::json;
use std::sync::{Arc, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// One try to link, and what the person said to it so far.
#[derive(Default)]
pub(super) struct Try {
    /// Its number. The first one is 1.
    attempt: u64,
    at: Linking,
    /// When the page was opened.
    opened: Option<Instant>,
    /// They gave it up. Nobody can after their yes.
    cancelled: bool,
    /// What they said to the last question.
    answer: Option<bool>,
    code: Option<Secret>,
    again: bool,
    /// The site could not be told that nothing comes of it.
    not_told: bool,
    /// A site is told first that the link before this one is off.
    old_one: bool,
}

impl Try {
    /// Whether it is not over yet.
    pub(super) fn goes_on(&self) -> bool {
        !matches!(self.at, Linking::No | Linking::Ended { .. })
    }

    pub(super) fn tells_of_old_one(&self) -> bool {
        self.old_one && self.goes_on()
    }

    pub(super) fn shown(&self, now: Instant) -> Linking {
        let mut shown = self.at.clone();
        if let (Linking::Waiting { left, .. }, Some(opened)) = (&mut shown, self.opened) {
            *left = HAND_OVER.saturating_sub(now.saturating_duration_since(opened));
        }
        shown
    }

    /// Shows a step, unless what came of it is being taken back.
    fn step(&mut self, at: Linking) {
        if self.goes_on() && self.at != Linking::Cancelling {
            self.at = at;
        }
    }
}

impl Inside {
    /// Starts a try on a thread of its own. `false` when one goes on already.
    pub(super) fn link(own: &Arc<Inside>, label: String) -> bool {
        let taken = own.change(|now| {
            if now.ending || now.link.goes_on() {
                return false;
            }
            now.link = Try {
                attempt: now.link.attempt + 1,
                at: Linking::Opening,
                ..Try::default()
            };
            true
        });
        if !taken {
            return false;
        }
        let inside = Arc::clone(own);
        let started = thread("link", move || {
            let mut came = Err(NotLinked::Cancelled);
            let stop = GivenUp(&inside);
            inside.around.with(&stop, &mut |outside, home| {
                came = inside.make_link(outside, home, &label);
            });
            inside.change(|now| {
                now.link.at = Linking::Ended {
                    came,
                    site_knows: !now.link.not_told,
                };
            });
            inside.loops.look_again();
        });
        if !started {
            own.change(|now| now.link.at = Linking::No);
        }
        started
    }

    fn make_link(&self, outside: &Outside, home: &Home, label: &str) -> Result<(), NotLinked> {
        let _keys = self.key_work()?;
        // Before the yes to the notice no site is asked for anything, also not for an old link.
        if !gate::is_open(home) {
            return Err(NotLinked::NotAgreed);
        }
        let old = home.link()?;
        self.change(|now| now.link.old_one = old.is_some() || home.new_key_door().is_some());
        link::delete_unfinished(outside, home);
        if let Some(old) = old {
            self.clear(outside, home, &old)?;
        }
        self.change(|now| now.link.old_one = false);
        // Without the old link another site may be the one in use.
        let settings = home.settings()?;
        if !gate::agreed(&home.store()?, settings.site()) {
            return Err(NotLinked::NotAgreed);
        }
        let label = proto::label_clean(label);
        if label != settings.label() {
            keep_setting(home, "label", json!(label))?;
        }
        let person = AtWindow(self);
        link_with(
            &gated(outside, home),
            home,
            self.loops.held(),
            &person,
            settings.site(),
            &label,
        )
    }

    /// Waits until what the person asked before is in the files, and until nobody else works
    /// with a key: a site may still be told that an old link is off. Who cancels does not wait
    /// for that.
    fn key_work(&self) -> Result<MutexGuard<'_, ()>, NotLinked> {
        loop {
            let now = self.lock();
            if now.ending || now.link.cancelled {
                return Err(NotLinked::Cancelled);
            }
            if now.filing == 0 && now.cuts == 0 {
                match self.keys.try_lock() {
                    Ok(keys) => return Ok(keys),
                    Err(TryLockError::Poisoned(keys)) => return Ok(keys.into_inner()),
                    Err(TryLockError::WouldBlock) => {}
                }
            }
            drop(self.wait(now, LOOK));
        }
    }

    /// Ends a link that stands no more, so that a new one can take its place. One that stands is
    /// left alone.
    fn clear(&self, outside: &Outside, home: &Home, old: &Link) -> Result<(), NotLinked> {
        let end = home.last(&old.key_id).ok().as_ref().and_then(End::kept);
        let over = matches!(
            end,
            Some(End::Unlinked | End::NotConfirmed | End::OutOfStep)
        );
        // A key that is gone, or that Windows does not give out, signs nothing any more.
        if !over && matches!(outside.keys.open(&old.key_name), Ok(Some(_))) {
            return Err(NotLinked::Already);
        }
        let mut cut = Ok(None);
        self.loops
            .without_loop(&mut || cut = link::cut(home, &old.key_id));
        let Some(cut) = cut? else {
            return Ok(());
        };
        let came = cut.finish(outside, home);
        if home.link()?.is_some() {
            return Err(came.left.map_or(NotLinked::Already, NotLinked::State));
        }
        // The page of the link says nothing of the old one. Who gives this up while the site is
        // told has it told at the next try, and hears nothing of it.
        if came.told || !outside.stop.asked() {
            self.change(|now| now.done.push(Done::OldLinkOff(came)));
        }
        Ok(())
    }

    // ---- What the person clicks ----

    /// Opens the page again. Only the first page, and only until a code came.
    pub(super) fn open_again(&self) -> bool {
        self.change(|now| {
            let waits = matches!(now.link.at, Linking::Waiting { .. }) && !now.link.cancelled;
            now.link.again |= waits;
            waits
        })
    }

    pub(super) fn typed_code(&self, code: Secret) -> bool {
        self.change(|now| match now.link.at {
            Linking::Waiting { may_type: true, .. } if !now.link.cancelled => {
                now.link.code = Some(code);
                true
            }
            _ => false,
        })
    }

    /// The answer counts only for the question that it was given to, and only the first one.
    pub(super) fn says_yes(&self, to: u64, yes: bool) -> bool {
        self.change(|now| {
            let link = &mut now.link;
            let asked = matches!(link.at, Linking::Question { attempt, .. } if attempt == to);
            let taken = asked && !link.cancelled && !now.ending && link.answer.is_none();
            if taken {
                link.answer = Some(yes);
            }
            taken
        })
    }

    /// Gives the link up. After the yes it comes too late, and changes nothing.
    pub(super) fn cancel_link(&self) -> bool {
        self.change(|now| {
            let link = &mut now.link;
            if link.goes_on() && link.answer != Some(true) {
                link.cancelled = true;
                link.at = Linking::Cancelling;
            }
        });
        true
    }
}

/// How everything that a try waits for hears that it is given up, or that the program ends.
struct GivenUp<'a>(&'a Inside);

impl Stop for GivenUp<'_> {
    fn asked(&self) -> bool {
        let now = self.0.lock();
        now.ending || now.link.cancelled
    }
}

/// The person in front of the window.
struct AtWindow<'a>(&'a Inside);

impl AtWindow<'_> {
    fn step(&self, at: Linking) {
        self.0.change(|now| now.link.step(at));
    }

    /// Changes something of the page that they are at.
    fn waiting(&self, change: impl FnOnce(&mut bool, &mut bool)) {
        self.0.change(|now| {
            if let Linking::Waiting {
                may_type, wrong, ..
            } = &mut now.link.at
            {
                change(may_type, wrong);
            }
        });
    }
}

impl Person for AtWindow<'_> {
    fn open_again(&self) -> bool {
        std::mem::take(&mut self.0.lock().link.again)
    }

    fn check_code(&self, code: &str, goes_to: &str, address: &str, opened: bool) {
        self.0.change(|now| {
            now.link.opened = Some(Instant::now());
            now.link.step(Linking::Waiting {
                code: code.to_owned(),
                left: HAND_OVER,
                goes_to: goes_to.to_owned(),
                address: (!opened).then(|| Secret::new(address.to_owned())),
                may_type: false,
                wrong: false,
            });
        });
    }

    fn may_type(&self) {
        self.waiting(|may_type, _| *may_type = true);
    }

    fn typed(&self) -> Option<String> {
        let started = Instant::now();
        let mut now = self.0.lock();
        loop {
            if let Some(code) = now.link.code.take() {
                return Some(code.expose().to_owned());
            }
            let left = LOOK.saturating_sub(started.elapsed());
            if left.is_zero() || now.link.cancelled || now.ending {
                return None;
            }
            now = self.0.wait(now, left);
        }
    }

    fn not_a_code(&self) {
        self.waiting(|_, wrong| *wrong = true);
    }

    fn says_yes(&self, account: &str, site: &str) -> Option<bool> {
        self.0.change(|now| {
            let attempt = now.link.attempt;
            now.link.step(Linking::Question {
                attempt,
                account: account.to_owned(),
                site: site.to_owned(),
            });
        });
        let started = Instant::now();
        let mut now = self.0.lock();
        loop {
            if now.link.answer.is_some() {
                return now.link.answer;
            }
            let left = ANSWER.saturating_sub(started.elapsed());
            if left.is_zero() || now.link.cancelled || now.ending {
                // From here on an answer comes too late.
                now.link.answer = Some(false);
                return None;
            }
            now = self.0.wait(now, left.min(Duration::from_secs(60)));
        }
    }

    fn finishing(&self, waits_for_browser: bool) {
        self.step(Linking::Finishing { waits_for_browser });
    }

    fn cancelled(&self) -> bool {
        self.0.lock().link.cancelled
    }

    fn taking_back(&self) {
        self.step(Linking::Cancelling);
    }

    fn not_told(&self) {
        self.0.change(|now| now.link.not_told = true);
    }
}
