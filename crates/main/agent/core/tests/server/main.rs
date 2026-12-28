//! The server the agents connect to, over HTTP on this computer. Its app is the made-up one `agent-mcp-http` tests its
//! tools in, and its browser the one of `browser-sessions`.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

#[path = "../../../../browser/sessions/tests/sessions/app_windows.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod app_windows;
mod callers;
#[path = "../../../../browser/sessions/tests/sessions/desk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod desk;
#[path = "../../../../browser/sessions/tests/sessions/fakes.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fakes;
#[path = "../../../mcp-http/tests/recordings/memory.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod memory;
mod running_app;
mod search;
#[path = "../../../mcp-http/tests/recordings/stores.rs"]
mod stores;
mod unused_app;
#[path = "../../../mcp-http/tests/recordings/world.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod world;
