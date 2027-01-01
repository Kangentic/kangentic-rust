//! The port beside the original, on what `fixtures/record.ts` recorded.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]
#![expect(
    clippy::unit_arg,
    reason = "an action that gives nothing back is one line of a table"
)]

mod artifacts;
mod board;
mod fake_window;
mod graph;
mod next_project;
mod pages;
mod play;
mod project_cache;
mod projects;
mod sessions;
mod settings;
mod small_stores;
mod stage;
mod workflows;

use std::rc::Rc;

use kangentic_port_fixtures::load;
use serde_json::Value;

/// One test for each recording of scenarios.
macro_rules! recorded {
    ($($name:ident $fixture:literal,)+) => {
        $(#[test]
        fn $name() {
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), $fixture) {
                crate::play::play(&case);
            }
        })+
    };
}
use recorded;

#[test]
fn every_store_starts_as_the_original() {
    let window = Rc::new(fake_window::FakeWindow::new(Value::Null));
    let stage = stage::Stage::new(&window, &Value::Null);
    load(env!("CARGO_MANIFEST_DIR"), "start-state")[0].assert_returns(&stage.everything());
}
