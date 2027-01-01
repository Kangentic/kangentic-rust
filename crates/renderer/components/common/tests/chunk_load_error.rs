//! Which errors say that a part of the page could not be loaded, beside what the original answers.

use kangentic_port_fixtures::{Case, load};
use kangentic_ui_common::failures::chunk_load_error::*;
use serde::Serialize;

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}

#[test]
fn chunk_load_errors() {
    check("is-chunk-load-error", |case| {
        is_chunk_load_error(&case.argument::<String>(0))
    });
}
