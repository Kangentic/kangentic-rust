//! Test helpers.

use kangentic_port_fixtures::load;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Reads each value the original typed, and writes it back the same.
pub(crate) fn assert_round_trips<T: Serialize + DeserializeOwned>(fixture: &str) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&case.argument::<T>(0));
    }
}
