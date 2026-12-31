//! `kangentic-symbols <command>`. `scripts/port-symbols.mjs` and `kangentic-app package` call it.

use std::env;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kangentic_symbols::error::{SymbolsError, of_file};
use kangentic_symbols::{list, report, take};

const HELP: &str = "\
kangentic-symbols page <screens> <names> <list>      take the names out of the page, and keep it with them.
                                                     The browser compiles the functions on the list ahead
kangentic-symbols first <page> <numbers> <list>      write that list, from numbers of functions in a page with names
kangentic-symbols begin <folder> <version> <commit>  empty the folder of a build. A commit of - is none
kangentic-symbols take <program> <folder> [shipped]  keep the names of a program or a page
kangentic-symbols check <folder> <program>...        fail unless each of them has its names there
kangentic-symbols names <folder> <report>            print the stacks of a report with their names
";

fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match run(&words) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprint!("{HELP}");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("[symbols] {error}");
            ExitCode::FAILURE
        }
    }
}

/// False when the words are no command.
fn run(words: &[&str]) -> Result<bool, SymbolsError> {
    match words {
        ["page", screens, names, list] => {
            let home = env::home_dir().unwrap_or_default();
            let [screens, names, list] = [screens, names, list].map(Path::new);
            take::divide_page(screens, names, &home, list)?;
        }
        ["first", page, numbers, list] => {
            let [page, numbers, list] = [page, numbers, list].map(Path::new);
            take::list_first(page, numbers, list)?;
        }
        ["begin", folder, version, commit] => {
            let commit = Some(*commit).filter(|commit| *commit != "-");
            take::begin(Path::new(folder), version, commit)?;
        }
        ["take", program, folder] => take::take(Path::new(program), Path::new(folder), None)?,
        ["take", program, folder, shipped] => {
            take::take(
                Path::new(program),
                Path::new(folder),
                Some(Path::new(shipped)),
            )?;
        }
        ["check", folder, needed @ ..] => {
            let needed: Vec<String> = needed.iter().map(|name| (*name).to_owned()).collect();
            let found = list::check(Path::new(folder), &needed)?;
            for entry in &found.files {
                println!("{} {} {}", entry.name, entry.number, entry.names);
            }
        }
        ["names", folder, path] => {
            let path = PathBuf::from(path);
            let data = fs::read(&path).map_err(of_file(&path))?;
            let text = report::name_all(Path::new(folder), &data)?;
            let printed = std::io::stdout().write_all(text.as_bytes());
            printed.map_err(of_file(Path::new("the screen")))?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}
