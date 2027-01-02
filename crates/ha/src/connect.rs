//! Setting Home Assistant up from a window, and how it stands with it.
//!
//! Neither is there yet, and nothing calls them. Package C puts the real ones in their place,
//! and [`ha_setup`](crate::ha_setup) then is the form of [`connect`] for a console.

use ccomem_ports::{KeyFile, Store, Web};

use crate::commands::SetupOutcome;
use crate::target::HaAddress;

/// How it stands with Home Assistant on this PC. It holds no key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum HaState {
    /// It was never set up, or it was turned off.
    #[default]
    Off,
    /// Messages go to this address.
    On(HaAddress),
    /// It is set up, and the key could not be read, so nothing goes there.
    KeyNotRead,
}

/// Sends the test message to the address and with the key that a person typed, and saves both
/// only when it was taken.
///
/// The address may lack its `http://`, may have a path after it, and may be a whole webhook
/// address, which holds the key too. What a person typed is in no outcome.
pub fn connect(
    address: &str,
    key: &str,
    web: &dyn Web,
    store: &mut dyn Store,
    keyfile: &mut dyn KeyFile,
) -> SetupOutcome {
    let _package_c = (address, key, web, store, keyfile);
    SetupOutcome::Ended
}

/// How it stands with Home Assistant, as far as it is kept on this PC.
pub fn state(store: &dyn Store, keyfile: &dyn KeyFile) -> HaState {
    let _package_c = (store, keyfile);
    HaState::Off
}
