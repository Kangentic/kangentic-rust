//! Shows what a crate offers, so a task that only calls it does not read its source. The shared types alone are
//! about 160,000 tokens.
//!
//! A definition is printed without its comments and attributes, and a function without its body.

use std::path::Path;

use crate::error::{ToolError, of_file};
use crate::{checkout, git};
use items::{File, Item, Kind};

pub mod items;

pub const USAGE: &str = "usage: cargo tools api [--from <branch>] <crate> [<Name>...]";

struct Source {
    /// Its path in the repo.
    place: String,
    file: File,
}

fn source(place: String, text: &str) -> Source {
    Source {
        place,
        file: File::read(&text.replace("\r\n", "\n")),
    }
}

fn files_below(folder: &Path, place: &str, found: &mut Vec<Source>) -> Result<(), ToolError> {
    for entry in std::fs::read_dir(folder).map_err(of_file(folder))? {
        let entry = entry.map_err(of_file(folder))?;
        let (path, name) = (entry.path(), entry.file_name());
        let place = format!("{place}/{}", name.to_string_lossy());
        if path.is_dir() {
            files_below(&path, &place, found)?;
        } else if place.ends_with(".rs") {
            let text = std::fs::read(&path).map_err(of_file(&path))?;
            found.push(source(place, &String::from_utf8_lossy(&text)));
        }
    }
    Ok(())
}

/// The files of `crates/<name>/src`, as they are here or on a branch.
fn sources(root: &Path, name: &str, branch: Option<&str>) -> Result<Vec<Source>, ToolError> {
    let place = format!("crates/{name}/src");
    let mut found = Vec::new();
    if let Some(branch) = branch {
        let failed = || ToolError::Program(format!("git, asked for {branch},"));
        let folder = format!("{place}/");
        let listed = git::output(
            root,
            &["ls-tree", "-r", "--name-only", branch, "--", &folder],
        );
        for file in listed
            .ok_or_else(failed)?
            .lines()
            .filter(|file| file.ends_with(".rs"))
        {
            let text = git::output(root, &["show", &format!("{branch}:{file}")]);
            found.push(source(file.to_owned(), &text.ok_or_else(failed)?));
        }
    } else if root.join(&place).is_dir() {
        files_below(&root.join(&place), &place, &mut found)?;
        found.sort_by(|one, other| one.place.cmp(&other.place));
    }
    Ok(found)
}

/// Every public name, one line for each file.
fn overview(sources: &[Source], name: &str, from: &str) -> String {
    let folder = format!("crates/{name}/src/");
    let mut text = String::new();
    for Source { place, file } in sources {
        let own = file
            .items
            .iter()
            .filter(|item| item.kind != Kind::Impl && item.owner.is_none());
        let shown: Vec<String> = own
            .map(|item| match item.kind {
                Kind::Fn => format!("{}()", item.name),
                Kind::Use => format!("use {}", item.name),
                _ => item.name.clone(),
            })
            .collect();
        if !shown.is_empty() {
            text += &format!("{}: {}\n", place.replacen(&folder, "", 1), shown.join(", "));
        }
    }
    text + &format!("\nDefinitions: cargo tools api {from}{name} <Name>...\n")
}

/// The definitions of a name, the methods and the traits of a type. None when nothing public is called so.
fn definitions(sources: &[Source], wanted: &str) -> Option<String> {
    let plain = wanted.strip_suffix("()").unwrap_or(wanted);
    let mut parts = plain.split("::");
    let (first, method) = (
        parts.next().unwrap_or_default(),
        parts.next().filter(|one| !one.is_empty()),
    );
    let is_wanted = |item: &Item| match method {
        _ if matches!(item.kind, Kind::Impl | Kind::Use) => false,
        Some(method) => item.owner.as_deref() == Some(first) && item.name == method,
        None => item.name == first,
    };
    let mut text = String::new();
    for Source { place, file } in sources {
        for item in file.items.iter().filter(|item| is_wanted(item)) {
            let owner = item
                .owner
                .as_ref()
                .map(|owner| format!(" ({owner})"))
                .unwrap_or_default();
            let shown = file.definition(item);
            text += &format!("// {place}:{}{owner}\n{shown}\n", file.line_of(item));
        }
    }
    if method.is_none() {
        let (mut members, mut traits) = (Vec::new(), Vec::new());
        for Source { file, .. } in sources {
            for item in file
                .items
                .iter()
                .filter(|item| item.owner.as_deref() == Some(first))
            {
                if item.kind == Kind::Impl {
                    traits.push(item.name.as_str());
                } else {
                    let shown = file.definition(item);
                    let lines: Vec<&str> = shown.lines().map(str::trim).collect();
                    members.push(format!("  {}\n", lines.join(" ")));
                }
            }
        }
        if !members.is_empty() {
            text += &format!("// members of {first}\n{}", members.concat());
        }
        if !traits.is_empty() {
            text += &format!("// {first} implements {}\n", traits.join(", "));
        }
    }
    (!text.is_empty()).then(|| text + "\n")
}

pub fn run(words: &[String]) -> Result<(), ToolError> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let (branch, rest) = match words.as_slice() {
        ["--from", branch, rest @ ..] => (Some(*branch), rest),
        rest => (None, rest),
    };
    let Some((name, wanted)) = rest
        .split_first()
        .filter(|(name, _)| !name.starts_with('-'))
    else {
        return Err(ToolError::Refused(USAGE.into()));
    };
    let sources = sources(&checkout::root()?, name, branch)?;
    if sources.is_empty() {
        let place = branch
            .map(|branch| format!(" on {branch}"))
            .unwrap_or_default();
        return Err(ToolError::Refused(format!("no crates/{name}/src{place}")));
    }
    if wanted.is_empty() {
        let from = branch
            .map(|branch| format!("--from {branch} "))
            .unwrap_or_default();
        print!("{}", overview(&sources, name, &from));
        return Ok(());
    }
    let mut missing = Vec::new();
    for wanted in wanted {
        match definitions(&sources, wanted) {
            Some(text) => print!("{text}"),
            None => missing.push(*wanted),
        }
    }
    let about = format!(
        "found no public {} in {name}. Without a name, the command lists what it finds. A name a macro makes up is not in it: search crates/{name}/src.",
        missing.join(", ")
    );
    if missing.len() == wanted.len() {
        return Err(ToolError::Refused(about));
    }
    if !missing.is_empty() {
        eprintln!("api: {about}");
    }
    Ok(())
}
