//! What the original did, and what its own tests say.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use serde_json::json;
use tokio::runtime;

use crate::app::PhoneApp;
use crate::testing::{Log, ManualClock, MemoryDisk, TestBackground};

mod acting;
mod base;
mod desktop_boards;
mod desktop_diffs;
mod desktop_pause;
mod desktop_starts;
mod desktop_tasks;
mod desktop_typing;
mod desktop_workflows;
mod feeds;
mod identity;
mod logged;
mod mappers;
mod phone;
mod phone_sessions;
mod quick_pair;
mod relay;
mod reports;
mod roster;
mod router;
mod service;
mod session;
mod session_edges;
mod session_transport;
mod usage;
#[path = "../../../agent/commands/src/tests/workflow_app.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod workflow_app;
mod world;

pub(crate) use service::idle_bridge;

/// The made-up app with nothing in it, what it runs behind an answer, and what it notes.
pub(crate) fn plain_app() -> (PhoneApp, Rc<TestBackground>, Arc<Log>) {
    let log = Arc::new(Log::default());
    let (clock, timers) = ManualClock::with_timers();
    let words = SpawnProgress::new(Rc::clone(&timers), Rc::new(|_, _| {}));
    let world = world::World::new(json!({}), Arc::clone(&log), words);
    let background: Rc<TestBackground> = Rc::default();
    let runtime = runtime::Builder::new_current_thread().build().unwrap();
    let app = phone::app_of(
        &world,
        &MemoryDisk::with(&BTreeMap::new()),
        &background,
        (&clock, &timers),
        runtime.handle(),
    );
    (app, background, log)
}
