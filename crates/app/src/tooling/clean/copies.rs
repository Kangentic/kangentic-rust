//! The copies that this app makes of itself, about 200 MB each in a debug build, and what previews left behind.
//!
//! A core and a preview run from a copy in their data folder. A script that opens the app gives it a data folder of its own
//! in Temp, and when that script is stopped the copy stays.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use kangentic_core::COPY;

use super::builds::{size_of, take};
use super::running::RunsNow;
use super::units::entries;
use super::{Freed, is_older};
use crate::place::PREVIEW_ENDING;
use crate::tooling::preview::TRASH;

/// A copy that was just made has no program yet that runs from it.
const SETTLED: Duration = Duration::from_secs(40 * 60);

/// The folders that hold copies, in a data folder: of the core, and of what holds a preview together.
const FOLDERS: [&str; 2] = ["core", "preview"];

/// How the names begin that the scripts of this repository give to their folders in Temp. Nothing else there is looked at.
const OF_SCRIPTS: [&str; 27] = [
    "agent-page-",
    "board-both-",
    "compare-columns-",
    "compare-outside-",
    "compare-session-end-",
    "drive-covered-",
    "drive-front-",
    "drive-installed-",
    "drive-panes-",
    "drive-starts-",
    "drive-task-windows-",
    "drive-windows-",
    "first-open-",
    "join-board-",
    "merges-check-",
    "port-actions-",
    "port-agents-",
    "port-bench-",
    "port-electron-",
    "port-ladder-",
    "port-launch-",
    "port-panes-",
    "port-played-",
    "port-soak-",
    "port-spec-",
    "port-speed-",
    "preview-check-",
];
/// The program under its own name.
const PROGRAM: &str = if cfg!(windows) {
    "kangentic-app.exe"
} else {
    "kangentic-app"
};
/// How far below such a folder a data folder can be.
const DEEPEST: usize = 3;

/// Puts the data of dead previews out of the way, for [`in_data_folders`] to delete. Call it only while no preview can
/// start, with what runs then: a new preview of the same worktree uses the same folder.
pub fn set_previews_aside(port: &Path, running: &RunsNow, now: SystemTime) {
    for data in entries(port).into_iter().filter(|entry| is_folder(entry)) {
        if is_dead_preview(&data, running, now) {
            let mut aside = data.clone().into_os_string();
            aside.push(format!("{TRASH}{}-clean", std::process::id()));
            // One that cannot be moved is in use after all.
            let _ = fs::rename(&data, aside);
        }
    }
}

/// Those in the data folders of the port. `port` is the folder that holds these. Without `takes` the data of dead previews
/// counts too.
pub fn in_data_folders(port: &Path, running: &RunsNow, now: SystemTime, takes: bool) -> Freed {
    let mut freed = Freed::default();
    for data in entries(port).into_iter().filter(|entry| is_folder(entry)) {
        if is_trash(&data, now) || (!takes && is_dead_preview(&data, running, now)) {
            let size = size_of(&data);
            if !takes || take(&data) {
                freed.add(size);
            }
            continue;
        }
        take_copies(&data, running, now, takes, &mut freed);
    }
    freed
}

/// Those in one data folder.
pub fn in_data_folder(data: &Path, running: &RunsNow, now: SystemTime, takes: bool) -> Freed {
    let mut freed = Freed::default();
    take_copies(data, running, now, takes, &mut freed);
    freed
}

/// Those in the folders that scripts made in Temp. The rest of such a folder stays, because a person may still read it.
pub fn in_temp(temp: &Path, running: &RunsNow, now: SystemTime, takes: bool) -> Freed {
    let mut freed = Freed::default();
    let is_of_script = |folder: &PathBuf| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        OF_SCRIPTS.iter().any(|start| name.starts_with(start))
    };
    for folder in entries(temp).into_iter().filter(is_of_script) {
        look_below(&folder, DEEPEST, running, now, takes, &mut freed);
    }
    freed
}

fn look_below(
    folder: &Path,
    deeper: usize,
    running: &RunsNow,
    now: SystemTime,
    takes: bool,
    freed: &mut Freed,
) {
    if !is_folder(folder) {
        return;
    }
    take_copies(folder, running, now, takes, freed);
    // Some scripts put the program itself there.
    take_copy(&folder.join(PROGRAM), running, now, takes, freed);
    if deeper > 1 {
        for entry in entries(folder) {
            look_below(&entry, deeper - 1, running, now, takes, freed);
        }
    }
}

fn take_copies(data: &Path, running: &RunsNow, now: SystemTime, takes: bool, freed: &mut Freed) {
    let folders = FOLDERS.map(|name| data.join(name));
    for copy in folders
        .iter()
        .filter(|folder| is_folder(folder))
        .flat_map(|folder| entries(folder))
    {
        let name = copy.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with(COPY) {
            take_copy(&copy, running, now, takes, freed);
        }
    }
}

fn take_copy(copy: &Path, running: &RunsNow, now: SystemTime, takes: bool, freed: &mut Freed) {
    let is_file = copy.symlink_metadata().is_ok_and(|about| about.is_file());
    if !is_file || !is_settled(copy, now) || running.runs_from(copy) {
        return;
    }
    let size = size_of(copy);
    if !takes || take(copy) {
        freed.add(size);
    }
}

/// The data of a preview that has ended. Nobody uses it any more.
fn is_trash(data: &Path, now: SystemTime) -> bool {
    let name = data.file_name().unwrap_or_default().to_string_lossy();
    name.contains(&format!("{PREVIEW_ENDING}{TRASH}")) && is_settled(data, now)
}

