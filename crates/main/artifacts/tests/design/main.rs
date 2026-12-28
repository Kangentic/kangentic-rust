//! The links of a task and its Design agent, against recordings of the original.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers here run only in tests"
)]

mod artifact_app;
mod artifact_links;
mod artifacts;
mod design_agent_app;
mod design_agent_facts;
mod design_agents;
mod design_guide;
mod design_send;
#[path = "../../../diagnostics/tests/recordings/lines.rs"]
mod lines;
#[path = "../../../diagnostics/tests/recordings/memory.rs"]
#[expect(dead_code, reason = "the tests of the logs need the rest")]
mod memory;
mod pictures;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
