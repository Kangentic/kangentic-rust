//! The profiles that were deleted while the browser ran, which leaves their folders.
//!
//! The browser that draws the app runs as long as its window, and holds the folder of every profile it opened. So a
//! delete empties the profile and writes its name in a list. The next start moves those folders out of the browser's
//! way before the browser runs, which is a rename for each, and deletes them later.
//!
//! A name leaves the list before its profile is made again. So a jar that is in use is never one of them, also when
//! the program is ended in between.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;

use kangentic_shared_domain::missing_file::{is_not_found, remove_tree};

use crate::ProfileName;

/// The folder WebView2 makes inside the data folder it is given.
pub(crate) const PROFILES_FOLDER: &str = "EBWebView";
const LIST: &str = "deleted-profiles.json";
const NEW_LIST: &str = "deleted-profiles.new";
/// Where the folders wait until they are deleted.
const ASIDE: &str = "deleted-profiles";

/// The names of their folders. A list that nobody can read names none, so nothing is deleted for it.
fn read(data_dir: &Path) -> io::Result<BTreeSet<String>> {
    match fs::read(data_dir.join(LIST)) {
        Ok(list) => Ok(serde_json::from_slice(&list).unwrap_or_default()),
        Err(error) if is_not_found(&error) => Ok(BTreeSet::new()),
        Err(error) => Err(error),
    }
}

