//! `kangentic-host <its file> daemon|relay [--dir <folder>]`: what the app puts on an SSH host.
//!
//! It stands where 0.74.0 has Node, at `<version>/node/bin/node`, and the file after it is where 0.74.0 has its script,
//! `<version>/app/host.js`. So the app installs, starts and replaces either of the two with the same commands, and
//! finds the version of the one that runs. The file itself is never read.
//!
//! It starts agents and ends processes, so it runs in the test container and nowhere else.

#[cfg(any(target_os = "linux", test))]
mod exit_steps;
#[cfg(target_os = "linux")]
mod host;

use std::process::ExitCode;

use kangentic_run_guard::TestBox;

fn main() -> ExitCode {
    // Before anything else, so nothing starts and no folder is made on another computer.
    match TestBox::here() {
        Ok(test_box) => run(test_box),
        Err(refused) => {
            eprintln!("kangentic-host: {refused}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_os = "linux")]
fn run(test_box: TestBox) -> ExitCode {
    host::run(test_box)
}

/// The test container is Linux, so nobody gets here.
#[cfg(not(target_os = "linux"))]
fn run(_: TestBox) -> ExitCode {
    ExitCode::FAILURE
}
