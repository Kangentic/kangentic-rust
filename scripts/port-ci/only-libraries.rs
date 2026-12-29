//! Stands in for the compiler, and refuses a part of our own crates.
//!
//! When `PORT_CI_SCCACHE` names a program that keeps what the compiler answers, all goes through that one, and only programs and
//! tests are refused, which it cannot keep. Without it:
//!
//! Cargo builds with it all outside libraries of a job and nothing of ours, so what is then in `target` is what the cache of
//! GitHub should hold. Cargo asks it first what the real compiler can do, and those questions are passed on.
//! `scripts/port-ci/libraries.mjs` compiles and uses it.

use std::ffi::{OsStr, OsString};
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut words = std::env::args_os().skip(1);
    let Some(compiler) = words.next() else {
        return ExitCode::from(2);
    };
    let words: Vec<_> = words.collect();
    if let Some(keeper) = std::env::var_os("PORT_CI_SCCACHE") {
        return keep(&keeper, &compiler, &words);
    }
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

/// Compiles what `keeper` can hand out again later, and what that needs to be compiled at all.
fn keep(keeper: &OsStr, compiler: &OsStr, words: &[OsString]) -> ExitCode {
    let after = |option: &str| {
        words
            .windows(2)
            .find(|pair| pair[0] == option)
            .map(|pair| pair[1].to_string_lossy())
    };
    // Cargo's own questions name `bin` too, and its build stops when they are refused.
    let is_needed = after("--crate-name")
        .is_none_or(|name| name == "___" || name.starts_with("build_script"));
    let is_program = after("--crate-type").is_some_and(|kind| kind == "bin") && !is_needed;
    if is_program || words.iter().any(|word| word == "--test") {
        eprintln!("error: no program is built here");
        return ExitCode::FAILURE;
    }
    match Command::new(keeper).arg(compiler).args(words).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
