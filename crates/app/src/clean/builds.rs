//! The build folders of one checkout: what is of no use there, and taking it away while no build can start.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::units::{entries, useless};
use super::{Freed, is_older};

/// Something else may still have an eye on what is younger: a person, or a test that runs from it.
const SETTLED: Duration = Duration::from_secs(40 * 60);
/// So long the caches of a crate that somebody works on stay without a build. Most older ones belong to an earlier
/// `Cargo.toml`, and no build finds them again. One that is missed makes one build about ten seconds longer.
const RESTED: Duration = Duration::from_secs(4 * 60 * 60);
/// `target/debug`, `target/<system>/debug` and `target/<name>/<system>/debug`.
const DEEPEST: usize = 3;

/// The profile folders below a `target`, each with the lock that Cargo takes for a build in it.
pub struct Locked {
    profiles: Vec<PathBuf>,
    /// Held for as long as this lives. A build that starts now waits, and says so.
    _locks: Vec<File>,
}

impl Locked {
    /// `None` when a build has one of them. All or nothing, because one profile takes tools from another.
    pub fn all(target: &Path) -> io::Result<Option<Self>> {
        let mut profiles = Vec::new();
        find_profiles(target, DEEPEST, &mut profiles);
        let mut locks = Vec::new();
        for profile in &profiles {
            let lock = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(profile.join(".cargo-lock"))?;
            match lock.try_lock() {
                Ok(()) => locks.push(lock),
                Err(fs::TryLockError::WouldBlock) => return Ok(None),
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
        }
        Ok(Some(Self {
            profiles,
            _locks: locks,
        }))
    }

    /// The old copies, and how much they take. With `takes` they go.
    pub fn copies(&self, checkout: &Path, now: SystemTime, takes: bool) -> Freed {
        let mut freed = Freed::default();
        for unit in useless(checkout, &self.profiles) {
            if !unit.built.is_some_and(|built| is_older(built, now, SETTLED)) {
                continue;
            }
            let sizes = unit.paths.iter().map(|path| size_of(path));
            let size: u64 = sizes.sum();
            // The note stays when a file does, and then Cargo sees what is missing.
            if !takes || (unit.paths.iter().all(|path| take(path)) && take(&unit.note)) {
                freed.add(size);
            }
        }
        freed
    }

    /// The caches for quick rebuilds, except those of the crates that somebody works on here. `None` for them means that
    /// nobody knows which those are.
    pub fn caches(&self, worked_on: Option<&BTreeSet<String>>, now: SystemTime, takes: bool) -> Freed {
        let mut freed = Freed::default();
        for cache in self
            .profiles
            .iter()
            .flat_map(|profile| entries(&profile.join("incremental")))
        {
            let rest = if may_be_worked_on(&cache, worked_on) {
                RESTED
            } else {
                Duration::ZERO
            };
            let written = fs::metadata(&cache).and_then(|about| about.modified());
            if !written.is_ok_and(|written| is_older(written, now, rest)) {
                continue;
            }
            let size = size_of(&cache);
            if !takes || take(&cache) {
                freed.add(size);
            }
        }
        freed
    }
}

/// A folder is named after the crate and a mark. The one of a test has the name of the test's file, and nobody can tell
/// whose it is.
fn may_be_worked_on(cache: &Path, worked_on: Option<&BTreeSet<String>>) -> bool {
    let name = cache.file_name().unwrap_or_default().to_string_lossy();
    let name = name.rsplit_once('-').map_or(&*name, |(name, _)| name);
    worked_on.is_none_or(|crates| !name.starts_with("kangentic_") || crates.contains(name))
}

fn find_profiles(folder: &Path, deeper: usize, found: &mut Vec<PathBuf>) {
    for entry in entries(folder) {
        // A link can lead anywhere, so none is followed.
        let is_folder = entry.symlink_metadata().is_ok_and(|about| about.is_dir());
        if !is_folder {
            continue;
        }
        if entry.join(".fingerprint").is_dir() {
            found.push(entry);
        } else if deeper > 1 {
            find_profiles(&entry, deeper - 1, found);
        }
    }
}

/// What a file or a folder takes. A file that has a second name counts in full.
pub fn size_of(path: &Path) -> u64 {
    match path.symlink_metadata() {
        Ok(about) if about.is_dir() => entries(path).iter().map(|entry| size_of(entry)).sum(),
        Ok(about) => about.len(),
        Err(_) => 0,
    }
}

/// Whether it is gone. A program that runs stays on Windows.
pub fn take(path: &Path) -> bool {
    let taken = match path.symlink_metadata() {
        Ok(about) if about.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match taken {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}
