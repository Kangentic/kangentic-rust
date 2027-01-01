//! `worktree-links.ts`: the folders a worktree shares with its project through links.
//!
//! A removal that goes into such a link empties the project's own folder. So each link is written down before it
//! is made, in the worktree's git folder, and every removal of a worktree goes through
//! [`Worktrees::clear_worktree_links`]. A list that cannot be read is not an empty one: the removal is refused.

use indexmap::IndexSet;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_launch::git_exclude::{ensure_local_git_excludes, resolve_git_dir};
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_shared_domain::js;
use serde_json::Value;

use crate::create::node_modules_link::{folder_link_kind, folder_link_name, remove_link_only};
use crate::disk::{DiskResult, WorktreeDisk};
use crate::error::WorktreeError;
use crate::removal::link_check::{has_link_on_path, may_be_link};
use crate::removal::rm_with_retry::RemoveWithRetryOptions;
use crate::worktree_copy::entry_path::{
    absolute_path, has_glob_magic, is_at_or_under, normalize_entry,
};
use crate::worktrees::{Worktrees, random_hex};

const LINK_RECORD_FILE: &str = "kangentic-links.json";

fn is_there(disk: &dyn WorktreeDisk, path: &str) -> bool {
    disk.lstat(path).is_ok()
}

/// `readLinkRecord(worktreePath)`: the folders that were linked, or `None` when nobody can tell.
fn read_link_record(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    worktree_path: &str,
) -> Option<Vec<String>> {
    let Some(git_dir) = resolve_git_dir(disk, platform, worktree_path) else {
        let has_git = is_there(disk, &platform.join(&[worktree_path, ".git"]));
        return (!has_git).then(Vec::new);
    };
    let text = match disk.read_utf8(&platform.join(&[&git_dir, LINK_RECORD_FILE])) {
        Ok(text) => text,
        Err(error) => return (error.is("ENOENT") && is_there(disk, &git_dir)).then(Vec::new),
    };
    let Ok(Value::Array(entries)) = serde_json::from_str(&text) else {
        return None;
    };
    let folders = entries
        .iter()
        .filter_map(|entry| normalize_entry(entry.as_str()?));
    Some(folders.collect())
}

/// `removeLinks(worktreePath, folders)`: false when one may still be there.
fn remove_links(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    worktree_path: &str,
    folders: &[String],
) -> bool {
    let mut is_cleared = true;
    for folder in folders {
        let link = absolute_path(platform, worktree_path, folder);
        remove_link_only(disk, platform, &link);
        is_cleared &= !may_be_link(disk, platform, &link);
    }
    is_cleared
}

/// What the disk says of an entry before git is asked about it.
enum Entry {
    Links,
    Skipped,
    UnderALink,
}

fn look_at_entry(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    worktree_path: &str,
    root_path: &str,
    folder: &str,
) -> Entry {
    let source = disk.stat(&absolute_path(platform, root_path, folder));
    if !source.is_ok_and(|stat| stat.kind == EntryKind::Directory) {
        return Entry::Skipped;
    }
    let parent = folder.rsplit_once('/').map_or(".", |(parent, _)| parent);
    if has_link_on_path(disk, platform, worktree_path, parent) {
        Entry::UnderALink
    } else if is_there(disk, &absolute_path(platform, worktree_path, folder)) {
        Entry::Skipped
    } else {
        Entry::Links
    }
}

impl Worktrees {
    /// `writeLinkRecord(recordPath, folders)`
    async fn write_link_record(
        &self,
        record_path: &str,
        folders: &IndexSet<String>,
    ) -> Result<(), WorktreeError> {
        let temporary_path = format!("{record_path}.{}.tmp", random_hex(6));
        let folders = folders.iter().map(|folder| Value::from(folder.as_str()));
        let contents = js::stringify_pretty(&Value::Array(folders.collect()));
        let path = temporary_path.clone();
        let written = self
            .on_disk(move |disk| disk.write_file(&path, contents.as_bytes()))
            .await;
        let result = match written {
            Ok(()) => {
                let moves = &self.parts().directory_moves;
                moves.rename_with_retry(&temporary_path, record_path).await
            }
            Err(error) => Err(error),
        };
        if result.is_err() {
            // What stays is one small file.
            let _ = self
                .on_disk(move |disk| disk.unlink_path(&temporary_path))
                .await;
        }
        Ok(result?)
    }

