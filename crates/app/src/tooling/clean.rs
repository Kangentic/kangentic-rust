//! `clean`: gives back the disk that builds take, in all worktrees of this project at once.
//!
//! Cargo never deletes anything. One worktree reached 113 GB in six hours, and most of it was of no use to any build:
//! copies of a crate that Cargo would compile again anyway (`units.rs`), and caches for quick rebuilds of crates that nobody
//! edits. The app adds a copy of itself for each data folder (`copies.rs`).
//!
//! With `--here` it does only the checkout it was built in, and that one's data folder.
//!
//! It never waits and ends nothing. A worktree in which something builds, tests or shows live updates is left as it is,
//! and the next `clean` gets it. While it works on a worktree, a build that starts there waits for it.

mod builds;
mod copies;
mod running;
mod units;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use self::builds::Locked;
use self::running::RunsNow;
use crate::error::AppError;
use crate::place::Place;
use crate::tooling::live::plain;
use crate::tooling::preview::turn_to_start_if_free;

/// How much went, or would go.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Freed {
    things: usize,
    bytes: u64,
}

impl Freed {
    fn add(&mut self, bytes: u64) {
        self.things += 1;
        self.bytes += bytes;
    }

    fn and(self, other: Self) -> Self {
        Self {
            things: self.things + other.things,
            bytes: self.bytes + other.bytes,
        }
    }
}

/// Whether so much time has passed since then. A time in the future counts as now.
fn is_older(then: SystemTime, now: SystemTime, age: Duration) -> bool {
    now.duration_since(then).unwrap_or_default() >= age
}

pub fn run(dry_run: bool, only_here: bool) -> Result<ExitCode, AppError> {
    let place = Place::of_checkout()?;
    let here = place.checkout()?;
    let mut checkouts = Checkouts::of(here)?;
    if only_here {
        checkouts.folders = vec![here.to_owned()];
    }
    let takes = !dry_run;
    let mut all = Freed::default();
    for checkout in &checkouts.folders {
        println!("{}", checkout.display());
        match clean(checkout, &checkouts.main, RunsNow::now, takes) {
            Ok(Cleaned::Took { copies, caches }) => {
                println!("  old copies of crates: {}", shown(copies));
                println!("  caches of crates nobody works on: {}", shown(caches));
                all = all.and(copies).and(caches);
            }
            Ok(Cleaned::NothingThere) => println!("  no builds"),
            Ok(Cleaned::InUse(who)) => println!("  left as it is, because {who}"),
            Err(error) => println!("  left as it is: {error}"),
        }
    }
    let (running, now) = (RunsNow::now(), SystemTime::now());
    if only_here {
        let freed = copies::in_data_folder(&place.data_dir, &running, now, takes);
        println!(
            "{}\n  copies of the app: {}",
            place.data_dir.display(),
            shown(freed)
        );
        all = all.and(freed);
        return Ok(ended(all, dry_run));
    }
    if let Some(port) = place.data_dir.parent() {
        // While one starts, the next `clean` does it.
        if takes && let Ok(Some(_no_preview_starts)) = turn_to_start_if_free() {
            copies::set_previews_aside(port, &RunsNow::now(), now);
        }
        let freed = copies::in_data_folders(port, &running, now, takes);
        println!(
            "{}\n  copies of the app, and data of ended previews: {}",
            port.display(),
            shown(freed)
        );
        all = all.and(freed);
    }
    let temp = std::env::temp_dir();
    let freed = copies::in_temp(&temp, &running, now, takes);
    println!("{}\n  copies of the app: {}", temp.display(), shown(freed));
    all = all.and(freed);
    Ok(ended(all, dry_run))
}

fn ended(all: Freed, dry_run: bool) -> ExitCode {
    let did = if dry_run {
        "Would give back"
    } else {
        "Gave back"
    };
    println!("{did} {} GB.", gigabytes(all.bytes));
    ExitCode::SUCCESS
}

fn shown(freed: Freed) -> String {
    format!("{} GB in {}", gigabytes(freed.bytes), freed.things)
}

/// With one digit, as a person reads it.
fn gigabytes(bytes: u64) -> String {
    let tenths = bytes / 100_000_000;
    format!("{}.{}", tenths / 10, tenths % 10)
}

