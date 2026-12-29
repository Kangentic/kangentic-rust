//! The license texts of what others wrote. Two files are written from the lists here.
//!
//! The one of a package has the crates that Cargo links into the window, the page, the artifact viewer and the hook
//! program, the npm packages whose code or data was ported, and the libraries shipped as they are.
//! `THIRD_PARTY_NOTICES` is for the repo: it has the ported parts, marks, fonts and recordings, and none of the
//! libraries that Cargo and npm fetch.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

use crate::checkout;
use crate::error::{ToolError, of_file, of_json};
use crate::patterns::pattern;
use lists::{
    IN_SOURCE, PORTED, PORTED_WITHOUT_PACKAGE, Part, REPO_ONLY, SHIPPED, TEXTS_ARE_OF, Texts,
};

pub mod lists;

const PAGE: &str = "wasm32-unknown-unknown";
pub const REPO_FILE: &str = "THIRD_PARTY_NOTICES";

/// The programs in a package that run on the computer that builds, and those of the page.
const PROGRAMS: [&str; 2] = ["kangentic-app", "kangentic-agent-core"];
const PAGES: [&str; 2] = ["kangentic-app", "kangentic-artifact-viewer"];

const OF_A_PACKAGE: &str = "This program holds code, data and libraries of others. Each part names them, and then their license.";
const OF_THE_REPO: &str = "\
This repository holds code, data, marks and fonts of others. Each part names them and where they are, and then
their license. Libraries that cargo and npm fetch are not in it.

Written by `cargo tools notices --repo`. Do not edit.";

/// Folders of a crate that are in no program. `src` is none of them: some keep the license of a copied part there.
const SKIPPED: [&str; 8] = [
    "tests", "test", "benches", "examples", "docs", "doc", ".github", "target",
];

/// A text, and what has it.
pub struct Entry {
    pub name: String,
    pub text: String,
}

struct Names {
    is_text: Regex,
    is_source: Regex,
    is_folder: Regex,
}

fn sorted(folder: &Path) -> Result<Vec<PathBuf>, ToolError> {
    let entries = fs::read_dir(folder).map_err(of_file(folder))?;
    let paths = entries
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>();
    let mut paths = paths.map_err(of_file(folder))?;
    paths.sort();
    Ok(paths)
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn collect(
    names: &Names,
    folder: &Path,
    depth: u8,
    texts: &mut Vec<PathBuf>,
) -> Result<(), ToolError> {
    let entries = sorted(folder)?;
    let is_text = |name: &str| names.is_text.is_match(name) && !names.is_source.is_match(name);
    texts.extend(
        entries
            .iter()
            .filter(|path| path.is_file() && is_text(&name_of(path)))
            .cloned(),
    );
    // Some keep them all in `LICENSES/`, under the names of the licenses.
    for path in entries.iter().filter(|path| path.is_dir()) {
        let name = name_of(path);
        if names.is_folder.is_match(&name) {
            let inside = sorted(path)?.into_iter();
            texts.extend(
                inside.filter(|one| one.is_file() && !names.is_source.is_match(&name_of(one))),
            );
        } else if depth > 0 && !SKIPPED.contains(&name.to_lowercase().as_str()) {
            collect(names, path, depth - 1, texts)?;
        }
    }
    Ok(())
}

/// The license files of a crate or a package. With a `depth` those of the C code inside it too.
pub fn texts_of(folder: &Path, depth: u8) -> Result<Vec<PathBuf>, ToolError> {
    let names = Names {
        is_text: pattern(
            r"(?i)^(licen[cs]e|copying|notice|third-?party-?notices?|unlicense|copyright)([-._].*)?$",
        ),
        is_source: pattern(r"(?i)\.(rs|c|h|py|html)$"),
        is_folder: pattern(r"(?i)^licenses?$"),
    };
    let mut texts = Vec::new();
    collect(&names, folder, depth, &mut texts)?;
    Ok(texts)
}

/// Every package a program links, itself included. What only builds or tests it is not in the program.
pub fn linked<'m>(metadata: &'m Value, program: &str) -> Result<Vec<&'m Value>, ToolError> {
    let list = |value: &'m Value| value.as_array().map_or(&[][..], Vec::as_slice);
    let packages = list(&metadata["packages"]);
    let nodes: HashMap<&str, &Value> = list(&metadata["resolve"]["nodes"])
        .iter()
        .filter_map(|node| Some((node["id"].as_str()?, node)))
        .collect();
    let is_program = |package: &&Value| package["name"] == program && package["source"].is_null();
    let mut waiting: Vec<&str> = packages
        .iter()
        .filter(is_program)
        .filter_map(|package| package["id"].as_str())
        .collect();
    let unknown = |what: &str| ToolError::Refused(format!("Cargo knows no package {what}"));
    if waiting.is_empty() {
        return Err(unknown(program));
    }
    let mut found: HashSet<&str> = waiting.iter().copied().collect();
    while let Some(id) = waiting.pop() {
        let node = nodes.get(id).ok_or_else(|| unknown(id))?;
        for dependency in list(&node["deps"]) {
            let is_linked = list(&dependency["dep_kinds"])
                .iter()
                .any(|kind| kind["kind"].is_null());
            if let Some(id) = dependency["pkg"].as_str().filter(|_| is_linked)
                && found.insert(id)
            {
                waiting.push(id);
            }
        }
    }
    Ok(packages
        .iter()
        .filter(|package| package["id"].as_str().is_some_and(|id| found.contains(id)))
        .collect())
}

