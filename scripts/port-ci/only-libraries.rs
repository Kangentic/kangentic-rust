//! Stands in for the compiler of our own crates, and refuses each of them.
//!
//! Cargo builds with it all outside libraries of a job and nothing of ours, so what is then in `target` is what the cache of
//! GitHub should hold. Cargo asks it first what the real compiler can do, and those questions are passed on.
//! `scripts/port-ci/libraries.mjs` compiles and uses it.

use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut words = std::env::args_os().skip(1);
    let Some(compiler) = words.next() else {
        return ExitCode::from(2);
    };
    let words: Vec<_> = words.collect();
    // `___` is the name in Cargo's own questions.
    let is_crate = words
        .windows(2)
        .any(|pair| pair[0] == "--crate-name" && pair[1] != "___");
    if is_crate {
        eprintln!("error: only the outside libraries are built here");
        return ExitCode::FAILURE;
    }
    match Command::new(compiler).args(words).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
