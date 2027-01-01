//! Sends a message through what `register_all` connected to it, and waits for what it answers. The fakes behind the
//! message write what they were asked into the bench, so that one list holds what happened, in order.

pub(super) mod boards;
pub(super) mod failures;
pub(super) mod git;
pub(super) mod phones;
pub(super) mod system;
pub(super) mod windows;

use std::rc::Rc;

use serde_json::{Value, json};

use super::ask::{One, ask};
use super::bench::Bench;
use super::world::{FakeApp, World};

/// Not the main window's page, which is 1.
pub(super) const PAGE: u32 = 7;

/// The answer, or the words of the failure.
pub(super) async fn told(
    register: impl FnOnce(&mut One),
    name: &str,
    params: Value,
) -> Result<Value, String> {
    let said = ask(register, PAGE, name, params).unwrap();
    said.await.map_err(|error| error.to_string())
}

/// An app with nothing in it, around the given list.
pub(super) fn app(bench: &Rc<Bench>) -> Rc<FakeApp> {
    let world: World = serde_json::from_value(json!({})).unwrap();
    FakeApp::new(bench, world)
}
