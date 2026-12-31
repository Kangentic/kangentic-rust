//! The data folder of a preview: made anew at its start, and gone after its end.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use kangentic_core::plain_path;
use kangentic_core_link::start_detached;
use kangentic_run_guard::RunGuard;
use serde_json::{Value, json};

use crate::place::{DATA_DIR, PREVIEW_ENDING};
use crate::tooling::live::plain;

/// Follows the name of the data folder in what is on its way out.
pub const TRASH: &str = ".trash-";
/// The browser lets go of its files a moment after the window is gone.
const LET_GO: Duration = Duration::from_secs(5);
const TRY_AGAIN: Duration = Duration::from_millis(200);

/// The word that starts the program that deletes it.
pub const SWEEPER: &str = "preview-sweep";
/// By it the app of a task knows which programs are that task's.
pub const TASK_TAG: &str = "KANGENTIC_TASK_ID";

/// Where the original puts the projects of a preview, below the folder of the test projects.
pub const PROJECTS: &str = "preview-projects";
/// The two that `kangentic_devtools::preview::clones` finds and fills.
const CLONES: [&str; 2] = ["project-1", "project-2"];

/// As git takes it. It makes no folder by the long form in which Windows gives a path whose links were followed.
pub fn projects_folder(guard: &RunGuard) -> PathBuf {
    plain_path(&guard.test_projects_dir().join(PROJECTS))
}

pub fn clones(guard: &RunGuard) -> [PathBuf; 2] {
    CLONES.map(|name| projects_folder(guard).join(name))
}

/// Makes an empty folder. What a preview that crashed left in it goes first.
pub fn make_empty(data: &Path) -> io::Result<()> {
    take_away(data)?;
    fs::create_dir_all(data)
}

/// Moves the folder aside, which is quick. [`start_sweeper`] has it deleted.
pub fn take_away(data: &Path) -> io::Result<()> {
    if data.symlink_metadata().is_ok() {
        let aside = aside(data)?;
        if keep_trying(|| fs::rename(data, &aside)).is_err() {
            // Something in it is still open, so the rest goes in its place.
            fs::remove_dir_all(data)?;
        }
    }
    Ok(())
}

fn keep_trying(mut attempt: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let end = Instant::now() + LET_GO;
    loop {
        match attempt() {
            Err(_) if Instant::now() < end => thread::sleep(TRY_AGAIN),
            ended => return ended,
        }
    }
}

/// A name that is not taken.
fn aside(data: &Path) -> io::Result<PathBuf> {
    let start = trash_name(data)?;
    (0..u32::MAX)
        .map(|number| {
            let mut name = start.clone();
            name.push(format!("{}-{number}", std::process::id()));
            data.with_file_name(name)
        })
        .find(|path| path.symlink_metadata().is_err())
        .ok_or_else(|| io::Error::other("no name is free"))
}

fn trash_name(data: &Path) -> io::Result<OsString> {
    let name = data
        .file_name()
        .ok_or_else(|| io::Error::other("the data folder has no name"))?;
    let mut name = name.to_owned();
    name.push(TRASH);
    Ok(name)
}

/// Has another program delete what was moved aside. It outlives this one, and it is no program of the task, which can be
/// over by then. When it does not start, the next preview starts one.
pub fn start_sweeper() -> io::Result<()> {
    let mut sweeper = plain(&std::env::current_exe()?, &std::env::temp_dir());
    sweeper
        .arg(SWEEPER)
        .env_remove(TASK_TAG)
        .env_remove(DATA_DIR);
    start_detached(&mut sweeper).map(drop)
}

