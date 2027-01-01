//! Takes away the versions that the Electron app unpacked into the home folder, once this app stands in its place.
//!
//! Nobody else would: the package that started them is gone, and each of them is a whole app. It deletes in a folder of the
//! user, so it knows each file there by its name, and with one that it does not know it leaves everything as it is.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use super::{is_version, running_programs, version_of};
use crate::KIND_FILE;

/// Until then the agents that came back have written their hooks again. Those of the Electron app lead through `current`.
const WAITS: Duration = Duration::from_secs(60);

/// What an unpack is called until it is whole, and a version from the moment it is deleted. A version that is half gone would
/// otherwise look like a folder of somebody else.
const UNFINISHED: &str = ".staging-";

/// What lies beside the versions, each with what a write that was cut off leaves of it.
const BESIDE: [&str; 4] = ["state.json", "current", "discard", ".launch-profile"];
const CUT_OFF: [&str; 2] = ["state.json.tmp.", "current.tmp."];

/// Does it a minute from now, in an app that a package installed. `resources` is the folder of the files of this app.
pub fn remove_later(
    runtime: &Handle,
    root: Option<PathBuf>,
    resources: &Path,
) -> Option<JoinHandle<()>> {
    let root = root.filter(|_| cfg!(target_os = "linux") && resources.join(KIND_FILE).is_file())?;
    Some(runtime.spawn(async move {
        tokio::time::sleep(WAITS).await;
        let removes = move || match running_programs().and_then(|running| remove(&root, &running)) {
            Ok(versions) if versions.is_empty() => {}
            Ok(versions) => tracing::info!(
                "[UPDATER] Removed the old app's versions from the home folder: {}",
                versions.join(", ")
            ),
            // The next start tries again.
            Err(error) => {
                tracing::warn!("[UPDATER] Cannot remove the old app's versions: {error}");
            }
        };
        // It fails only when the program ends meanwhile.
        let _ = tokio::task::spawn_blocking(removes).await;
    }))
}

/// Answers which versions are gone. One that somebody still runs stays until the next start, and all that lies beside it.
fn remove(root: &Path, running: &[PathBuf]) -> io::Result<Vec<String>> {
    let Some(names) = names_of_old_app(root)? else {
        return Ok(Vec::new());
    };
    let (versions, beside): (Vec<_>, Vec<_>) = names.into_iter().partition(|name| is_version(name));
    let is_used = |version: &String| {
        let mut used = running
            .iter()
            .filter_map(|program| version_of(program, root));
        used.any(|used| used == version)
    };
    let (used, unused): (Vec<_>, Vec<_>) = versions.into_iter().partition(is_used);
    for version in &unused {
        let unfinished = root.join(format!("{UNFINISHED}{version}"));
        remove_any(&unfinished)?;
        fs::rename(root.join(version), &unfinished)?;
        remove_any(&unfinished)?;
    }
    if used.is_empty() {
        for name in beside {
            remove_any(&root.join(name))?;
        }
        // Somebody may have put a file there meanwhile. Then the folder stays.
        let _ = fs::remove_dir(root);
    }
    Ok(unused)
}

/// All names in the folder, when each of them is the old app's.
fn names_of_old_app(root: &Path) -> io::Result<Option<Vec<String>>> {
    let entries = match fs::read_dir(root) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        entries => entries?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            return Ok(None);
        };
        // A link is no folder here.
        let is_folder = entry.file_type()?.is_dir();
        let is_old_version = || {
            let program = entry.path().join("resources").join("app.asar");
            is_folder && is_version(&name) && program.is_file()
        };
        let is_unfinished = || {
            let version = name.strip_prefix(UNFINISHED);
            is_folder && version.is_some_and(is_version)
        };
        let is_beside = BESIDE.contains(&&*name);
        let is_cut_off = CUT_OFF.iter().any(|start| name.starts_with(start));
        if !(is_beside || is_cut_off || is_old_version() || is_unfinished()) {
            tracing::info!("[UPDATER] The old app's versions stay, because of {name}");
            return Ok(None);
        }
        names.push(name);
    }
    Ok(Some(names))
}

