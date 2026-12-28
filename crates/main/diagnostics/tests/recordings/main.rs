//! The port against recordings of the original.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the helpers here run only in tests"
)]

mod append_queue;
mod artifact_app;
mod artifact_links;
mod artifacts;
mod crashes;
mod design_agent_app;
mod design_agent_facts;
mod design_agents;
mod design_guide;
mod design_send;
mod facts;
mod health;
mod lag;
mod logs;
mod memory;
mod pictures;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
