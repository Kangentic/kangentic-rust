//! What the original does with whole folders.

use std::io::{self, ErrorKind};
use std::thread;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_domain::file_call::system_error;

/// The names of the folders in a folder, in the order Node lists them. None when it cannot be read.
pub(crate) fn folder_names(disk: &dyn Disk, platform: Platform, folder: &str) -> Vec<String> {
    let entries = disk.entries_in(folder).unwrap_or_default().into_iter();
    let folders = entries.filter(|(_, kind)| *kind == EntryKind::Directory);
    let mut names: Vec<String> = folders.map(|(name, _)| name).collect();
    if !platform.is_windows() {
        names.sort_unstable();
    }
    names
}

/// `fs.cpSync(from, to, { recursive: true })` of a folder, for a `to` that is not there. The original makes a link
/// where there is one. Here a link to a file becomes a copy of that file, and any other link is left out, because a
/// link to a folder may lead back to where it is.
pub(crate) fn copy_tree(
    disk: &dyn Disk,
    platform: Platform,
    from: &str,
    to: &str,
) -> io::Result<()> {
    disk.create_directories(to)?;
    for (name, kind) in disk.entries_in(from)? {
        let [from, to] = [from, to].map(|folder| platform.join(&[folder, &name]));
        match kind {
            EntryKind::File => disk.copy(&from, &to)?,
            EntryKind::Directory => copy_tree(disk, platform, &from, &to)?,
            EntryKind::Link => {
                let leads_to = disk.stat(&from).map(|stat| stat.kind);
                if leads_to.is_ok_and(|kind| kind == EntryKind::File) {
                    disk.copy(&from, &to)?;
                }
            }
            EntryKind::Other => return Err(ErrorKind::Unsupported.into()),
        }
    }
    Ok(())
}

/// `EPERM`, `EACCES` or `EBUSY`, which Windows answers while another program has the file open.
fn is_held(error: &io::Error) -> bool {
    /// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`
    const IN_USE: [i32; 2] = [32, 33];
    matches!(
        error.kind(),
        ErrorKind::PermissionDenied | ErrorKind::ResourceBusy
    ) || cfg!(windows)
        && system_error(error)
            .raw_os_error()
            .is_some_and(|code| IN_USE.contains(&code))
}

/// Renames, and tries again after 25 and 75 ms where Windows says that something holds it.
pub(crate) fn rename_when_free(
    files: &(impl Files + ?Sized),
    platform: Platform,
    from: &str,
    to: &str,
) -> io::Result<()> {
    for wait_ms in [25, 75] {
        match files.rename(from, to) {
            Err(error) if platform.is_windows() && is_held(&error) => {
                thread::sleep(Duration::from_millis(wait_ms));
            }
            result => return result,
        }
    }
    files.rename(from, to)
}

/// Only Windows says by these numbers that another program has the folder open.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use kangentic_shared_domain::file_call::with_text;

    /// The disk words its errors, and a folder that another program has open is still waited for.
    #[test]
    fn a_held_folder_is_known_in_the_words_of_the_disk() {
        for number in [32, 33] {
            let refused = with_text(io::Error::from_raw_os_error(number), "rename".to_owned());
            assert!(is_held(&refused), "{number}");
        }
    }
}