/// Deletes what previews moved aside, those of other checkouts too, because a worktree that is gone has no next preview.
/// A folder that is still in use stays for the next one.
pub fn sweep(data: &Path) {
    let Some(parent) = data.parent() else { return };
    let is_trash = format!("{PREVIEW_ENDING}{TRASH}");
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().contains(&is_trash) {
            // One that is in use stays for the next preview.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// What the original's `dev.js` writes, so the board shows at once: the first steps are done, and nothing is new. `agent` is
/// the program of the mock agent, when the preview has that one.
pub fn seed(
    data: &Path,
    checkout: &Path,
    version: &str,
    now: &str,
    agent: Option<&Path>,
) -> io::Result<()> {
    let mut config = json!({
        "hasCompletedFirstRun": true,
        "lastWhatsNewShownVersion": version,
        "artifacts": { "designAgent": { "agent": "claude", "model": "haiku", "effort": "low" } },
    });
    if let Some(agent) = agent {
        config["agent"] = json!({ "cliPaths": { "claude": agent.display().to_string() } });
    }
    write(&data.join("config.json"), &config)?;
    let feed = fs::read(checkout.join("announcements.json"))?;
    let feed: Value = serde_json::from_slice(&feed)?;
    write(
        &data.join("announcements-archive.json"),
        &archive_of(&feed, now),
    )
}

fn write(file: &Path, value: &Value) -> io::Result<()> {
    fs::write(file, serde_json::to_string_pretty(value)?)
}

/// Every announcement, as read.
fn archive_of(feed: &Value, now: &str) -> Value {
    let announcements = feed.get("announcements").and_then(Value::as_array);
    let read = announcements.into_iter().flatten().map(
        |announcement| json!({ "announcement": announcement, "firstSeenAt": now, "readAt": now }),
    );
    Value::Array(read.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_starts_with_nothing_and_leaves_nothing() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("7-ab12-preview");
        let neighbor = home.path().join("7-ab12");
        fs::create_dir(&neighbor).unwrap();
        fs::create_dir_all(data.join("projects")).unwrap();
        fs::write(data.join("projects").join("a.db"), "old").unwrap();
        fs::create_dir(home.path().join("8-cd34-preview.trash-1-0")).unwrap();
        make_empty(&data).unwrap();
        assert_eq!(fs::read_dir(&data).unwrap().count(), 0);
        take_away(&data).unwrap();
        assert!(!data.exists(), "its place is free at once");
        take_away(&data).unwrap();
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 4);
        sweep(&data);
        let left: Vec<_> = fs::read_dir(home.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(left, [neighbor]);
    }

    #[test]
    fn what_a_link_in_the_data_leads_to_stays() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("7-ab12-preview");
        let outside = home.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("work.txt"), "work").unwrap();
        fs::create_dir_all(data.join("projects")).unwrap();
        let away = data.join("projects").join("away");
        #[cfg(windows)]
        junction::create(&outside, &away).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &away).unwrap();
        assert!(away.join("work.txt").exists());
        take_away(&data).unwrap();
        sweep(&data);
        let left: Vec<_> = fs::read_dir(home.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(left, std::slice::from_ref(&outside));
        assert_eq!(
            fs::read_to_string(outside.join("work.txt")).unwrap(),
            "work"
        );
    }

    #[test]
    fn git_can_make_the_projects() {
        let home = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(home.path()).unwrap();
        for clone in clones(&guard) {
            assert!(
                !clone.to_string_lossy().starts_with(r"\\?\"),
                "{}",
                clone.display()
            );
            assert!(guard.check_project(&clone).is_ok());
        }
    }

    #[test]
    fn nothing_is_new_in_a_preview() {
        let feed = json!({ "announcements": [{ "id": "a" }, { "id": "b" }] });
        let archive = archive_of(&feed, "2026-01-01T00:00:00.000Z");
        assert_eq!(archive.as_array().unwrap().len(), 2);
        assert_eq!(archive[1]["announcement"]["id"], "b");
        assert_eq!(archive[1]["readAt"], "2026-01-01T00:00:00.000Z");
        assert_eq!(archive_of(&json!({}), "now"), json!([]));
    }
}
