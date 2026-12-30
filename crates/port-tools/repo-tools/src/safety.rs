//! `cargo tools safety` fails when a Rust test that runs on this computer can start or end a process, or opens a
//! firewall prompt.
//!
//! The check of a branch runs it before any test. A bug in such a test could end the user's real agents, so it carries
//! `#[ignore]` and runs in the test container (AGENTS.md). Starting `git` is allowed. A test that is harmless for
//! another reason says why in a comment above it: `// runs-here: <why>`.
//!
//! Windows asks the user about the firewall when a new program listens on every network address. Every worktree builds a
//! program of its own, so one such test covered the screen with seven prompts in a night. A test listens on 127.0.0.1.
//!
//! It reads text, not types. It follows a test into the free functions and the types it names, in its own crate and in
//! the crates of this repo that one depends on. A process behind a macro, an unusual API or a longer chain gets past
//! it, so review still looks.
//!
//! It also fails on a test file that no program has, because nothing else says that its tests never run. Each program is
//! linked by itself, so a crate has one: `autotests = false`, and `tests/main.rs` with a `mod` line for each file.
//!
//! And it fails on a claim that stands where something is drawn. Dioxus catches a panic there, so that claim fails no test.

pub mod claims;
pub mod crates;
mod functions;
pub mod programs;
pub mod reach;

use std::path::PathBuf;

use crate::checkout::root;
use crate::error::ToolError;

/// Says what is wrong in the crates of this checkout or of the one that is named, and gives what the program ends with.
pub fn run(folder: Option<&str>) -> Result<u8, ToolError> {
    let root = folder.map_or_else(root, |folder| Ok(PathBuf::from(folder)))?;
    let crates = crates::read_crates(&root)?;
    let lost = programs::lost_tests(&crates);
    for line in &lost {
        eprintln!("safety: {line}");
    }
    let swallowed = claims::swallowed_claims(&crates);
    for claim in &swallowed {
        eprintln!("safety: {claim}");
    }
    let found = reach::unsafe_tests(&crates);
    for test in &found {
        eprintln!("safety: {test}");
    }
    if !found.is_empty() {
        eprintln!(
            "safety: mark each one #[ignore = \"needs the VM\"], or give it a fake or 127.0.0.1. When it is harmless, say why above it: // runs-here: <why>"
        );
    }
    if !lost.is_empty() || !swallowed.is_empty() || !found.is_empty() {
        return Ok(1);
    }
    println!(
        "safety: no test that runs here starts or ends a process, or opens a firewall prompt, and no claim stands where something is drawn"
    );
    Ok(0)
}
