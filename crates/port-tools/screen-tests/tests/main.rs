//! Tests of the screens in a browser, on the page of the port or of 0.74.0.
//!
//! `scripts/port-spec.mjs` starts this, with the page and the browser. A file of tests lies in `screens/`. How to write one is in
//! `docs/contributing/rust-app.md`. Alone, as `cargo test` does it, the program checks its lists and opens no browser.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]
#![expect(
    dead_code,
    reason = "files that are still in TypeScript need more of a page than those here"
)]

mod app;
mod expect;
mod locator;
mod page;
mod runner;
mod screens;
mod steps;

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if std::env::var_os("PORT_SPEC_FILES").is_none() {
        let count = runner::check_lists();
        println!("{count} cases, which node scripts/port-spec.mjs plays in a browser");
        return ExitCode::SUCCESS;
    }
    let files = runner::chosen();
    if arguments.iter().any(|argument| argument == "--list") {
        runner::print_names(&files);
        return ExitCode::SUCCESS;
    }
    if runner::play(&files) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
