//! `cargo tools <command>`. The alias is in `.cargo/config.toml`.

use std::env;
use std::process::ExitCode;

use kangentic_repo_tools::{bash_guard, public_scan};

const HELP: &str = "\
cargo tools bash-guard                 the hook that stops a chained shell command of an agent
cargo tools public-scan <what>         stops a commit or a push that would show something private";

fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let code = match words.split_first() {
        Some((name, _)) if name == "bash-guard" => bash_guard::run(),
        Some((name, rest)) if name == "public-scan" => public_scan::run(rest),
        _ => {
            eprintln!("{HELP}");
            2
        }
    };
    ExitCode::from(code)
}
