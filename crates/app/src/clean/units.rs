//! Which of the things that Cargo compiled are of no use any more, read from Cargo's own notes in `.fingerprint`.
//!
//! Cargo keeps a crate under a name that depends on how it was built, and never deletes one. One is of no use when Cargo
//! would compile it again before it takes it, or when it never asks for that name again:
//!
//! - One of its sources is newer than it, or gone.
//! - A thing below it was built again, is gone, or is itself of no use.
//! - The newest one of the same kind was built with other dependencies, so a `Cargo.toml` or the lock file has changed.
//!
//! So taking these away makes no build longer, but for one case: when such a change is taken back, Cargo uses the older one
//! again and notes that nowhere, so it goes and the next build compiles it once more. Where the notes leave a doubt, a thing
//! stays. That holds for all of them once Cargo writes its notes in another way.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

/// The part of a note that is read. A field that is missing makes the whole note unreadable.
#[derive(Deserialize)]
struct Note {
    rustc: u64,
    features: String,
    target: u64,
    profile: u64,
    path: u64,
    /// The package, its name in the code, whether it is public, and the fingerprint it had.
    deps: Vec<(u64, String, bool, u64)>,
    rustflags: Vec<String>,
    config: u64,
    compile_kind: u64,
}

/// A file that the compiler wrote.
#[derive(Debug, Clone)]
struct Output {
    path: PathBuf,
    written: SystemTime,
}

/// One thing that Cargo compiled, or a build script that it ran.
struct Unit {
    /// The folder of its note, `<package>-<name>`.
    folder: PathBuf,
    /// What those that depend on it wrote down of it.
    fingerprint: String,
    /// The fingerprints of what it depends on.
    needs: Vec<String>,
    /// The packages it depends on.
    packages: Vec<(u64, String)>,
    /// Equal for two that differ in nothing but their dependencies. `None` for a run of a build script, whose note does not
    /// say which version of a package it is.
    kind: Option<String>,
    built: Option<SystemTime>,
    has_new_source: bool,
    outputs: Vec<Output>,
}

impl Unit {
    fn newest(&self) -> Option<SystemTime> {
        self.outputs.iter().map(|output| output.written).max()
    }

    /// When it was there for others. They wait for its metadata alone, and the rest can come after they have begun.
    fn there_since(&self) -> Option<SystemTime> {
        let metadata = |output: &&Output| output.path.extension().is_some_and(|end| end == "rmeta");
        let of_metadata = self
            .outputs
            .iter()
            .filter(metadata)
            .map(|output| output.written);
        of_metadata
            .min()
            .or_else(|| self.outputs.iter().map(|output| output.written).min())
    }
}

/// What may go, for one thing that Cargo compiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Useless {
    /// The files, then the folder of the build script. The note goes last, so Cargo never believes in files that are gone.
    pub paths: Vec<PathBuf>,
    pub note: PathBuf,
    pub built: Option<SystemTime>,
}

/// Finds them in the folders of all profiles that lie in one `target`. They are looked at together, because the page is
/// built with tools from the folder of another profile.
pub fn useless(checkout: &Path, profiles: &[PathBuf]) -> Vec<Useless> {
    let mut times = Times::default();
    let mut all = Units::default();
    for profile in profiles {
        all.read(profile, checkout, &mut times);
    }
    let gone = all.of_no_use();
    let mut by_note: HashMap<&Path, Vec<usize>> = HashMap::new();
    for (index, unit) in all.units.iter().enumerate() {
        by_note.entry(&unit.folder).or_default().push(index);
    }
    let mut found: Vec<Useless> = by_note
        .into_iter()
        // A folder with a note that nobody could read stays.
        .filter(|(note, units)| {
            !all.unread.contains(*note) && units.iter().all(|unit| gone.contains(unit))
        })
        .map(|(note, units)| {
            let files = units.iter().flat_map(|&unit| &all.units[unit].outputs);
            let mut paths: Vec<PathBuf> = files.map(|output| output.path.clone()).collect();
            paths.extend(build_folder(note));
            // The list of the sources goes after the rest. When one of these stays, the next `clean` still needs it.
            paths
                .sort_by_key(|path| (path.extension().is_some_and(|end| end == "d"), path.clone()));
            paths.dedup();
            Useless {
                paths,
                note: note.to_owned(),
                built: units.iter().filter_map(|&unit| all.units[unit].built).max(),
            }
        })
        .collect();
    found.sort_by(|one, other| one.note.cmp(&other.note));
    found
}

