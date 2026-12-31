//! Tests of the finished web demo in a browser, as the website shows it.
//!
//! `node demo/tests.mjs` starts this over a build, with the browser and what the demo's scenes are. Page, runner and assertions are those
//! of the screen tests. Alone, as `cargo test` does it, the program checks its runner, and opens no browser.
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

// The claims of what stands below count, as in the program of the screen tests, and the runner asks for the numbers.
#[macro_use]
#[path = "../counted.rs"]
mod counted;

#[expect(dead_code, reason = "the screen tests need more of it than those here")]
#[path = "../runner.rs"]
mod runner;

mod cycles;
mod frame;
mod scenes;
mod screens;
mod server;
mod terminals;

use std::process::ExitCode;
use std::time::Duration;

use screens::FILES;

const CASE_TIME: Duration = Duration::from_secs(15);

fn main() -> ExitCode {
    let has = |name| std::env::var_os(name).is_some();
    if has("PORT_SPEC_LIST") {
        runner::check_lists();
        for (file, cases) in FILES {
            for name in cases.names() {
                println!("{}", serde_json::json!({ "spec": file, "name": name }));
            }
        }
        return ExitCode::SUCCESS;
    }
    if !has("PORT_SPEC_FILES") {
        println!("node demo/tests.mjs plays the web demo in a browser");
        frame::prove();
        server::prove();
        terminals::prove();
        runner::prove();
        return ExitCode::SUCCESS;
    }
    if runner::play(&runner::chosen()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
