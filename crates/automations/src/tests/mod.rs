//! The port against the recordings of the original.

mod agent;
mod bench;
mod messages;
mod rules;
mod runner;
mod runs;
mod stop_script;
mod terminal;
mod turn_ends;
mod workflow;
mod workflow_turns;
mod workflows;

use std::cell::Cell;
use std::error::Error;

use kangentic_database::Stamps;
use kangentic_db_repositories::{FailureLog, SoftAccess};
use kangentic_port_fixtures::Case;

use crate::app::PromptTags;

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

/// `prompt-tags.ts`, which another task ports.
struct TestTags;

impl PromptTags for TestTags {
    fn defuse(&self, text: &str, tag_names: &[&str]) -> String {
        let source = format!(r"<(\s*/?\s*(?:{}))(?=[\s/>])", tag_names.join("|"));
        let pattern = kangentic_agent_common::js_regex::JsRegex::new(&source, "gi");
        pattern.replace_all_with(text, |found| format!("\u{2039}{}", &found[1]))
    }
}
