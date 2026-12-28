//! The agents as the app sees them, against what the original answered.
#![expect(clippy::expect_used, reason = "a test fails by panicking")]

mod agent_list;
mod asked_by_commands;
mod commands;
mod computer;
mod connection_check;
mod registry;
mod stand_in;
mod transcripts;
