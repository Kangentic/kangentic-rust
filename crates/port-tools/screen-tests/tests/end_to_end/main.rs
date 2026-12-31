//! Tests of the whole program with a mock agent, on the port or on 0.74.0.
//!
//! `scripts/port-spec.mjs` starts this in the test container, with the program and the browser. A file of tests lies in `files/`. How to
//! write one is in `docs/contributing/rust-app.md`. Alone, as `cargo test` does it, the program checks its lists and that it starts
//! nothing outside of the container.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

#[expect(dead_code, reason = "the screen tests need more of it than those here")]
#[path = "../expect.rs"]
mod expect;
#[expect(dead_code, reason = "the screen tests need more of it than those here")]
#[path = "../locator.rs"]
mod locator;
#[expect(dead_code, reason = "the screen tests need more of it than those here")]
#[path = "../page.rs"]
mod page;
#[path = "../steps.rs"]
mod steps;

mod agents;
mod board;
mod folders;
mod http;
mod processes;
mod program;
mod recorder;
mod sessions;
mod terminal_text;

// The claims of what stands below count, as in the program of the screen tests.
#[macro_use]
#[path = "../counted.rs"]
mod counted;

mod devtools;
mod echoes;
mod files;
#[path = "../runner.rs"]
mod runner;
mod terminals;
mod tools;

use std::process::ExitCode;
use std::time::Duration;

use files::FILES;

/// What a case may take, and what may be made for all cases of a file. A start of the program is in it.
const CASE_TIME: Duration = Duration::from_secs(45);

fn main() -> ExitCode {
    if std::env::var_os("PORT_SPEC_FILES").is_none() {
        let count = runner::check_lists();
        println!(
            "{count} cases, which node scripts/port-box.mjs specs plays in the test container"
        );
        runner::prove();
        terminal_text::prove();
        http::prove();
        devtools::prove();
        program::prove();
        return ExitCode::SUCCESS;
    }
    if runner::play(&runner::chosen()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
