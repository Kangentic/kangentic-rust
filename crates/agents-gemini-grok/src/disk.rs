//! What the originals ask of a disk, beside what `kangentic-agent-launch` has.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat, Files};
use kangentic_agent_launch::disk::Disk;

/// `fs.readdirSync(folder)`, in the order Node lists the names.
pub(crate) fn names_in(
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
pub(crate) fn folders_and_links_in(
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

/// `stat.mtimeMs`, worked out as Node does.
pub(crate) fn modified_ms(stat: &FileStat) -> f64 {
    const NS_PER_SECOND: i128 = 1_000_000_000;
    let seconds = stat.modified_ns.div_euclid(NS_PER_SECOND);
    let rest = stat.modified_ns.rem_euclid(NS_PER_SECOND);
    (seconds as f64).mul_add(1000.0, rest as f64 / 1_000_000.0)
}
