//! Tests of the screens in a browser, on the page of the port or of 0.74.0.
//!
//! `scripts/port-spec.mjs` starts this, with the page and the browser. A file of tests lies in `screens/`. How to write one is in
//! `docs/contributing/rust-app.md`. Alone, as `cargo test` does it, the program checks its lists and its runner, and opens no browser.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod app;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod artifacts;
mod board;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod browser_pane;
mod dictation;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod diff_editor;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod expect;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod gestures;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod locator;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod monitor_writes;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod page;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod pane_scripts;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod steps;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod terminal;

// What stands above keeps the claims of Rust, and what stands below gets those of this one, which count. So a part with claims that
// belong to a test, such as a helper that had `expect` in TypeScript, goes below.
#[macro_use]
mod counted;

#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod layout_change;
mod one_agent;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod runner;
mod screens;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod values;
#[expect(
    dead_code,
    reason = "files that are still in TypeScript need more of it than those here"
)]
mod workflows_page;

use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::var_os("PORT_SPEC_FILES").is_none() {
        let count = runner::check_lists();
        println!("{count} cases, which node scripts/port-spec.mjs plays in a browser");
        runner::prove();
        return ExitCode::SUCCESS;
    }
    if runner::play(&runner::chosen()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
