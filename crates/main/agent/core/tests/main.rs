//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]
#![recursion_limit = "256"]

#[path = "agents/main.rs"]
mod agents;
#[path = "../../../project-boards/tests/world.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod board_world;
#[path = "project_context/main.rs"]
mod project_context;