enum Cleaned {
    Took { copies: Freed, caches: Freed },
    NothingThere,
    InUse(&'static str),
}

fn clean(
    checkout: &Path,
    main: &str,
    runs_now: impl Fn() -> RunsNow,
    takes: bool,
) -> Result<Cleaned, AppError> {
    let target = checkout.join("target");
    // A `target` that is a link belongs to another checkout, or lies where somebody put it on purpose.
    if !target.symlink_metadata().is_ok_and(|about| about.is_dir()) {
        return Ok(Cleaned::NothingThere);
    }
    let failed = AppError::io("cannot take the lock of the builds");
    let Some(locked) = Locked::all(&target).map_err(failed)? else {
        return Ok(Cleaned::InUse("a build runs there"));
    };
    // With the lock, because a test that began before it runs without one. Nothing can begin now.
    if let Some(who) = runs_now().uses(checkout) {
        return Ok(Cleaned::InUse(who));
    }
    let now = SystemTime::now();
    Ok(Cleaned::Took {
        copies: locked.copies(checkout, now, takes),
        caches: locked.caches(worked_on(checkout, main).as_ref(), now, takes),
    })
}

/// The worktrees of the project, the main one first.
struct Checkouts {
    folders: Vec<PathBuf>,
    /// The commit that the main one is on.
    main: String,
}

impl Checkouts {
    fn of(checkout: &Path) -> Result<Self, AppError> {
        let list = git(checkout, &["worktree", "list", "--porcelain"]);
        let list = list.ok_or(AppError::ToolFailed { program: "git" })?;
        Ok(Self::read(&list))
    }

    fn read(list: &str) -> Self {
        let words = |start: &'static str| {
            list.lines()
                .filter_map(move |line| line.strip_prefix(start))
        };
        Self {
            // Git writes `/` on Windows too.
            folders: words("worktree ")
                .map(|folder| Path::new(folder).components().collect())
                .collect(),
            main: words("HEAD ").next().unwrap_or("HEAD").to_owned(),
        }
    }
}

/// So long a crate counts as worked on after somebody saved a file of it.
const WORKED_ON: Duration = Duration::from_secs(24 * 60 * 60);

/// The crates with a file that differs from where the worktree left the main one, and that was saved lately. They have
/// their names in a build. `None` when Git does not say.
fn worked_on(checkout: &Path, main: &str) -> Option<BTreeSet<String>> {
    let changed = git(checkout, &["diff", "--name-only", "--merge-base", main])?;
    let new = git(
        checkout,
        &["ls-files", "--others", "--exclude-standard", "crates"],
    )?;
    let now = SystemTime::now();
    let was_saved_lately = |file: &&str| {
        let saved = fs::metadata(checkout.join(file)).and_then(|about| about.modified());
        saved.is_ok_and(|saved| !is_older(saved, now, WORKED_ON))
    };
    let files = changed.lines().chain(new.lines()).filter(was_saved_lately);
    let folders: BTreeSet<&str> = files
        .filter_map(|file| folder_of_crate(checkout, file))
        .collect();
    Some(
        folders
            .into_iter()
            .filter_map(|folder| name_of_crate(checkout, folder))
            .collect(),
    )
}

/// A task that joins crates changes the `Cargo.toml` of most, and works on few.
fn folder_of_crate<'a>(checkout: &Path, file: &'a str) -> Option<&'a str> {
    let (mut folder, mut name) = file.strip_prefix("crates/")?.rsplit_once('/')?;
    let is_manifest = name == "Cargo.toml";
    while !checkout
        .join("crates")
        .join(folder)
        .join("Cargo.toml")
        .is_file()
    {
        (folder, name) = folder.rsplit_once('/')?;
    }
    (!is_manifest || name != "Cargo.toml").then_some(folder)
}

fn name_of_crate(checkout: &Path, folder: &str) -> Option<String> {
    let manifest = checkout.join("crates").join(folder).join("Cargo.toml");
    let manifest = fs::read_to_string(manifest).ok()?;
    // The name of the package stands before every other one.
    let name = manifest
        .lines()
        .find_map(|line| line.strip_prefix("name = \""))?;
    Some(name.split('"').next()?.replace('-', "_"))
}

fn git(checkout: &Path, arguments: &[&str]) -> Option<String> {
    let answer = plain(Path::new("git"), checkout)
        .args(arguments)
        .output()
        .ok()?;
    answer
        .status
        .success()
        .then(|| String::from_utf8_lossy(&answer.stdout).into_owned())
}

#[cfg(test)]
mod tests;
