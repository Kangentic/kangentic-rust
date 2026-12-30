//! The port against the recordings of the original.

mod agent;
mod app_workflow;
mod bench;
mod held;
mod messages;
mod rules;
mod runner;
mod runs;
mod small;
mod stop_script;
mod terminal;
mod turn_ends;
mod workflow;
/// The workflows of two boards over made-up parts, as the commands of the agents build them.
#[path = "../../agent/commands/src/tests/workflow_app.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod workflow_app;
mod workflow_turns;
mod workflows;

use std::cell::Cell;
use std::error::Error;

use kangentic_database::Stamps;
use kangentic_db_repositories::{FailureLog, SoftAccess};
use kangentic_port_fixtures::Case;

fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}

/// One moment, and ids that count up from 1.
#[derive(Default)]
struct TestStamps {
    ids: Cell<u32>,
}

impl Stamps for TestStamps {
    fn now(&self) -> String {
        "2026-12-23T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.ids.get())
    }
}

/// For the repositories of a test in which nothing fails.
struct NoFailures;

impl FailureLog for NoFailures {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        panic!("{stage}: {error}");
    }

    fn degraded(&self, error: &(dyn Error + 'static), _: SoftAccess) {
        panic!("{error}");
    }
}