/// Where a build script and what it made lie, beside `.fingerprint`.
fn build_folder(note: &Path) -> Option<PathBuf> {
    let folder = note
        .parent()?
        .with_file_name("build")
        .join(note.file_name()?);
    folder.is_dir().then_some(folder)
}

/// Asks for the time of each source once.
#[derive(Default)]
struct Times(HashMap<PathBuf, Option<SystemTime>>);

impl Times {
    fn of(&mut self, file: PathBuf) -> Option<SystemTime> {
        *self.0.entry(file).or_insert_with_key(|file| written(file))
    }
}

fn written(file: &Path) -> Option<SystemTime> {
    fs::metadata(file).and_then(|about| about.modified()).ok()
}

#[derive(Default)]
struct Units {
    units: Vec<Unit>,
    /// The folders of the notes that could not be read. What depends on one of these does not know that.
    unread: HashSet<PathBuf>,
}

impl Units {
    fn read(&mut self, profile: &Path, checkout: &Path, times: &mut Times) {
        let mut files = outputs(profile);
        for folder in entries(&profile.join(".fingerprint")) {
            let Some(name) = name_of(&folder).and_then(|name| mark_of(&name).map(str::to_owned))
            else {
                continue;
            };
            let outputs = files.remove(&name).unwrap_or_default();
            let notes = entries(&folder);
            let notes = notes
                .iter()
                .filter(|file| file.extension().is_some_and(|end| end == "json"));
            for note in notes {
                match read_note(&folder, note, &outputs, checkout, times) {
                    Some(unit) => self.units.push(unit),
                    None => {
                        self.unread.insert(folder.clone());
                    }
                }
            }
        }
    }

    fn of_no_use(&self) -> HashSet<usize> {
        let mut gone: HashSet<usize> = (0..self.units.len())
            .filter(|&index| self.units[index].has_new_source)
            .collect();
        gone.extend(self.of_other_packages());
        let mut by_fingerprint: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, unit) in self.units.iter().enumerate() {
            by_fingerprint
                .entry(&unit.fingerprint)
                .or_default()
                .push(index);
        }
        // Each pass finds what stands on what the last one found.
        loop {
            let more: Vec<usize> = (0..self.units.len())
                .filter(|index| !gone.contains(index))
                .filter(|&index| self.stands_on_nothing(&self.units[index], &by_fingerprint, &gone))
                .collect();
            if more.is_empty() {
                return gone;
            }
            gone.extend(more);
        }
    }

    /// Those for which the newest of the same kind has other packages below it.
    fn of_other_packages(&self) -> Vec<usize> {
        let mut kinds: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, unit) in self.units.iter().enumerate() {
            if let Some(kind) = &unit.kind {
                kinds.entry(kind).or_default().push(index);
            }
        }
        let older = kinds.into_values().flat_map(|same| {
            let newest = same
                .iter()
                .copied()
                .max_by_key(|&index| self.units[index].built);
            same.into_iter().filter(move |&index| {
                newest
                    .is_some_and(|newest| self.units[index].packages != self.units[newest].packages)
            })
        });
        older.collect()
    }

    fn stands_on_nothing(
        &self,
        unit: &Unit,
        by_fingerprint: &HashMap<&str, Vec<usize>>,
        gone: &HashSet<usize>,
    ) -> bool {
        let is_newer = |below: &Unit| match (below.there_since(), unit.newest()) {
            (Some(there), Some(built)) => there > built,
            _ => false,
        };
        unit.needs
            .iter()
            .any(|needed| match by_fingerprint.get(needed.as_str()) {
                Some(candidates) => candidates
                    .iter()
                    .all(|index| gone.contains(index) || is_newer(&self.units[*index])),
                None => self.unread.is_empty(),
            })
    }
}

