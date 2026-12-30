//! What the originals ask of a disk, beside what `kangentic-agent-launch` has.

use std::io::{self, ErrorKind};
use std::thread;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat, Files};
use kangentic_agent_launch::disk::Disk;

/// `fs.readdirSync(folder)`, in the order Node lists the names.
pub fn names_in(
    files: &(impl Files + ?Sized),
    platform: Platform,
    folder: &str,
) -> io::Result<Vec<String>> {
    let mut names = files.names_in(folder)?;
    if !platform.is_windows() {
        names.sort_unstable();
    }
    Ok(names)
}

/// The names in a folder that are folders or links, in the order Node lists them.
pub fn folders_and_links_in(
    disk: &dyn Disk,
    platform: Platform,
    folder: &str,
) -> io::Result<Vec<String>> {
    let entries = disk.entries_in(folder)?.into_iter();
    let wanted = entries.filter(|(_, kind)| matches!(kind, EntryKind::Directory | EntryKind::Link));
    let mut names: Vec<String> = wanted.map(|(name, _)| name).collect();
    if !platform.is_windows() {
        names.sort_unstable();
    }
    Ok(names)
}

/// `EBUSY`, `EMFILE`, `ENFILE`, `ENOTEMPTY` or `EPERM`: what Node removes a tree again for.
fn may_pass(error: &io::Error) -> bool {
    /// Access denied, too many open files, and held by another program in two ways.
    const ON_WINDOWS: [i32; 4] = [5, 4, 32, 33];
    /// The same numbers on Linux and macOS: `EPERM`, `EBUSY`, `ENFILE`, `EMFILE`.
    const ELSEWHERE: [i32; 4] = [1, 16, 23, 24];
    let numbers = if cfg!(windows) { ON_WINDOWS } else { ELSEWHERE };
    error.kind() == ErrorKind::DirectoryNotEmpty
        || match error.raw_os_error() {
            Some(number) => numbers.contains(&number),
            None => matches!(
                error.kind(),
                ErrorKind::PermissionDenied | ErrorKind::ResourceBusy
            ),
        }
}

/// `fs.rm(path, { recursive: true, force: true, maxRetries: 3, retryDelay: 100 })`, whose failure nobody reads.
pub fn remove_tree_when_free(files: &(impl Files + ?Sized), path: &str) {
    for wait_ms in [100, 200, 300] {
        match files.remove_tree(path) {
            Err(error) if may_pass(&error) => thread::sleep(Duration::from_millis(wait_ms)),
            _ => return,
        }
    }
    // What stays after the last try is the session of a run that is over.
    let _ = files.remove_tree(path);
}

/// `fs.rm(path, { recursive: true, force: true })`, for a file or a folder. `remove_tree` alone takes no file.
pub fn remove_file_or_tree(files: &(impl Files + ?Sized), path: &str) -> io::Result<()> {
    files.remove_file(path).or_else(|_| files.remove_tree(path))
}

/// `stat.mtimeMs`, worked out as Node does.
pub fn modified_ms(stat: &FileStat) -> f64 {
    const NS_PER_SECOND: i128 = 1_000_000_000;
    let seconds = stat.modified_ns.div_euclid(NS_PER_SECOND);
    let rest = stat.modified_ns.rem_euclid(NS_PER_SECOND);
    (seconds as f64).mul_add(1000.0, rest as f64 / 1_000_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disk that is no system's says why it refuses without a number.
    #[test]
    fn a_refusal_without_a_number_is_judged_by_its_kind() {
        for kind in [
            ErrorKind::PermissionDenied,
            ErrorKind::ResourceBusy,
            ErrorKind::DirectoryNotEmpty,
        ] {
            assert!(may_pass(&kind.into()), "{kind}");
        }
        for kind in [ErrorKind::NotFound, ErrorKind::NotADirectory] {
            assert!(!may_pass(&kind.into()), "{kind}");
        }
    }
}
