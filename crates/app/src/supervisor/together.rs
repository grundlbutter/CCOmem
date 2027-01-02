//! Puts together what the window shows: what the loop said, and what the files of the program
//! and Windows say. It runs on a thread of its own, for a file may be held by somebody else.

use super::happened::Happened;
use crate::gate;
use crate::home_assistant;
use crate::kept::{Last, HA_LAST, LOG};
use crate::outside::Outside;
use crate::overview::{self, Starts};
use crate::ports::{HaKeyFile, KEY_FILE};
use crate::send::{seconds, End, Known};
use crate::shown::{Character, Facts, HomeAssistant, Life, LinkEnd, Linked, Shown};
use crate::state::{
    Choice, Home, Link, StateError, LAST, LINK, SETTINGS, SKIPPED, TELL_OF_NEW, TOLD_OF_CLOSING,
};
use ccomem_ha::{HaAddress, HaState};
use ccomem_ports::Store;
use ccomem_win_user::SignIn;
use serde_json::Value;
use std::time::{Duration, SystemTime};

/// The files that say what there is to do.
const FILES: [&str; 5] = [SETTINGS, LINK, LAST, SKIPPED, KEY_FILE];

/// Those that are only shown.
const ONLY_SHOWN: [&str; 2] = [LOG, HA_LAST];

/// How often Windows is asked how the reader starts. Only setup changes that.
const STARTS: Duration = Duration::from_secs(60);

/// What a look at the files found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Same,
    /// Something changed that is only shown.
    Shown,
    /// Something changed that the loop goes by.
    Files,
}

/// When a file was written last, and how long it is. `None` for one that is not there.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(home: &Home, name: &str) -> Stamp {
    let about = std::fs::metadata(home.place(name)).ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// What is known from one look to the next.
pub(super) struct Together<'a> {
    outside: &'a Outside<'a>,
    home: &'a Home,
    files: Option<[Stamp; FILES.len()]>,
    only_shown: Option<[Stamp; ONLY_SHOWN.len()]>,
    sign_in: Option<SignIn>,
    others_read: Option<bool>,
    starts: Option<(Duration, Starts)>,
    /// The characters in the order in which this program saw them first.
    order: Vec<u64>,
    happened: Happened,
    /// What was put together last.
    before: Shown,
}

