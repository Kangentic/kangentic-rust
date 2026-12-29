//! Stands before `sccache`, so that it recognizes what it was asked before.
//!
//! `sccache` takes each variable that begins with `CARGO_` for a part of the question. Some say only how Cargo was called: which
//! crates somebody named, or whether its text has colors. The compiler answers the same with and without them, so they are left out.
//! Cargo sets two of them only for the crates that a command names, `CARGO_PRIMARY_PACKAGE` and `CARGO_SBOM_PATH`.
//!
//! For our own crates of a page Cargo starts `dx` in place of the compiler. `dx` writes down what it was asked, and starts the `rustc`
//! that it finds first. `sccache` takes `dx` for a compiler that it does not know, and stops. So this program starts `dx` without
//! `sccache`, and lies in the first folder of `PATH` as `rustc` too, where it puts `sccache` before the real one.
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
    let mut command = Command::new(&keeper);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(says_only_how_cargo_was_called) {
            command.env_remove(name);
        }
    }
    if is_called(&own_name, "rustc") {
        let Some(compiler) = std::env::var_os(REAL_COMPILER) else {
            eprintln!("error: {REAL_COMPILER} is not set");
            return ExitCode::from(2);
        };
        command.arg(compiler).args(&words);
    } else if let [dx, compiler, rest @ ..] = words.as_slice()
        && is_called(dx, "dx")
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
    } else {
        command.args(&words);
    }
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
