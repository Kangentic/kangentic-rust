//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod api;
mod bash_guard;
mod circles;
mod docs;
mod libraries;
mod licenses;
mod notices;
mod places;
mod public_scan;
mod review_pack;
mod safety;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The checkout these tests are in.
fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// What one run of the program gave.
#[derive(Debug)]
struct Ended {
    code: i32,
    stdout: String,
    stderr: String,
}

const PROGRAM: &str = env!("CARGO_BIN_EXE_kangentic-repo-tools");

/// Runs the built program in `folder`, as a hook or a person does.
fn run(folder: &Path, words: &[&str], input: &str) -> Ended {
    ended(Command::new(PROGRAM).args(words).current_dir(folder), input)
}

/// Leaves out the git settings of whoever runs the tests, such as one that signs each commit.
fn without_own_settings(command: &mut Command) -> &mut Command {
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", checkout().join("no-such.gitconfig"))
}

fn ended(command: &mut Command, input: &str) -> Ended {
    let pipes = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = pipes.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    Ended {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}