/// A worktree has no `node_modules` of its own, and stands inside the checkout that has.
fn npm_folder(checkout: &Path, name: &str) -> Result<PathBuf, ToolError> {
    let mut places = checkout
        .ancestors()
        .map(|above| above.join("node_modules").join(name));
    places
        .find(|folder| folder.join("package.json").exists())
        .ok_or_else(|| {
            ToolError::Refused(format!(
                "node_modules/{name} is missing. Run npm install in the main checkout."
            ))
        })
}

fn package_json(folder: &Path) -> Result<Value, ToolError> {
    let path = folder.join("package.json");
    let text = fs::read(&path).map_err(of_file(&path))?;
    serde_json::from_slice(&text).map_err(of_json(&path))
}

fn read(path: &Path) -> Result<String, ToolError> {
    let bytes = fs::read(path).map_err(of_file(path))?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    Ok(text
        .trim_matches(|one: char| one.is_whitespace() || one == '\u{feff}')
        .to_owned())
}

/// One part for each text, headed by all that have it.
pub fn document(entries: &[Entry], about: &str) -> String {
    let mut places = HashMap::new();
    let mut parts: Vec<(&str, Vec<&str>)> = Vec::new();
    for Entry { name, text } in entries {
        let place = *places.entry(text.as_str()).or_insert(parts.len());
        if place == parts.len() {
            parts.push((text, Vec::new()));
        }
        if !parts[place].1.contains(&name.as_str()) {
            parts[place].1.push(name);
        }
    }
    let (above, below) = ("=".repeat(80), "-".repeat(80));
    let parts: Vec<String> = parts
        .iter()
        .map(|(text, names)| format!("{above}\n{}\n{below}\n{text}\n", names.join("\n")))
        .collect();
    format!("{about}\n\n{}", parts.join("\n"))
}

/// Gives a part its name from what it is and where it is.
type Headed = fn(&str, &[&str]) -> String;

fn part_entries(checkout: &Path, part: &Part, headed: Headed) -> Result<Vec<Entry>, ToolError> {
    let texts = match part.texts {
        Texts::Said(text) => vec![text.to_owned()],
        Texts::Files(files) => files
            .iter()
            .map(|file| read(&checkout.join(file)))
            .collect::<Result<_, _>>()?,
        Texts::Npm(name) => {
            let files = texts_of(&npm_folder(checkout, name)?, 0)?;
            files
                .iter()
                .map(|file| read(file))
                .collect::<Result<_, _>>()?
        }
    };
    let entry = |text| Entry {
        name: headed(part.name, part.at),
        text,
    };
    Ok(texts.into_iter().map(entry).collect())
}

/// The texts of the ported parts.
fn ported_entries(checkout: &Path, headed: Headed) -> Result<Vec<Entry>, ToolError> {
    let mut entries = Vec::new();
    for (name, at) in PORTED {
        let folder = npm_folder(checkout, name)?;
        let about = package_json(&folder)?;
        let said = |key: &str| about[key].as_str().unwrap_or("undefined").to_owned();
        let texts = texts_of(&folder, 0)?;
        if texts.is_empty() {
            return Err(ToolError::Refused(format!("{name} has no license file")));
        }
        for text in texts {
            let name = headed(
                &format!("{name} {} ({})", said("version"), said("license")),
                at,
            );
            entries.push(Entry {
                name,
                text: read(&text)?,
            });
        }
    }
    for part in PORTED_WITHOUT_PACKAGE.iter().chain(IN_SOURCE) {
        entries.extend(part_entries(checkout, part, headed)?);
    }
    Ok(entries)
}

/// `THIRD_PARTY_NOTICES`, the same on every system.
pub fn of_the_repo(checkout: &Path) -> Result<String, ToolError> {
    let headed: Headed = |name, at| {
        let places = at.iter().map(|place| format!("\n    {place}"));
        places.fold(name.to_owned(), |text, place| text + &place)
    };
    let mut entries = ported_entries(checkout, headed)?;
    for part in REPO_ONLY {
        entries.extend(part_entries(checkout, part, headed)?);
    }
    Ok(document(&entries, OF_THE_REPO))
}