fn read_note(
    folder: &Path,
    note: &Path,
    outputs: &[Output],
    checkout: &Path,
    times: &mut Times,
) -> Option<Unit> {
    let name = note.file_stem()?.to_str()?;
    let fingerprint = fs::read_to_string(folder.join(name))
        .ok()?
        .trim()
        .to_owned();
    // Cargo empties it before it compiles, and fills it afterwards.
    if fingerprint.len() != 16 {
        return None;
    }
    let read: Note = serde_json::from_slice(&fs::read(note).ok()?).ok()?;
    let package = name_of(folder)?;
    let package = package.strip_suffix(mark_of(&package)?)?;
    let kind = format!(
        "{} {package} {name} {} {} {} {} {} {} {:?} {}",
        folder.parent()?.display(),
        read.rustc,
        read.target,
        read.profile,
        read.path,
        read.config,
        read.compile_kind,
        read.rustflags,
        read.features,
    );
    let mut packages: Vec<(u64, String)> =
        read.deps.iter().map(|dep| (dep.0, dep.1.clone())).collect();
    packages.sort();
    // What it was compiled from was as old as this file, or older.
    let looked = written(&folder.join(format!("dep-{name}")));
    let sources = outputs
        .iter()
        .find(|output| output.path.extension().is_some_and(|end| end == "d"));
    let has_new_source = match (
        looked,
        sources.and_then(|output| fs::read_to_string(&output.path).ok()),
    ) {
        (Some(looked), Some(list)) => own_sources(&list).into_iter().any(|source| {
            times
                .of(checkout.join(source))
                .is_none_or(|time| time > looked)
        }),
        _ => false,
    };
    Some(Unit {
        folder: folder.to_owned(),
        fingerprint,
        needs: read.deps.iter().map(|dep| as_written(dep.3)).collect(),
        packages,
        kind: (!name.starts_with("run-build-script")).then_some(kind),
        built: written(&folder.join("invoked.timestamp")),
        has_new_source,
        outputs: outputs.to_vec(),
    })
}

/// A fingerprint as Cargo writes it in a file of its own.
fn as_written(fingerprint: u64) -> String {
    fingerprint
        .to_le_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The sources inside the checkout, from the list that the compiler writes for `make`. They are the ones that are
/// named from there. Those of a library have a whole path, and never change.
fn own_sources(list: &str) -> Vec<String> {
    let sources = list.lines().filter_map(|line| line.strip_suffix(':'));
    sources
        .map(|source| source.replace("\\ ", " "))
        .filter(|source| {
            !source.is_empty() && !source.starts_with('#') && !Path::new(source).is_absolute()
        })
        .collect()
}

/// The files of the compiler, by the mark in their names.
fn outputs(profile: &Path) -> HashMap<String, Vec<Output>> {
    let mut found: HashMap<String, Vec<Output>> = HashMap::new();
    for path in ["deps", "examples"]
        .iter()
        .flat_map(|part| entries(&profile.join(part)))
    {
        let Some(name) = name_of(&path) else { continue };
        let stem = name.split_once('.').map_or(name.as_str(), |(stem, _)| stem);
        let (Some(mark), Ok(about)) = (mark_of(stem), fs::symlink_metadata(&path)) else {
            continue;
        };
        if let (true, Ok(written)) = (about.is_file(), about.modified()) {
            found
                .entry(mark.to_owned())
                .or_default()
                .push(Output { path, written });
        }
    }
    found
}

/// The 16 digits behind the last hyphen, which tell two ways to build a crate apart.
fn mark_of(name: &str) -> Option<&str> {
    let (_, mark) = name.rsplit_once('-')?;
    let is_mark = mark.len() == 16 && mark.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_mark.then_some(mark)
}

fn name_of(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_str()?.to_owned())
}

/// What is in a folder. Nothing, when it cannot be read, or is a link: that can lead anywhere, and what is found is deleted.
pub fn entries(folder: &Path) -> Vec<PathBuf> {
    if folder.is_symlink() {
        return Vec::new();
    }
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}
