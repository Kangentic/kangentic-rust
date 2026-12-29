//! The crates of this repo, with all their Rust files.

use std::path::Path;
use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;

use crate::at_once::at_once;
use crate::error::{ToolError, of_file};
use crate::patterns::pattern;

static NAME: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?m)^\s*name\s*=\s*"([^"]+)""#));
static OURS: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*(kangentic-[0-9A-Za-z_-]+)\s*[.=]"));
static FOR_TESTS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^\[(?:target\..*\.)?dev-dependencies"));

/// The folder with all crates.
const ALL: &str = "crates";

#[derive(Debug)]
pub struct RustFile {
    /// From the root of the checkout, with `/`.
    pub path: String,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct RustCrate {
    pub name: String,
    pub manifest: String,
    pub depends_on: Vec<Dependency>,
    pub files: Vec<RustFile>,
}

/// Another crate of this repo that a manifest names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    /// It counts for the crate's own tests, and no crate above it can reach that.
    pub is_only_in_tests: bool,
}

pub fn dependencies_of(manifest: &str) -> Vec<Dependency> {
    let mut found: IndexMap<String, bool> = IndexMap::new();
    let mut is_for_tests = false;
    for line in manifest.lines() {
        if line.starts_with('[') {
            is_for_tests = FOR_TESTS.is_match(line);
        }
        if let Some(name) = OURS.captures(line) {
            *found.entry(name[1].to_owned()).or_insert(true) &= is_for_tests;
        }
    }
    let dependency = |(name, is_only_in_tests)| Dependency {
        name,
        is_only_in_tests,
    };
    found.into_iter().map(dependency).collect()
}

/// What is in a folder, and whether each is a folder too. Sorted, so that every system gives the same order.
fn entries(folder: &Path) -> Result<Vec<(String, bool)>, ToolError> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(of_file(folder))? {
        let entry = entry.map_err(of_file(folder))?;
        let kind = entry.file_type().map_err(of_file(folder))?;
        found.push((
            entry.file_name().to_string_lossy().into_owned(),
            kind.is_dir(),
        ));
    }
    found.sort_by_cached_key(|(name, _)| name.to_ascii_uppercase());
    Ok(found)
}

/// The folder of every crate below this one, as `crates/main/pty/host`. No crate lies inside another, and `crates`
/// itself is none, whatever lies in it.
fn crate_folders(root: &Path, below: &str, found: &mut Vec<String>) -> Result<(), ToolError> {
    let inside = entries(&root.join(below))?;
    if below != ALL && inside.iter().any(|(name, _)| name == "Cargo.toml") {
        found.push(below.to_owned());
        return Ok(());
    }
    for (name, _) in inside.iter().filter(|(_, is_folder)| *is_folder) {
        crate_folders(root, &format!("{below}/{name}"), found)?;
    }
    Ok(())
}

/// The Rust files of a folder: its own, then those of the folders in it.
fn rust_files(root: &Path, folder: String, found: &mut Vec<RustFile>) -> Result<(), ToolError> {
    let mut folders = vec![folder];
    while !folders.is_empty() {
        let mut below = Vec::new();
        for folder in folders {
            for (name, is_folder) in entries(&root.join(&folder))? {
                let path = format!("{folder}/{name}");
                if is_folder {
                    below.push(path);
                } else if name.ends_with(".rs") {
                    let text = read(root, &path)?;
                    found.push(RustFile { path, text });
                }
            }
        }
        folders = below;
    }
    Ok(())
}

fn read(root: &Path, file: &str) -> Result<String, ToolError> {
    let path = root.join(file);
    let content = std::fs::read(&path).map_err(of_file(&path))?;
    Ok(String::from_utf8_lossy(&content).into_owned())
}

fn read_crate(root: &Path, folder: &str) -> Result<RustCrate, ToolError> {
    let manifest = read(root, &format!("{folder}/Cargo.toml"))?;
    let name = NAME
        .captures(&manifest)
        .map_or_else(|| folder.to_owned(), |name| name[1].to_owned());
    let mut files = Vec::new();
    for part in ["src", "tests", "benches", "examples"] {
        let part = format!("{folder}/{part}");
        if root.join(&part).is_dir() {
            rust_files(root, part, &mut files)?;
        }
    }
    Ok(RustCrate {
        name,
        depends_on: dependencies_of(&manifest),
        manifest,
        files,
    })
}

/// Every crate below `crates/` of this checkout.
pub fn read_crates(root: &Path) -> Result<Vec<RustCrate>, ToolError> {
    let mut folders = Vec::new();
    crate_folders(root, ALL, &mut folders)?;
    let parts = at_once(&folders, |part| {
        let read = part.iter().map(|folder| read_crate(root, folder));
        read.collect::<Result<Vec<_>, ToolError>>()
    });
    let parts: Vec<Vec<RustCrate>> = parts.into_iter().collect::<Result<_, _>>()?;
    Ok(parts.into_iter().flatten().collect())
}