/// The texts of one crate from outside, and whether it has some. One without a file gets a sentence, and the text
/// itself is there through others that have the same license.
pub fn crate_entries(package: &Value) -> Result<(Vec<Entry>, bool), ToolError> {
    let said = |key: &str| package[key].as_str().unwrap_or_default();
    let name = format!("{} {} ({})", said("name"), said("version"), said("license"));
    let folder = Path::new(said("manifest_path"))
        .parent()
        .unwrap_or(Path::new(""));
    let texts = texts_of(folder, 3)?;
    if texts.is_empty() {
        let authors = package["authors"].as_array().map_or(&[][..], Vec::as_slice);
        let authors: Vec<&str> = authors.iter().filter_map(Value::as_str).collect();
        let by = if authors.is_empty() {
            "its authors".to_owned()
        } else {
            authors.join(", ")
        };
        let text = format!(
            "By {by}. {}\nThe package has no license file. It is under {}.",
            said("repository"),
            said("license")
        );
        return Ok((vec![Entry { name, text }], false));
    }
    let entry = |path: &PathBuf| {
        Ok(Entry {
            name: name.clone(),
            text: read(path)?,
        })
    };
    Ok((
        texts.iter().map(entry).collect::<Result<_, ToolError>>()?,
        true,
    ))
}

/// What is wrong with the notices of the repo.
pub fn check(checkout: &Path) -> Result<(), ToolError> {
    let refused = |text| Err(ToolError::Refused(text));
    let parts = PORTED_WITHOUT_PACKAGE
        .iter()
        .chain(IN_SOURCE)
        .chain(REPO_ONLY)
        .map(|part| part.at);
    let places = PORTED.iter().map(|(_, at)| *at).chain(parts).flatten();
    let gone: Vec<&str> = places
        .copied()
        .filter(|place| !checkout.join(place).exists())
        .collect();
    if !gone.is_empty() {
        return refused(format!(
            "crates/port-tools/repo-tools/src/notices/lists.rs names what is not there: {}",
            gone.join(", ")
        ));
    }
    // A new cut of a font can lose the line.
    for path in sorted(&checkout.join("demo/fonts"))? {
        if name_of(&path).starts_with("LICENSE-") && !read(&path)?.starts_with("Copyright ") {
            return refused(format!(
                "{} does not begin with its copyright line",
                path.display()
            ));
        }
    }
    let path = checkout.join(REPO_FILE);
    let kept = fs::read(&path).map_err(of_file(&path))?;
    if String::from_utf8_lossy(&kept).replace("\r\n", "\n") != of_the_repo(checkout)? {
        return refused(format!(
            "{REPO_FILE} is out of date. Run: cargo tools notices --repo"
        ));
    }
    Ok(())
}

fn of_a_package(checkout: &Path) -> Result<(String, String), ToolError> {
    let version = checkout::output(checkout, "rustc", &["-vV"])?;
    let version = String::from_utf8_lossy(&version);
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap_or_default();
    let ask = |target| checkout::metadata(checkout, &["--filter-platform", target]);
    let (here, page) = (ask(host)?, ask(PAGE)?);
    let mut crates = Vec::new();
    let mut seen = HashSet::new();
    let programs = PROGRAMS.iter().map(|program| linked(&here, program));
    let pages = PAGES.iter().map(|program| linked(&page, program));
    for packages in programs.chain(pages) {
        for package in packages? {
            if package["source"].is_string() && seen.insert(package["id"].as_str()) {
                crates.push(package);
            }
        }
    }
    crates.sort_by_key(|package| package["name"].as_str());
    let (mut entries, mut without) = (Vec::new(), Vec::new());
    for package in &crates {
        let (texts, has_some) = crate_entries(package)?;
        without.extend(
            texts
                .first()
                .filter(|_| !has_some)
                .map(|one| one.name.clone()),
        );
        entries.extend(texts);
    }
    let about = format!(
        "wrote the notices of {} crates. {} of them have no license file: {}",
        crates.len(),
        without.len(),
        without.join(", ")
    );
    entries.extend(ported_entries(checkout, |name, _| name.to_owned())?);
    for (name, version) in TEXTS_ARE_OF {
        let about = package_json(&npm_folder(checkout, name)?)?;
        let shipped = about["version"].as_str().unwrap_or_default();
        if shipped != *version {
            return Err(ToolError::Refused(format!(
                "{name} is {shipped}, and crates/app/installer/notices has the texts of {version}"
            )));
        }
    }
    for shipped in SHIPPED
        .iter()
        .filter(|one| cfg!(windows) || !one.only_on_windows)
    {
        for file in shipped.files {
            entries.push(Entry {
                name: shipped.name.to_owned(),
                text: read(&checkout.join(file))?,
            });
        }
    }
    Ok((document(&entries, OF_A_PACKAGE), about))
}

/// Writes the texts of the repo to its own file, or those of a package to `file`.
pub fn run(file: Option<&str>) -> Result<(), ToolError> {
    let checkout = checkout::root()?;
    let Some(file) = file else {
        let path = checkout.join(REPO_FILE);
        return fs::write(&path, of_the_repo(&checkout)?).map_err(of_file(&path));
    };
    let path = Path::new(file);
    let (text, about) = of_a_package(&checkout)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(of_file(folder))?;
    }
    fs::write(path, text).map_err(of_file(path))?;
    println!("notices: {about}");
    Ok(())
}
