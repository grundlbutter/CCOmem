//! The gate: before this Windows account agreed to the notice, the program
//! opens no pipe and sends no request, whatever word it was started with.
//!
//! [`agreed`] alone decides whether the gate is open. A command that reads
//! the game's data or sends anything passes through [`pass`], which shows the
//! notice to a person who can answer it. Every other command does its work
//! with [`Shut`] in place of the reader and of the web while the gate is
//! closed.

use crate::address::{Address, Site};
use crate::outside::{Outside, Window};
use crate::ports::{Asking, Seconds};
use crate::reader::{Reader, ReaderError, Readers};
use crate::state::{Home, Link, StateError};
use crate::web::{Web, WebError};
use ccomem_notice::{
    needs_notice, run_notice, stored_decision, Answer, ConsoleForm, Notice, NoticeError, NoticeUi,
    Outcome,
};
use ccomem_ports::{Store, WebFailure};

/// What a command says that needs the notice where nobody can answer it.
pub const READ_FIRST: &str = "Read the notice first: ccomem consent";

/// Whether the person agreed to the notice of today for this site. The
/// answer to a notice that named another site does not count.
pub fn agreed(store: &dyn Store, site: &Site) -> bool {
    !needs_notice(stored_decision(store).as_ref(), site.host())
}

/// Whether they also chose to share what their characters see of other
/// players. This version of the program sends nothing of the kind.
pub(crate) fn shares(home: &Home, site: &Site) -> bool {
    home.store().is_ok_and(|store| {
        agreed(&store, site) && stored_decision(&store).is_some_and(|decision| decision.share)
    })
}

/// Changes the choice about sharing in an answer that stands. `false` when there is none for the
/// site in use: this never makes one.
///
/// It is not there yet, and nothing calls it. Package C puts the real one in its place.
pub fn set_share(home: &Home, on: bool) -> Result<bool, StateError> {
    let _package_c = (home, on);
    Ok(false)
}

/// Whether the gate is open for the site in use. Files that cannot be read
/// keep it closed.
pub fn is_open(home: &Home) -> bool {
    match (home.site_in_use(), home.store()) {
        (Ok(site), Ok(store)) => agreed(&store, &site),
        _ => false,
    }
}

/// The window as something that can show the notice.
struct AsWindow<'a>(&'a dyn Window);

impl NoticeUi for AsWindow<'_> {
    fn show(&mut self, notice: &Notice, share_now: bool, again: bool) -> Option<Answer> {
        self.0.show(notice, share_now, again)
    }
}

/// Shows the notice for this site, as a window where there can be one and
/// else in the console, and keeps the answer.
fn show(
    outside: &Outside,
    home: &Home,
    store: &mut dyn Store,
    site: &Site,
) -> Result<Outcome, NoticeError> {
    let clock = Seconds(outside.clock);
    let mut window = AsWindow(outside.window);
    let outcome = match run_notice(&mut window, store, &clock, site.host()) {
        Err(NoticeError::NotShown) => {
            let mut console = Asking(outside.console);
            run_notice(
                &mut ConsoleForm::new(&mut console),
                store,
                &clock,
                site.host(),
            )
        }
        shown => shown,
    }?;
    if let Outcome::Agreed { share } = outcome {
        copy_choice(outside, home, site, share);
    }
    Ok(outcome)
}

/// Writes the choice about other players into the link as well, where it is
/// kept only to be seen.
fn copy_choice(outside: &Outside, home: &Home, site: &Site, share: bool) {
    let link = home.link().ok().flatten();
    let Some(link) = link.filter(|link| link.site == *site && link.sightings != share) else {
        return;
    };
    let copied = home.change_link(&link.key_id, |link: &mut Link| link.sightings = share);
    if let Err(error) = copied {
        outside.console.say(&format!("{error}."));
    }
}

/// Lets a command through when the person agreed to the notice for this site.
/// When they did not, and can answer, the notice is shown to them first.
pub fn pass(outside: &Outside, home: &Home, site: &Site) -> bool {
    let say = |text: &str| outside.console.say(text);
    let mut store = match home.store() {
        Ok(store) => store,
        Err(error) => {
            say(&format!("{error}."));
            return false;
        }
    };
    if agreed(&store, site) {
        return true;
    }
    if !outside.console.attended() {
        say(READ_FIRST);
        return false;
    }
    match show(outside, home, &mut store, site) {
        Ok(Outcome::Agreed { .. }) => true,
        Ok(Outcome::Cancelled | Outcome::Unchanged) => {
            say("Nothing was linked and nothing is sent.");
            false
        }
        Err(error) => {
            say(&format!("{error}. Nothing was linked and nothing is sent."));
            false
        }
    }
}

/// `ccomem consent`: shows the notice with the choice as it was made last,
/// and says what became of the answer. `true` when the person agrees to it.
pub fn consent(outside: &Outside, home: &Home) -> bool {
    let say = |text: String| outside.console.say(&text);
    let (site, mut store) = match (home.site_in_use(), home.store()) {
        (Ok(site), Ok(store)) => (site, store),
        (Err(error), _) | (_, Err(error)) => {
            say(format!("{error}."));
            return false;
        }
    };
    let host = site.host();
    match show(outside, home, &mut store, &site) {
        Ok(Outcome::Agreed { share }) => {
            let share = if share { "yes" } else { "no" };
            say(format!(
                "Stored: you agreed to the notice for {host}. Sharing what your characters see \
                 of other players: {share}."
            ));
            true
        }
        Ok(Outcome::Unchanged) => {
            say(format!(
                "Nothing was changed: your earlier answer for {host} stands."
            ));
            true
        }
        Ok(Outcome::Cancelled) => {
            say(format!(
                "Nothing was stored: you did not agree to the notice for {host}. What was stored \
                 before stays as it was."
            ));
            false
        }
        Err(error) => {
            say(format!("Nothing was stored: {error}."));
            false
        }
    }
}

/// The reader and the web while the gate is closed: nothing can be reached.
pub struct Shut;

impl Readers for Shut {
    fn connect(&self) -> Result<Box<dyn Reader>, ReaderError> {
        Err(ReaderError::NotAgreed)
    }
}

impl Web for Shut {
    fn send(
        &self,
        _method: &str,
        _address: &Address,
        _headers: &[(&str, &str)],
        _body: &[u8],
    ) -> Result<(u16, Vec<u8>), WebError> {
        Err(WebError::NotSent)
    }
}

impl ccomem_ports::Web for Shut {
    fn post_json(
        &self,
        _address: &str,
        _body: &[u8],
        _time_limit_ms: u32,
    ) -> Result<(u16, Vec<u8>), WebFailure> {
        Err(WebFailure::Other)
    }
}
