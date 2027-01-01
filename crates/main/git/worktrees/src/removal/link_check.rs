//! `link-check.ts`: whether a path may be a link. Whatever cannot be told counts as one, because a removal that
//! enters a link deletes what is behind it.

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat};

use crate::disk::{DiskResult, WorktreeDisk};

/// `isLinkEntry(entryPath, stats)`. Fails when Windows does not say whether a folder is a junction.
///
/// `EISDIR` is such a failure too: a file system that does not know the question proves nothing by it.
pub(crate) fn is_link_entry(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    path: &str,
    stat: &FileStat,
) -> DiskResult<bool> {
    if stat.kind == EntryKind::Link {
        return Ok(true);
    }
    if !platform.is_windows() || stat.kind != EntryKind::Directory {
        return Ok(false);
    }
    match disk.readlink(path) {
        Ok(_) => Ok(true),
        Err(error) if error.is("EINVAL") => Ok(false),
        Err(error) => Err(error),
    }
}

/// `mayBeLink(target)`
pub(crate) fn may_be_link(disk: &dyn WorktreeDisk, platform: Platform, target: &str) -> bool {
    disk.lstat(target)
        .and_then(|stat| is_link_entry(disk, platform, target, &stat))
        .unwrap_or_else(|error| !error.is("ENOENT"))
}

/// `hasLinkOnPath(root, relative)`: whether anything below `root` on the way to it may be a link.
pub(crate) fn has_link_on_path(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    root: &str,
    relative: &str,
) -> bool {
    let mut current = root.to_owned();
    relative
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .any(|segment| {
            current = platform.join(&[&current, segment]);
            may_be_link(disk, platform, &current)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::LinkKind;
    use crate::test_support::{FaultyDisk, TempFolder};
    use kangentic_agent_common::files::SystemFiles;

    fn folder_with_a_link() -> TempFolder {
        let folder = TempFolder::new();
        folder.make_folder("real/inner");
        folder.write("file.txt", "file");
        let disk: &dyn WorktreeDisk = &SystemFiles;
        disk.symlink(&folder.at("real"), &folder.at("linked"), LinkKind::Junction)
            .unwrap();
        folder
    }

    fn is_link(disk: &dyn WorktreeDisk, platform: Platform, path: &str) -> DiskResult<bool> {
        is_link_entry(disk, platform, path, &disk.lstat(path).unwrap())
    }

    #[test]
    fn tells_a_link_from_a_folder_and_a_file() {
        let folder = folder_with_a_link();
        for platform in [Platform::current(), Platform::Windows] {
            for (name, expected) in [("linked", true), ("real", false), ("file.txt", false)] {
                let is_link = is_link(&SystemFiles, platform, &folder.at(name)).unwrap();
                assert_eq!(is_link, expected, "{name}");
            }
        }
    }

    #[test]
    fn asks_twice_only_for_a_folder_on_windows() {
        let folder = folder_with_a_link();
        let disk = FaultyDisk::default();
        disk.fail_always("readlink", "real", "EACCES");
        disk.fail_always("readlink", "file.txt", "EACCES");
        assert!(!is_link(&disk, Platform::Linux, &folder.at("real")).unwrap());
        assert!(!is_link(&disk, Platform::Windows, &folder.at("file.txt")).unwrap());
        let error = is_link(&disk, Platform::Windows, &folder.at("real")).unwrap_err();
        assert_eq!(error.code(), "EACCES");
        assert!(may_be_link(&disk, Platform::Windows, &folder.at("real")));
    }

    #[test]
    fn what_cannot_be_read_counts_as_a_link_and_what_is_gone_does_not() {
        let folder = folder_with_a_link();
        let platform = Platform::current();
        assert!(!may_be_link(&SystemFiles, platform, &folder.at("missing")));
        assert!(may_be_link(&SystemFiles, platform, &folder.at("linked")));
        let disk = FaultyDisk::default();
        disk.fail_always("lstat", "real", "EACCES");
        assert!(may_be_link(&disk, platform, &folder.at("real")));
        assert!(has_link_on_path(
            &disk,
            platform,
            &folder.path(),
            "real/inner"
        ));
    }

    #[test]
    fn finds_a_link_anywhere_on_the_way() {
        let folder = folder_with_a_link();
        let on_path = |relative| {
            has_link_on_path(&SystemFiles, Platform::current(), &folder.path(), relative)
        };
        for relative in ["linked", "linked/inner", "linked/inner/not-there-yet"] {
            assert!(on_path(relative), "{relative}");
        }
        for relative in ["real/inner", "real/missing/deeper", "", "."] {
            assert!(!on_path(relative), "{relative}");
        }
        // Only what is below the root counts, and the root may be a link itself.
        let root = folder.at("linked");
        for relative in ["inner", "./inner", "/inner", ".", ""] {
            let is_found = has_link_on_path(&SystemFiles, Platform::current(), &root, relative);
            assert!(!is_found, "{relative}");
        }
    }
}