/// The data of a preview that crashed. While one runs, its window or the program that holds it together runs from a copy
/// in one of the two folders.
fn is_dead_preview(data: &Path, running: &RunsNow, now: SystemTime) -> bool {
    let name = data.file_name().unwrap_or_default().to_string_lossy();
    let Some(own) = name.strip_suffix(PREVIEW_ENDING) else {
        return false;
    };
    let of_supervisor = data.with_file_name(own).join("preview");
    is_settled(data, now) && !running.runs_from(data) && !running.runs_from(&of_supervisor)
}

/// By when it was made here, because a copy keeps the time of what it was copied from.
fn is_settled(path: &Path, now: SystemTime) -> bool {
    let Ok(about) = path.symlink_metadata() else {
        return false;
    };
    let times = [about.created().ok(), about.modified().ok()];
    let newest = times.into_iter().flatten().max();
    newest.is_some_and(|newest| is_older(newest, now, SETTLED))
}

/// A link is none.
fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|about| about.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(file: &Path) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "12345").unwrap();
    }

    fn later() -> SystemTime {
        SystemTime::now() + Duration::from_secs(60 * 60)
    }

    #[test]
    fn only_copies_go_from_a_data_folder_and_a_dead_preview_goes_whole() {
        let port = tempfile::tempdir().unwrap();
        let file = |parts: &[&str]| {
            parts
                .iter()
                .fold(port.path().to_owned(), |path, part| path.join(part))
        };
        let gone = [
            file(&["7-ab12", "core", "kangentic-app-1-2.exe"]),
            file(&["7-ab12", "preview", "kangentic-app-1-2.exe"]),
            file(&["7-ab12-preview", "index.db"]),
            file(&["8-cd34-preview.trash-1-0", "index.db"]),
        ];
        let stays = [
            file(&["7-ab12", "index.db"]),
            file(&["7-ab12", "core", "part-1"]),
            file(&["tools", "bin", "dx.exe"]),
        ];
        gone.iter().chain(&stays).for_each(|file| write(file));
        let nobody = RunsNow::default();
        let young = in_data_folders(port.path(), &nobody, SystemTime::now(), true);
        assert_eq!(young, Freed::default());
        let would = in_data_folders(port.path(), &nobody, later(), false);
        assert_eq!((would.things, would.bytes), (4, 20));
        assert!(gone.iter().all(|file| file.exists()), "it only looked");
        set_previews_aside(port.path(), &nobody, SystemTime::now());
        assert!(
            gone.iter().all(|file| file.exists()),
            "all of it is too young"
        );
        set_previews_aside(port.path(), &nobody, later());
        assert_eq!(in_data_folders(port.path(), &nobody, later(), true), would);
        assert!(gone.iter().all(|file| !file.exists()));
        assert!(stays.iter().all(|file| file.exists()));
        assert_eq!(entries(port.path()).len(), 2, "no data set aside is left");
    }

    #[test]
    fn nothing_goes_from_under_a_program_that_runs() {
        let port = tempfile::tempdir().unwrap();
        let write_copy = |data: &str, folder: &str| {
            let file = port
                .path()
                .join(data)
                .join(folder)
                .join("kangentic-app-1-2.exe");
            write(&file);
            file
        };
        let data = port.path().join("7-ab12-preview");
        let core = write_copy("7-ab12", "core");
        let supervisor = write_copy("7-ab12", "preview");
        let window = write_copy("7-ab12-preview", "core");
        for runs in [&supervisor, &window] {
            set_previews_aside(port.path(), &RunsNow::made_up(runs, None), later());
            assert!(data.exists(), "{} runs", runs.display());
        }
        let of_core = RunsNow::made_up(&core, None);
        in_data_folders(port.path(), &of_core, later(), true);
        assert!(core.exists() && !supervisor.exists() && !window.exists());
        assert!(data.exists(), "only what was set aside goes whole");
    }

    #[test]
    fn the_folder_of_each_script_that_opens_the_app_is_known() {
        const MAKES: &str = "mkdtempSync(path.join(os.tmpdir(), '";
        let app = Path::new(env!("CARGO_MANIFEST_DIR"));
        let folders =
            ["port-actions", "port-bench"].map(|name| app.join("../../scripts").join(name));
        let mut made = 0;
        for script in folders
            .iter()
            .flat_map(|folder| entries(folder))
            .chain(entries(&app.join("drive")))
        {
            if script.extension().is_none_or(|ending| ending != "mjs") {
                continue;
            }
            let text = fs::read_to_string(&script).unwrap();
            for after in text.split(MAKES).skip(1) {
                let name = after.split('\'').next().unwrap();
                let is_known = OF_SCRIPTS.iter().any(|start| name.starts_with(start));
                assert!(is_known, "{name} of {}", script.display());
                made += 1;
            }
        }
        assert!(made >= 15, "the scripts make their folders another way now");
    }

    #[test]
    fn in_temp_only_the_folders_of_scripts_are_looked_at() {
        let temp = tempfile::tempdir().unwrap();
        let copy = |folder: &str| {
            temp.path()
                .join(folder)
                .join("data")
                .join("core")
                .join("kangentic-app-1-2")
        };
        let (own, other) = (copy("drive-windows-x1"), copy("somebody-elses"));
        let database = temp
            .path()
            .join("drive-windows-x1")
            .join("data")
            .join("index.db");
        let program = temp
            .path()
            .join("compare-outside-x1")
            .join("alone")
            .join(PROGRAM);
        [&own, &other, &database, &program]
            .into_iter()
            .for_each(|file| write(file));
        let freed = in_temp(temp.path(), &RunsNow::made_up(&own, None), later(), true);
        assert_eq!(freed.things, 1);
        assert!(own.exists() && !program.exists());
        let freed = in_temp(temp.path(), &RunsNow::default(), later(), true);
        assert_eq!(freed.things, 1);
        assert!(!own.exists() && other.exists() && database.exists());
    }
}