impl<'a> Together<'a> {
    pub(super) fn new(outside: &'a Outside<'a>, home: &'a Home) -> Together<'a> {
        Together {
            outside,
            home,
            files: None,
            only_shown: None,
            sign_in: None,
            others_read: None,
            starts: None,
            order: Vec::new(),
            happened: Happened::since(seconds(outside)),
            before: Shown::default(),
        }
    }

    /// Looks whether a file or something at Windows is another than at the last look.
    pub(super) fn look(&mut self) -> Look {
        let mut look = Look::Same;
        let programs = self.outside.programs;
        let sign_in = programs.sign_in();
        let others_read = programs.others_read();
        if (sign_in, others_read) != (self.sign_in, self.others_read) {
            (self.sign_in, self.others_read) = (sign_in, others_read);
            look = Look::Shown;
        }
        let now = self.outside.clock.running();
        let fresh = |(at, _): &(Duration, Starts)| now.saturating_sub(*at) < STARTS;
        if !self.starts.as_ref().is_some_and(fresh) {
            let starts = overview::starts(self.outside);
            if self.starts.replace((now, starts)).map(|(_, old)| old) != Some(starts) {
                look = Look::Shown;
            }
        }
        let only_shown = ONLY_SHOWN.map(|name| stamp(self.home, name));
        if self.only_shown.replace(only_shown) != Some(only_shown) {
            self.happened.read(self.home);
            look = Look::Shown;
        }
        let files = FILES.map(|name| stamp(self.home, name));
        if self.files.replace(files) != Some(files) {
            look = Look::Files;
        }
        look
    }

    /// The whole, with what the loop said.
    pub(super) fn put(&mut self, facts: Facts, life: Life) -> Shown {
        let now = seconds(self.outside);
        let mut shown = match self.read(facts.clone()) {
            Ok(shown) => shown,
            // The rest stays as it was.
            Err(error) => Shown {
                trouble: Some(error),
                facts,
                ..self.before.clone()
            },
        };
        (shown.now, shown.life) = (now, life);
        (shown.sign_in, shown.others_read) = (self.sign_in, self.others_read);
        shown.reader_starts = self.starts.map(|(_, starts)| starts);
        // Whoever the file names at the first look was there before this start.
        let met = match self.home.link() {
            Ok(Some(link)) => [link.met, link.allowed, link.refused, link.skip].concat(),
            _ => Vec::new(),
        };
        let before = std::mem::take(&mut self.before);
        self.happened.compare(&before, &shown, &met);
        shown.log = self.happened.entries();
        self.before = shown.clone();
        shown
    }

    /// What the files say.
    fn read(&mut self, mut facts: Facts) -> Result<Shown, StateError> {
        let (home, settings) = (self.home, self.home.settings()?);
        let (store, link) = (home.store()?, home.link()?);
        let site = link.as_ref().map_or(settings.site(), |link| &link.site);
        let mut shown = Shown {
            trouble: facts.trouble,
            read: true,
            site: site.host().to_owned(),
            agreed: gate::agreed(&store, site),
            share: gate::shares(home, site),
            label: settings.label().to_owned(),
            home_assistant: home_assistant(home, &store),
            // Who was never asked wants to be told.
            tell_of_new: store.get(TELL_OF_NEW) != Some(Value::Bool(false)),
            told_of_closing: store.get(TOLD_OF_CLOSING) == Some(Value::Bool(true)),
            ..Shown::default()
        };
        let last = match &link {
            Some(link) => home.last(&link.key_id)?,
            None => Last::default(),
        };
        // The person can end a link also where the notice is not agreed to, or not to this one.
        shown.link = link.as_ref().map(|link| Linked {
            ended: End::kept(&last).and_then(LinkEnd::of).or(facts.link_ended),
            key_id: link.key_id.clone(),
            account: link.account.clone(),
            site_name: link.site_name.clone(),
            goes_to: link.upload.host_line(),
            since: link.linked_at,
            send_new: link.send_new,
        });
        if !shown.agreed {
            // Nobody was asked, and what the loop said before is over.
            return Ok(shown);
        }
        if facts.upload.time.is_none() {
            // The loop did not come to it yet, or has nothing to do.
            let known = Known::of(&last);
            let later = facts.upload.later;
            facts.upload = known.upload;
            facts.upload.later = later;
            facts.newest = facts.newest.or(known.newest);
        }
        let old_skips = home.old_skips()?;
        shown.characters = self.characters(&facts, link.as_ref(), &last, &old_skips);
        facts.characters = shown
            .characters
            .iter()
            .filter_map(|one| one.seen.clone())
            .collect();
        shown.facts = facts;
        Ok(shown)
    }

    /// Everybody who is known, each in the place that it got first.
    fn characters(
        &mut self,
        facts: &Facts,
        link: Option<&Link>,
        last: &Last,
        old_skips: &[u64],
    ) -> Vec<Character> {
        let in_book = || facts.characters.iter().map(|one| one.uid);
        let mut known: Vec<u64> = Vec::new();
        if let Some(link) = link {
            let answered = [&link.allowed, &link.refused, &link.skip];
            known.extend(link.met.iter().chain(answered.into_iter().flatten()));
        }
        known.extend(old_skips);
        known.extend(in_book());
        for uid in known {
            if !self.order.contains(&uid) {
                self.order.push(uid);
            }
        }
        let one = |&uid: &u64| {
            let seen = facts.characters.iter().find(|one| one.uid == uid).cloned();
            let choice = match link.map_or(Choice::NotAsked, |link| link.choice(uid)) {
                // The reader still keeps it away. Only the person's yes brings it back.
                Choice::NotAsked if old_skips.contains(&uid) => Choice::Skipped,
                choice => choice,
            };
            // Of one that nobody answered about and that is not there now, nothing is known.
            (seen.is_some() || choice != Choice::NotAsked).then(|| Character {
                uid,
                seen,
                in_world: facts.in_world.contains(&uid),
                choice,
                sent: last.sent_at.get(&uid).copied(),
            })
        };
        self.order.iter().filter_map(one).collect()
    }
}

fn home_assistant(home: &Home, store: &dyn Store) -> HomeAssistant {
    if home_assistant::target(home).is_some() {
        // The address as it is kept, for the one of a message holds the key.
        let kept = store.get("ha");
        let address = kept.as_ref().and_then(|ha| ha.get("address")?.as_str());
        if let Some(address) = address.and_then(|text| HaAddress::parse(text).ok()) {
            return HomeAssistant::On {
                encrypted: address.as_str().starts_with("https://"),
                address: address.as_str().to_owned(),
            };
        }
    }
    match ccomem_ha::state(store, &HaKeyFile(home)) {
        HaState::KeyNotRead => HomeAssistant::KeyNotRead,
        HaState::Off | HaState::On(_) => HomeAssistant::Off,
    }
}
