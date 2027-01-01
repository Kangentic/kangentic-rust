//! What stands in for the agents in a core that may start none, such as that of a test: it answers for the sessions, the
//! workflows and the Design agent.
//!
//! `may_start.rs` of the core decides which core that is.

pub mod no_agents;
pub mod no_design_agent;
pub mod no_workflow_agents;