    async fn is_ignored_in_project(&self, root_path: &str, folder: &str) -> bool {
        let answer = self.raw(root_path, &["check-ignore", "--", folder]).await;
        answer.is_ok_and(|paths| !js::trim(&paths).is_empty())
    }

    /// `linkWorktreeFolders(worktreePath, rootPath, entries)`. It replaces nothing the worktree has, and a
    /// folder that stays unlinked ends nothing.
    pub async fn link_worktree_folders(
        &self,
        worktree_path: &str,
        root_path: &str,
        entries: &[String],
    ) {
        let platform = self.platform();
        let mut folders = IndexSet::new();
        for entry in entries {
            let folder = normalize_entry(entry).filter(|folder| {
                !has_glob_magic(folder)
                    && !is_at_or_under(folder, "node_modules")
                    && !folders.contains(folder)
            });
            let Some(folder) = folder else {
                tracing::warn!("[WORKTREE] Skipped a link entry: {entry}");
                continue;
            };
            let paths = (
                worktree_path.to_owned(),
                root_path.to_owned(),
                folder.clone(),
            );
            let looked = self
                .on_disk(move |disk| look_at_entry(disk, platform, &paths.0, &paths.1, &paths.2))
                .await;
            match looked {
                Entry::Skipped => continue,
                Entry::UnderALink => {
                    tracing::warn!("[WORKTREE] Skipped a link entry under another link: {entry}");
                    continue;
                }
                Entry::Links => {}
            }
            if !self.is_ignored_in_project(root_path, &folder).await {
                tracing::warn!("[WORKTREE] Skipped a link entry git does not ignore: {entry}");
                continue;
            }
            folders.insert(folder);
        }
        if folders.is_empty() {
            return;
        }

        let path = worktree_path.to_owned();
        let (git_dir, recorded) = self
            .on_disk(move |disk| {
                let git_dir = resolve_git_dir(disk, platform, &path);
                (git_dir, read_link_record(disk, platform, &path))
            })
            .await;
        let Some(git_dir) = git_dir else {
            tracing::warn!(
                "[WORKTREE] No git folder for {worktree_path}, so its folders stay unlinked"
            );
            return;
        };
        let Some(recorded) = recorded else {
            tracing::warn!(
                "[WORKTREE] Could not read the link record of {worktree_path}, so its folders stay unlinked"
            );
            return;
        };
        let all = recorded
            .into_iter()
            .chain(folders.iter().cloned())
            .collect();
        let record_path = platform.join(&[&git_dir, LINK_RECORD_FILE]);
        if let Err(error) = self.write_link_record(&record_path, &all).await {
            self.report(&error, "link_record", ReportLevel::Error);
            tracing::warn!(
                "[WORKTREE] Could not record the linked folders, so they stay unlinked: {error}"
            );
            return;
        }

        let paths = (worktree_path.to_owned(), root_path.to_owned());
        let failures = self
            .on_disk(move |disk| make_links(disk, platform, &paths.0, &paths.1, &folders))
            .await;
        for (folder, error) in failures {
            tracing::warn!("[WORKTREE] Failed to link {folder} (non-fatal): {error}");
            self.report(&error, "link_create", ReportLevel::Error);
        }
    }

    /// `clearWorktreeLinks(worktreePath, options)`: takes every link out, and `node_modules` whatever it is.
    /// False when a link may still be there, which includes one whose `readlink` Windows refuses. Then neither git
    /// nor [`Worktrees::remove_with_retry`] may delete the worktree.
    pub async fn clear_worktree_links(
        &self,
        worktree_path: &str,
        options: &RemoveWithRetryOptions,
    ) -> bool {
        let platform = self.platform();
        let path = worktree_path.to_owned();
        let is_cleared = self
            .on_disk(move |disk| {
                let Some(recorded) = read_link_record(disk, platform, &path) else {
                    tracing::warn!("[WORKTREE] Could not read the link record of {path}");
                    return false;
                };
                remove_links(disk, platform, &path, &recorded)
            })
            .await;
        let node_modules = platform.join(&[worktree_path, "node_modules"]);
        let is_link_left = self.remove_node_modules_path(&node_modules, options).await;
        if is_link_left {
            tracing::warn!(
                "[WORKTREE] The node_modules link of {worktree_path} would not come out"
            );
        }
        is_cleared && !is_link_left
    }

