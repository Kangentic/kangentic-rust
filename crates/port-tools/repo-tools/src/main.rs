//! `cargo tools <command>`. The alias is in `.cargo/config.toml`.

use std::env;
use std::process::ExitCode;

use kangentic_repo_tools::error::ToolError;
use kangentic_repo_tools::{
    api, bash_guard, circles, docs, libraries, licenses, notices, public_scan, review_pack, safety,
};

const HELP: &str = "\
cargo tools api <crate> [<Name>...]    what a crate offers: its public names, or these definitions
cargo tools bash-guard                 stops a chained shell command of an agent, once .claude/settings.json starts it as the hook
cargo tools circles [folder]           fails when crates use each other in a circle, which stops the live updates of a page,
                                      and when one uses what lies above it or lies inside of another
cargo tools docs [folder or page]      fails when a page of docs/ names something that is not there
cargo tools libraries take|keep [program|page]
                                       the outside libraries another worktree compiled, for a new one, or those of this one for others
cargo tools licenses [folder]          fails when a library has a license nobody cleared, or the notices are out of date
cargo tools notices --repo             writes THIRD_PARTY_NOTICES
cargo tools notices <file>             writes the license texts of all that is in a package
cargo tools public-scan <what>         stops a commit or a push that would show something private
cargo tools review-pack [<base>]        what the finders of a code review read. --help has its options
cargo tools safety [folder]            fails on a test that can start or end a process here, never runs, or claims where no claim can fail";

/// Gives what the program ends with, and says what went wrong.
fn code_of(name: &str, result: Result<u8, ToolError>) -> u8 {
    result.unwrap_or_else(|error| {
        eprintln!("{name}: {error}");
        1
    })
}

fn ended(name: &str, result: Result<(), ToolError>) -> u8 {
    code_of(name, result.map(|()| 0))
}

fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let code = match words.split_first() {
        Some((name, rest)) if name == "api" => ended(name, api::run(rest)),
        Some((name, _)) if name == "bash-guard" => bash_guard::run(),
        Some((name, rest)) if name == "circles" && rest.len() < 2 => {
            code_of(name, circles::run(rest.first().map(String::as_str)))
        }
        Some((name, rest)) if name == "docs" => code_of(name, docs::run(rest)),
        Some((name, rest)) if name == "libraries" => ended(name, libraries::run(rest)),
        Some((name, rest)) if name == "licenses" && rest.len() < 2 => {
            ended(name, licenses::run(rest.first().map(String::as_str)))
        }
        Some((name, [file]))
            if name == "notices" && (file == "--repo" || !file.starts_with('-')) =>
        {
            ended(name, notices::run((file != "--repo").then_some(file)))
        }
        Some((name, rest)) if name == "public-scan" => public_scan::run(rest),
        Some((name, rest)) if name == "review-pack" => review_pack::run(rest),
        Some((name, rest)) if name == "safety" && rest.len() < 2 => {
            code_of(name, safety::run(rest.first().map(String::as_str)))
        }
        _ => {
            eprintln!("{HELP}");
            2
        }
    };
    ExitCode::from(code)
}