/// A link goes itself, and never what it leads to.
fn remove_any(path: &Path) -> io::Result<()> {
    let removed = match path.symlink_metadata() {
        Ok(about) if about.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// The home folder as 0.77.0 leaves it after two updates.
    fn left_behind() -> (TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap().join("versions");
        for version in ["0.77.0", "0.78.0-beta.1"] {
            write(&root, &format!("{version}/resources/app.asar"));
            write(&root, &format!("{version}/app"));
        }
        write(&root, ".staging-0.79.0/opt/App/app");
        write(&root, ".launch-profile/Local State");
        for file in ["state.json", "discard", "state.json.tmp.7"] {
            write(&root, file);
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("0.77.0"), root.join("current")).unwrap();
        #[cfg(not(unix))]
        write(&root, "current");
        (folder, root)
    }

    fn write(root: &Path, file: &str) {
        let file = root.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "text").unwrap();
    }

    fn names(root: &Path) -> Vec<String> {
        let entries = fs::read_dir(root).unwrap();
        let name = |entry: io::Result<fs::DirEntry>| entry.unwrap().file_name();
        let mut names: Vec<_> = entries
            .map(|entry| name(entry).into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn all_that_the_old_app_left_goes() {
        let (folder, root) = left_behind();
        let beside = folder.path().join("mine");
        fs::write(&beside, "text").unwrap();
        let mut removed = remove(&root, &[PathBuf::from("/usr/lib/App/app")]).unwrap();
        removed.sort();
        assert_eq!(removed, ["0.77.0", "0.78.0-beta.1"]);
        assert!(!root.exists() && beside.exists());
        // Nothing is there any more, as for somebody who never had the old app.
        assert!(remove(&root, &[]).unwrap().is_empty());
    }

    #[test]
    fn a_file_that_is_not_the_old_apps_keeps_everything() {
        for file in [
            "notes.txt",
            "0.79.0/app",
            "other/resources/app.asar",
            ".staging-mine/app",
            "0.77.1",
        ] {
            let (_folder, root) = left_behind();
            write(&root, file);
            let before = names(&root);
            assert!(remove(&root, &[]).unwrap().is_empty(), "{file}");
            assert_eq!(names(&root), before, "{file}");
            assert!(root.join("0.77.0").join("app").is_file(), "{file}");
        }
    }

    #[test]
    fn a_version_that_runs_stays_with_what_it_reads() {
        let (_folder, root) = left_behind();
        let running = [root.join("0.77.0").join("app")];
        assert_eq!(remove(&root, &running).unwrap(), ["0.78.0-beta.1"]);
        let left = names(&root);
        assert!(!left.contains(&"0.78.0-beta.1".to_owned()), "{left:?}");
        for name in ["0.77.0", "current", "state.json"] {
            assert!(left.contains(&name.to_owned()), "{name}");
        }
        assert!(root.join("0.77.0").join("resources").exists());
        // It has ended by the next start.
        assert_eq!(remove(&root, &[]).unwrap(), ["0.77.0"]);
        assert!(!root.exists());
    }

    /// The folder would look like somebody else's without the file that the old app is known by.
    #[test]
    fn a_removal_that_was_cut_off_is_done_at_the_next_start() {
        let (_folder, root) = left_behind();
        fs::rename(root.join("0.77.0"), root.join(".staging-0.77.0")).unwrap();
        fs::remove_dir_all(root.join(".staging-0.77.0").join("resources")).unwrap();
        // And one that began again under the same name.
        write(&root, "0.77.0/resources/app.asar");
        let mut removed = remove(&root, &[]).unwrap();
        removed.sort();
        assert_eq!(removed, ["0.77.0", "0.78.0-beta.1"]);
        assert!(!root.exists());
    }

    #[cfg(unix)]
    #[test]
    fn what_a_link_leads_to_stays() {
        let (folder, root) = left_behind();
        let mine = folder.path().join("mine");
        write(&mine, "resources/app.asar");
        let link = |name: &str| std::os::unix::fs::symlink(&mine, root.join(name)).unwrap();
        link("0.80.0");
        assert!(remove(&root, &[]).unwrap().is_empty());
        fs::remove_file(root.join("0.80.0")).unwrap();
        fs::remove_file(root.join("current")).unwrap();
        link("current");
        std::os::unix::fs::symlink(&mine, root.join("0.77.0").join("link")).unwrap();
        assert_eq!(remove(&root, &[]).unwrap().len(), 2);
        assert!(!root.exists() && mine.join("resources").join("app.asar").is_file());
    }

    // runs-here: it reads which programs run, and removes in a temporary folder.
    #[cfg(target_os = "linux")]
    #[tokio::test(start_paused = true)]
    async fn only_an_installed_app_does_it_and_only_after_a_while() {
        let (folder, root) = left_behind();
        let later = || remove_later(&Handle::current(), Some(root.clone()), folder.path());
        assert!(later().is_none());
        fs::write(folder.path().join(KIND_FILE), "deb").unwrap();
        assert!(remove_later(&Handle::current(), None, folder.path()).is_none());
        let removes = later().unwrap();
        tokio::time::sleep(WAITS - Duration::from_millis(1)).await;
        assert!(root.exists());
        removes.await.unwrap();
        assert!(!root.exists());
        // Nothing to do, and a folder that cannot be read.
        later().unwrap().await.unwrap();
        fs::write(&root, "text").unwrap();
        later().unwrap().await.unwrap();
        assert!(root.is_file());
    }
}
