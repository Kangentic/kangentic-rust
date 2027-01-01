//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod claude;
/// Every agent's real adapter on a computer in a temporary folder, as the tests of the adapters have it.
#[expect(clippy::expect_used, reason = "a test fails by panicking")]
#[expect(dead_code, reason = "these tests need less of it")]
#[path = "../../core/tests/agents/computer.rs"]
mod computer;
mod each_agent;
mod every_question;
mod folder_scan;
mod sent_ids;