/// The old list or the new one is there at any time, and the new one is on the disk when this returns.
fn write(data_dir: &Path, folders: &BTreeSet<String>) -> io::Result<()> {
    if folders.is_empty() {
        return match fs::remove_file(data_dir.join(LIST)) {
            Err(error) if !is_not_found(&error) => Err(error),
            _ => Ok(()),
        };
    }
    let new = data_dir.join(NEW_LIST);
    let mut file = File::create(&new)?;
    file.write_all(&serde_json::to_vec(folders)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(new, data_dir.join(LIST))
}

/// Remember that this profile was deleted.
pub(crate) fn note(data_dir: &Path, profile: &ProfileName) -> io::Result<()> {
    let mut folders = read(data_dir)?;
    if folders.insert(profile.folder()) {
        write(data_dir, &folders)?;
    }
    Ok(())
}

/// The profile is about to be made again, so its folder stays.
pub(crate) fn keep(data_dir: &Path, profile: &ProfileName) -> io::Result<()> {
    let mut folders = read(data_dir)?;
    if folders.remove(&profile.folder()) {
        write(data_dir, &folders)?;
    }
    Ok(())
}

pub(crate) fn is_noted(data_dir: &Path) -> io::Result<impl Fn(&ProfileName) -> bool + use<>> {
    let folders = read(data_dir)?;
    Ok(move |profile: &ProfileName| folders.contains(&profile.folder()))
}

/// Move the folders of the deleted profiles out of the browser's way. Only while no browser runs on `data_dir`. One
/// that cannot be moved waits for the next start.
pub(crate) fn set_aside(data_dir: &Path) -> io::Result<()> {
    let folders = read(data_dir)?;
    if folders.is_empty() {
        return Ok(());
    }
    let aside = data_dir.join(ASIDE);
    fs::create_dir_all(&aside)?;
    let mut done = BTreeSet::new();
    for folder in &folders {
        // Nothing but a profile of the panes, whatever the list says.
        if ProfileName::from_folder(folder).is_none() {
            done.insert(folder);
            continue;
        }
        let from = data_dir.join(PROFILES_FOLDER).join(folder);
        // One of the same name can still be there from an earlier start.
        let free = (0..).map(|number: u32| aside.join(format!("{number}-{folder}")));
        let Some(to) = free.into_iter().find(|to| !to.exists()) else {
            continue;
        };
        match fs::rename(from, to) {
            Err(error) if !is_not_found(&error) => {}
            _ => drop(done.insert(folder)),
        }
    }
    // Read again, because another window of this folder may have made one of them again meanwhile.
    let mut left = read(data_dir)?;
    let before = left.len();
    left.retain(|folder| !done.contains(folder));
    if left.len() != before {
        write(data_dir, &left)?;
    }
    Ok(())
}

/// Whether [`remove_aside`] has something to do.
pub(crate) fn has_aside(data_dir: &Path) -> bool {
    data_dir.join(ASIDE).exists()
}

/// Delete what [`set_aside`] moved. A profile can hold thousands of files.
pub(crate) fn remove_aside(data_dir: &Path) -> io::Result<()> {
    remove_tree(&data_dir.join(ASIDE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn profile(name: &str) -> ProfileName {
        ProfileName::from_jar(name).unwrap()
    }

    fn make(data_dir: &Path, profile: &ProfileName) -> PathBuf {
        let folder = data_dir.join(PROFILES_FOLDER).join(profile.folder());
        fs::create_dir_all(folder.join("Network")).unwrap();
        fs::write(folder.join("Network/Cookies"), "login").unwrap();
        folder
    }

    #[test]
    fn a_deleted_profile_goes_at_the_next_start_and_the_others_stay() {
        let data = tempfile::tempdir().unwrap();
        let (gone, kept) = (profile("kng-gone"), profile("kng-kept"));
        let folders = [make(data.path(), &gone), make(data.path(), &kept)];
        note(data.path(), &gone).unwrap();
        let is_noted = is_noted(data.path()).unwrap();
        assert!(is_noted(&gone) && !is_noted(&kept));
        assert!(folders[0].exists(), "the browser still holds it");
        set_aside(data.path()).unwrap();
        assert!(!folders[0].exists() && folders[1].exists() && has_aside(data.path()));
        remove_aside(data.path()).unwrap();
        assert!(!has_aside(data.path()) && !data.path().join(LIST).exists());
        remove_aside(data.path()).unwrap();
    }

    #[test]
    fn a_profile_that_is_made_again_stays() {
        let data = tempfile::tempdir().unwrap();
        let (again, gone) = (profile("kng-again"), profile("kng-gone"));
        let folders = [make(data.path(), &again), make(data.path(), &gone)];
        note(data.path(), &again).unwrap();
        note(data.path(), &gone).unwrap();
        keep(data.path(), &again).unwrap();
        set_aside(data.path()).unwrap();
        assert!(folders[0].exists() && !folders[1].exists());
        // Never deleted at all.
        keep(data.path(), &again).unwrap();
    }

    #[test]
    fn one_of_the_same_name_can_wait_already() {
        let data = tempfile::tempdir().unwrap();
        let gone = profile("kng-gone");
        for _ in 0..2 {
            let folder = make(data.path(), &gone);
            note(data.path(), &gone).unwrap();
            set_aside(data.path()).unwrap();
            assert!(!folder.exists());
        }
        assert_eq!(fs::read_dir(data.path().join(ASIDE)).unwrap().count(), 2);
    }

    #[test]
    fn a_list_that_stays_is_an_error() {
        let data = tempfile::tempdir().unwrap();
        fs::create_dir(data.path().join(LIST)).unwrap();
        assert!(write(data.path(), &BTreeSet::new()).is_err());
    }

    /// Only Windows keeps a folder in its place while a file in it is open.
    #[cfg(windows)]
    #[test]
    fn one_that_is_still_held_waits_for_the_next_start() {
        let data = tempfile::tempdir().unwrap();
        let (held, gone) = (profile("kng-held"), profile("kng-gone"));
        let folders = [make(data.path(), &held), make(data.path(), &gone)];
        note(data.path(), &held).unwrap();
        note(data.path(), &gone).unwrap();
        let file = File::open(folders[0].join("Network/Cookies")).unwrap();
        set_aside(data.path()).unwrap();
        assert!(folders[0].exists() && !folders[1].exists());
        assert!(is_noted(data.path()).unwrap()(&held));
        drop(file);
        set_aside(data.path()).unwrap();
        assert!(!folders[0].exists() && !data.path().join(LIST).exists());
    }

    #[test]
    fn a_list_with_something_else_in_it_deletes_nothing() {
        let data = tempfile::tempdir().unwrap();
        let app = data.path().join(PROFILES_FOLDER).join("Default");
        fs::create_dir_all(&app).unwrap();
        for list in [r#"["Default", "..", "../EBWebView"]"#, "half a li"] {
            fs::write(data.path().join(LIST), list).unwrap();
            set_aside(data.path()).unwrap();
            assert!(app.exists(), "{list}");
        }
    }

    /// Taking it for empty would write over the names it holds.
    #[test]
    fn a_list_that_cannot_be_read_is_an_error_and_not_an_empty_one() {
        let data = tempfile::tempdir().unwrap();
        fs::create_dir(data.path().join(LIST)).unwrap();
        let jar = profile("kng-one");
        assert!(note(data.path(), &jar).is_err());
        assert!(keep(data.path(), &jar).is_err());
        assert!(set_aside(data.path()).is_err());
    }

    #[test]
    fn a_profile_noted_before_is_not_written_again() {
        let data = tempfile::tempdir().unwrap();
        let gone = profile("kng-gone");
        note(data.path(), &gone).unwrap();
        // A second write would have to make this file, and cannot.
        fs::create_dir(data.path().join(NEW_LIST)).unwrap();
        note(data.path(), &gone).unwrap();
        assert!(is_noted(data.path()).unwrap()(&gone));
    }

    /// Only Windows keeps a folder in its place while a file in it is open.
    #[cfg(windows)]
    #[test]
    fn a_held_profile_alone_stays_in_the_list() {
        let data = tempfile::tempdir().unwrap();
        let held = profile("kng-held");
        let folder = make(data.path(), &held);
        note(data.path(), &held).unwrap();
        let file = File::open(folder.join("Network/Cookies")).unwrap();
        set_aside(data.path()).unwrap();
        assert!(folder.exists() && is_noted(data.path()).unwrap()(&held));
        drop(file);
    }
}