    /// `clearMovedWorktreeLinks(movedPath)`: for a worktree that was moved aside. What stays is safe, because
    /// the one that deletes it never enters a link.
    pub(crate) async fn clear_moved_worktree_links(&self, moved_path: &str) {
        let platform = self.platform();
        let path = moved_path.to_owned();
        self.on_disk(move |disk| {
            let recorded = read_link_record(disk, platform, &path).unwrap_or_default();
            remove_links(disk, platform, &path, &recorded);
            remove_link_only(disk, platform, &platform.join(&[&path, "node_modules"]));
        })
        .await;
    }
}

fn make_links(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    worktree_path: &str,
    root_path: &str,
    folders: &IndexSet<String>,
) -> Vec<(String, WorktreeError)> {
    let patterns: Vec<String> = folders.iter().map(|folder| format!("/{folder}")).collect();
    let patterns: Vec<&str> = patterns.iter().map(String::as_str).collect();
    ensure_local_git_excludes(disk, platform, worktree_path, &patterns);
    let make = |folder: &String| -> DiskResult<()> {
        let destination = absolute_path(platform, worktree_path, folder);
        disk.mkdir_all(&platform.dirname(&destination))?;
        let source = absolute_path(platform, root_path, folder);
        disk.symlink(&source, &destination, folder_link_kind(platform))?;
        tracing::info!("[WORKTREE] Linked {folder}: {}", folder_link_name(platform));
        Ok(())
    };
    let failures = folders
        .iter()
        .filter_map(|folder| Some((folder.clone(), make(folder).err()?.into())));
    failures.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::LinkKind;
    use crate::test_support::{
        FakeWorktrees, FaultyDisk, Repository, TempFolder, fake_worktrees, make_link,
    };

    /// A project with folders git ignores, and a worktree of it.
    struct Project {
        root: Repository,
        disk: FaultyDisk,
        fake: FakeWorktrees,
    }

    impl Project {
        fn new() -> Self {
            let root = Repository::new();
            root.write(
                ".gitignore",
                "datasets/\nvendor/\nnode_modules/\ntree/\nlinked-already/\nparts*/\n",
            );
            root.write("tracked/a.txt", "a");
            root.commit("first");
            root.write("datasets/big/a.bin", "data");
            root.write("vendor/lib.js", "1");
            root.write("untracked/mine.txt", "mine");
            root.git(&["worktree", "add", "-q", "-b", "side", &root.at("tree")]);
            let disk = FaultyDisk::default();
            let fake = fake_worktrees(disk.clone());
            Self { root, disk, fake }
        }

        async fn link(&self, entries: &[&str]) {
            let entries: Vec<String> = entries.iter().map(|entry| (*entry).to_owned()).collect();
            let (tree, root) = (self.root.at("tree"), self.root.path());
            self.fake
                .worktrees
                .link_worktree_folders(&tree, &root, &entries)
                .await;
        }

        async fn clear(&self) -> bool {
            let options = RemoveWithRetryOptions::once();
            let tree = self.root.at("tree");
            self.fake
                .worktrees
                .clear_worktree_links(&tree, &options)
                .await
        }

        fn record(&self) -> Option<String> {
            std::fs::read_to_string(self.root.at(".git/worktrees/tree/kangentic-links.json")).ok()
        }

        fn git_in_tree(&self, args: &[&str]) -> String {
            crate::test_support::git_in(&self.root.at("tree"), args)
        }
    }

    #[tokio::test]
    async fn shares_a_folder_that_git_never_sees() {
        let project = Project::new();
        project.link(&["datasets", "vendor/"]).await;
        assert!(project.root.exists("tree/datasets/big/a.bin"));
        project.root.write("tree/vendor/new.js", "1");
        assert!(project.root.exists("vendor/new.js"));
        assert_eq!(
            project.record().unwrap(),
            "[\n  \"datasets\",\n  \"vendor\"\n]"
        );
        assert_eq!(project.git_in_tree(&["status", "--porcelain"]), "");
        // Again, as a spare worktree does it, with one more.
        project.root.make_folder("linked-already");
        project.link(&["datasets", "linked-already"]).await;
        let record = "[\n  \"datasets\",\n  \"vendor\",\n  \"linked-already\"\n]";
        assert_eq!(project.record().unwrap(), record);
    }

    #[tokio::test]
    async fn skips_what_it_must_not_link() {
        let project = Project::new();
        project.root.make_folder("vendor/deep");
        // Both are there and git ignores them, so only their names keep them out.
        project.root.make_folder("node_modules/.cache");
        project.root.make_folder("parts[1]");
        make_link(&project.root, "datasets", "tree/vendor", LinkKind::Junction);
        project.root.write("tree/datasets/own.txt", "own");
        let entries = [
            "missing",
            "data*",
            "parts[1]",
            "node_modules/.cache",
            "../datasets",
            "untracked",
            // Under another link, and in the place of a folder of its own.
            "vendor/deep",
            "datasets",
        ];
        project.link(&entries).await;
        assert_eq!(
            (project.record(), project.disk.calls("symlink")),
            (None, vec![])
        );
        assert!(project.root.exists("tree/datasets/own.txt"));
        assert!(!project.root.exists("datasets/deep"));
    }

    #[tokio::test]
    async fn makes_no_link_it_could_not_write_down() {
        let project = Project::new();
        project.disk.fail_always("write", ".tmp", "ENOSPC");
        project.link(&["datasets"]).await;
        assert!(!project.root.exists("tree/datasets"));
        let reports = project.fake.reports.all();
        assert_eq!(reports.len(), 1);
        assert!(reports[0].starts_with("stage=link_record source=git_worktree"));
        project.disk.heal();
        // One that failed was written down before.
        project.disk.fail_always("symlink", "datasets", "EPERM");
        project.link(&["datasets"]).await;
        assert_eq!(project.record().unwrap(), "[\n  \"datasets\"\n]");
        assert_eq!(project.fake.reports.all().len(), 2);
        // A list that cannot be read is left as it is.
        project
            .root
            .write(".git/worktrees/tree/kangentic-links.json", "{ torn");
        project.disk.heal();
        project.link(&["datasets"]).await;
        assert_eq!(project.record().unwrap(), "{ torn");
        assert!(!project.root.exists("tree/datasets"));
    }

    #[tokio::test]
    async fn takes_every_link_out_and_only_links() {
        let project = Project::new();
        assert!(project.clear().await);
        project.link(&["datasets", "vendor"]).await;
        project.root.write("node_modules/a.js", "1");
        make_link(
            &project.root,
            "node_modules",
            "tree/node_modules",
            LinkKind::Junction,
        );
        std::fs::write(
            project.root.at(".git/worktrees/tree/kangentic-links.json"),
            r#"["datasets","vendor","../../outside","tracked",5]"#,
        )
        .unwrap();
        assert!(project.clear().await);
        for gone in ["tree/datasets", "tree/vendor", "tree/node_modules"] {
            assert!(!project.root.exists(gone), "{gone}");
        }
        for kept in [
            "datasets/big/a.bin",
            "vendor/lib.js",
            "node_modules/a.js",
            "tree/tracked/a.txt",
        ] {
            assert!(project.root.exists(kept), "{kept}");
        }
    }

    #[tokio::test]
    async fn refuses_while_a_link_stays() {
        let project = Project::new();
        project.link(&["datasets"]).await;
        for call in ["rmdir", "unlink"] {
            project.disk.fail_always(call, "datasets", "EPERM");
        }
        assert!(!project.clear().await);
        assert!(project.root.exists("datasets/big/a.bin"));
    }

    #[tokio::test]
    async fn a_record_that_cannot_be_read_is_no_empty_one() {
        for torn in ["{ torn", "{}", "null", ""] {
            let project = Project::new();
            project
                .root
                .write(".git/worktrees/tree/kangentic-links.json", torn);
            assert!(!project.clear().await, "{torn}");
        }
        let project = Project::new();
        project
            .root
            .make_folder(".git/worktrees/tree/kangentic-links.json");
        assert!(!project.clear().await);
        // A `.git` file that names a folder that is gone, or nothing at all.
        for pointer in ["gitdir: ../.git/worktrees/gone\n", "torn"] {
            std::fs::write(project.root.at("tree/.git"), pointer).unwrap();
            assert!(!project.clear().await, "{pointer}");
        }
        std::fs::remove_file(project.root.at("tree/.git")).unwrap();
        assert!(project.clear().await);
    }

    #[tokio::test]
    async fn finds_the_links_of_a_worktree_that_was_moved() {
        let project = Project::new();
        project.link(&["datasets"]).await;
        project.root.write("tree/node_modules/own.js", "1");
        std::fs::rename(project.root.at("tree"), project.root.at("moved")).unwrap();
        let moved = project.root.at("moved");
        project
            .fake
            .worktrees
            .clear_moved_worktree_links(&moved)
            .await;
        assert!(!project.root.exists("moved/datasets"));
        assert!(project.root.exists("datasets/big/a.bin"));
        assert!(project.root.exists("moved/node_modules/own.js"));
    }

    #[tokio::test]
    async fn a_folder_without_git_has_no_links() {
        let folder = TempFolder::new();
        let fake = fake_worktrees(FaultyDisk::default());
        let options = RemoveWithRetryOptions::once();
        assert!(
            fake.worktrees
                .clear_worktree_links(&folder.path(), &options)
                .await
        );
    }

    /// A removal goes on only when this says yes.
    #[tokio::test]
    async fn refuses_while_the_link_of_node_modules_stays() {
        let project = Project::new();
        project.root.write("node_modules/a.js", "1");
        let link = "tree/node_modules";
        make_link(&project.root, "node_modules", link, LinkKind::Junction);
        for call in ["rmdir", "unlink"] {
            project.disk.fail_always(call, "node_modules", "EPERM");
        }
        assert!(!project.clear().await);
        assert!(project.root.exists("node_modules/a.js") && project.root.exists(link));
        // It goes even when the other links cannot be known.
        project.disk.heal();
        project
            .root
            .write(".git/worktrees/tree/kangentic-links.json", "{ torn");
        assert!(!project.clear().await);
        assert!(project.root.exists("node_modules/a.js") && !project.root.exists(link));
    }

    #[tokio::test]
    async fn a_moved_worktree_with_a_torn_record_still_loses_node_modules() {
        let project = Project::new();
        project.link(&["datasets"]).await;
        project.root.write("node_modules/a.js", "1");
        make_link(
            &project.root,
            "node_modules",
            "tree/node_modules",
            LinkKind::Junction,
        );
        project
            .root
            .write(".git/worktrees/tree/kangentic-links.json", "{ torn");
        std::fs::rename(project.root.at("tree"), project.root.at("moved")).unwrap();
        let moved = project.root.at("moved");
        project
            .fake
            .worktrees
            .clear_moved_worktree_links(&moved)
            .await;
        assert!(!project.root.exists("moved/node_modules"));
        assert!(project.root.exists("node_modules/a.js"));
        // The one that deletes the copy does not enter this link.
        assert!(project.root.exists("moved/datasets") && project.root.exists("datasets/big/a.bin"));
    }

    #[tokio::test]
    async fn makes_no_link_without_a_git_folder_to_write_it_down_in() {
        let project = Project::new();
        std::fs::remove_file(project.root.at("tree/.git")).unwrap();
        project.link(&["datasets"]).await;
        assert!(!project.root.exists("tree/datasets"));
        assert!(project.disk.calls("symlink").is_empty());
    }
}
