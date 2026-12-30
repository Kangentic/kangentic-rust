//! Stands before `sccache`, so that it recognizes what it was asked before.
//!
//! `sccache` takes each variable that begins with `CARGO_` for a part of the question. Some say only how Cargo was called: which
//! crates somebody named, where it builds, or whether its text has colors. The compiler answers the same with and without them, so they are left out.
//! Cargo sets two of them only for the crates that a command names, `CARGO_PRIMARY_PACKAGE` and `CARGO_SBOM_PATH`.
//!
//! Cargo writes the words into a file and says `@file` when Windows does not take that many, as for `web-sys`. `sccache` reads the
//! file and then starts the compiler with all the words, which Windows refuses again. So those go to the compiler alone.
//!
//! For our own crates of a page Cargo starts `dx` in place of the compiler. `dx` writes down what it was asked, and starts the `rustc`
//! that it finds first. `sccache` takes `dx` for a compiler that it does not know, and stops. So this program starts `dx` without
//! `sccache`, and lies in the first folder of `PATH` as `rustc` too, where it puts `sccache` before the real one.
//!
//! `sccache` ends with an error when its server is gone. Then the compiler is started without it, so a build only takes longer.
//!
//! `scripts/port-ci/before-sccache.mjs` compiles it. `PORT_CI_SCCACHE` is the program that keeps the answers.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitCode};

const REAL_COMPILER: &str = "PORT_CI_RUSTC";

fn main() -> ExitCode {
    let mut words = std::env::args_os();
    let own_name = words.next().unwrap_or_default();
    let words: Vec<OsString> = words.collect();
    let Some(keeper) = std::env::var_os("PORT_CI_SCCACHE") else {
        eprintln!("error: PORT_CI_SCCACHE is not set");
        return ExitCode::from(2);
    };
    let has_too_many_words = words
        .iter()
        .any(|word| word.as_encoded_bytes().starts_with(b"@"));
    let is_for_dx = words
        .first()
        .is_some_and(|program| is_called(program, "dx"));
    let mut command = Command::new(&keeper);
    if is_called(&own_name, "rustc") {
        let Some(compiler) = std::env::var_os(REAL_COMPILER) else {
            eprintln!("error: {REAL_COMPILER} is not set");
            return ExitCode::from(2);
        };
        if has_too_many_words {
            command = Command::new(compiler);
        } else {
            command.arg(compiler);
        }
        command.args(&words);
    } else if let [dx, compiler, rest @ ..] = words.as_slice()
        && is_for_dx
    {
        let Some(folders) = with_own_folder_first() else {
            eprintln!("error: this program does not find its own folder");
            return ExitCode::from(2);
        };
        command = Command::new(dx);
        command
            .arg(compiler)
            .args(rest)
            .env("PATH", folders)
            .env(REAL_COMPILER, compiler);
    } else if let [compiler, rest @ ..] = words.as_slice()
        && has_too_many_words
    {
        command = Command::new(compiler);
        command.args(rest);
    } else {
        command.args(&words);
    }
    for (name, _) in std::env::vars_os() {
        if !is_for_dx && name.to_str().is_some_and(says_only_how_cargo_was_called) {
            command.env_remove(name);
        }
    }
    command.env("SCCACHE_IGNORE_SERVER_IO_ERROR", "1");
    match command.status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// What a profile says reaches the compiler as arguments.
fn says_only_how_cargo_was_called(name: &str) -> bool {
    [
        "CARGO_PRIMARY_PACKAGE",
        "CARGO_SBOM_PATH",
        "CARGO_INCREMENTAL",
        "CARGO_TARGET_DIR",
    ]
    .contains(&name)
        || ["CARGO_TERM_", "CARGO_NET_", "CARGO_PROFILE_"]
            .iter()
            .any(|start| name.starts_with(start))
}

fn is_called(program: &OsString, name: &str) -> bool {
    Path::new(program)
        .file_stem()
        .is_some_and(|stem| stem == name)
}

fn with_own_folder_first() -> Option<OsString> {
    let own = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let others = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::iter::once(own).chain(std::env::split_paths(&others))).ok()
}
