//! Replays the recordings of the original in the same made-up app.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

#[path = "../../../../browser/sessions/tests/sessions/app_windows.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod app_windows;
mod artifacts;
mod basics;
mod browser;
mod design_rig;
#[path = "../../../../browser/sessions/tests/sessions/desk.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod desk;
mod diagnostics;
#[path = "../../../../browser/sessions/tests/sessions/fakes.rs"]
#[expect(dead_code, reason = "these tests need less of it")]
mod fakes;
mod memory;
mod place_tools;
mod project_deletes;
mod registration;
mod scripted_page;
mod search;
mod servers;
mod steering;
mod stores;
mod tasks;
mod tools;
mod world;
