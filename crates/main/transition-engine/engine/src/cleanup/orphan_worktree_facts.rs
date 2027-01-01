//! What the sweep of worktree folders knows of the ones no task records: which stay because they are marked with
//! another board's task, and what a refused sweep tells about the rest.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_git_core::worktree::worktree_folder::worktree_folder_from_path;
use kangentic_shared_types::Task;
use serde_json::{Value, json};

use crate::cleanup::cleanup_outside::{CleanupGit, CleanupWorktrees};
use crate::sessions::session_disk::SessionDisk;

/// The worktree folders of one sweep.
pub struct OrphanWorktreeFacts<'sweep, Worktrees, Runs> {
    worktrees: &'sweep Worktrees,
    git: &'sweep Runs,
    disk: &'sweep SessionDisk,
    project_path: &'sweep str,
    tasks: &'sweep [Task],
    /// The folders marked with a task of this board.
    marked_here: HashSet<String>,
    kept_elsewhere: usize,
    kept_unreadable: usize,
}

impl<'sweep, Worktrees: CleanupWorktrees, Runs: CleanupGit>
    OrphanWorktreeFacts<'sweep, Worktrees, Runs>
{
    pub fn new(
        worktrees: &'sweep Worktrees,
        git: &'sweep Runs,
        disk: &'sweep SessionDisk,
        project_path: &'sweep str,
        tasks: &'sweep [Task],
    ) -> Self {
        Self {
            worktrees,
            git,
            disk,
            project_path,
            tasks,
            marked_here: HashSet::new(),
            kept_elsewhere: 0,
            kept_unreadable: 0,
        }
    }

    /// Whether the folder stays because of its mark: it names a task that is not on this board, or cannot be
    /// read, which says nothing about whose the folder is.
    pub async fn keeps_for_mark(&mut self, folder: &str, name: &str) -> bool {
        let mark = match self.worktrees.read_task_mark(folder).await {
            Ok(None) => return false,
            Ok(Some(mark)) => mark,
            Err(error) => {
                self.kept_unreadable += 1;
                tracing::warn!(
                    "[RESOURCE_CLEANUP] Kept worktree directory {name}: its task mark could not be read: {error}"
                );
                return true;
            }
        };
        if self.tasks.iter().any(|task| task.id == mark) {
            self.marked_here.insert(name.to_owned());
            return false;
        }
        self.kept_elsewhere += 1;
        tracing::info!(
            "[RESOURCE_CLEANUP] Kept worktree directory {name}: it is marked with a task this database does not have"
        );
        true
    }

    #[must_use]
    pub fn kept_for_mark_count(&self) -> usize {
        self.kept_elsewhere + self.kept_unreadable
    }

    /// The counts for the report of a refused sweep. They say nothing about what a folder or a task is called.
    pub async fn refusal_counts(&self, orphans: &[String]) -> IndexMap<String, Value> {
        let with_path = self.tasks.iter().filter_map(|task| {
            let path = task.worktree_path.as_deref();
            path.filter(|path| !path.is_empty())
        });
        let recorded: HashSet<&str> = self
            .tasks
            .iter()
            .filter_map(|task| task.worktree_folder.as_deref())
            .collect();
        let count = |is_counted: &dyn Fn(&str) -> bool| {
            orphans.iter().filter(|name| is_counted(name)).count()
        };
        let is_numbered = |name: &str| {
            !name.is_empty() && name.bytes().all(|character| character.is_ascii_digit())
        };
        let numbered = count(&is_numbered);
        let listed_by_git = self.count_listed_by_git(orphans).await;
        let counts = [
            ("rows_with_path", json!(with_path.clone().count())),
            (
                "rows_unnamed",
                json!(
                    with_path
                        .filter(|path| worktree_folder_from_path(Some(path)).is_none())
                        .count()
                ),
            ),
            (
                "orphans_in_worktree_folder",
                json!(count(&|name| recorded.contains(name))),
            ),
            ("orphans_numbered", json!(numbered)),
            ("orphans_named", json!(orphans.len() - numbered)),
            (
                "orphans_listed_by_git",
                listed_by_git.map_or_else(|| json!("unknown"), |listed| json!(listed)),
            ),
            (
                "orphans_marked",
                json!(count(&|name| self.marked_here.contains(name))),
            ),
            ("kept_marked_elsewhere", json!(self.kept_elsewhere)),
            ("kept_mark_unreadable", json!(self.kept_unreadable)),
        ];
        counts
            .into_iter()
            .map(|(name, count)| (name.to_owned(), count))
            .collect()
    }

    /// `None` when git cannot list the worktrees.
    async fn count_listed_by_git(&self, orphans: &[String]) -> Option<usize> {
        let listing = self.git.list_worktrees(self.project_path).await.ok()?;
        // The line ends of a JavaScript pattern with the `m` flag.
        let listed: Vec<String> = listing
            .split(['\n', '\r', '\u{2028}', '\u{2029}'])
            .filter_map(|line| line.strip_prefix("worktree "))
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        if self.git.runs_on_host(self.project_path) {
            // The paths are the host's, so only their ends say which folder here each one is.
            let is_listed = |name: &&String| {
                let end = format!("/.kangentic/worktrees/{name}");
                listed.iter().any(|worktree| worktree.ends_with(&end))
            };
            return Some(orphans.iter().filter(is_listed).count());
        }
        let platform = self.disk.platform;
        let folders: Vec<String> = orphans
            .iter()
            .map(|name| platform.join(&[self.project_path, ".kangentic", "worktrees", name]))
            .collect();
        let count = self.disk.ask(move |files| {
            let listed: HashSet<String> = listed
                .iter()
                .filter_map(|path| files.real_path(path).ok())
                .collect();
            let real_paths = folders
                .iter()
                .filter_map(|folder| files.real_path(folder).ok());
            real_paths.filter(|path| listed.contains(path)).count()
        });
        Some(count.await)
    }
}
