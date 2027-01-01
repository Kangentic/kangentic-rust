//! What the sweep of worktree folders knows of the ones no task records: which stay because they are marked with
//! another board's task or are somebody's own checkout, and what a refused sweep tells about the rest.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_git_core::worktree::task_worktree_folder::{
    is_kangentic_worktree_folder, worktrees_root_for,
};
use kangentic_git_core::worktree::worktree_folder::worktree_folder_from_path;
use kangentic_git_worktrees::disk::DiskError;
use kangentic_git_worktrees::state::worktree_porcelain::parse_worktree_porcelain;
use kangentic_shared_types::Task;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use crate::cleanup::cleanup_outside::{CleanupGit, CleanupWorktrees};
use crate::sessions::session_disk::SessionDisk;

/// The worktrees folder inside a path that git prints, which has forward slashes on every system.
const WORKTREES_IN_PATH: &str = "/.kangentic/worktrees/";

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
    kept_foreign: usize,
    /// What git lists, asked once for the whole sweep. `None` in it is a git that could not say.
    listing: OnceCell<Option<Listing>>,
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
            kept_foreign: 0,
            listing: OnceCell::new(),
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

    /// Whether the folder stays because somebody else made it and it is or holds a checkout, as
    /// `git worktree add ../name` leaves one.
    pub async fn keeps_foreign_worktree(&mut self, folder: &str, name: &str) -> bool {
        // Git lists the app's own leftovers too, so the name decides first.
        if is_kangentic_worktree_folder(name) {
            return false;
        }
        let Some(reason) = self.reason_to_keep(folder, name).await else {
            return false;
        };
        self.kept_foreign += 1;
        tracing::info!("[RESOURCE_CLEANUP] Kept worktree directory {name}: {reason}");
        true
    }

    /// `None` when nothing says that the folder holds a checkout.
    async fn reason_to_keep(&self, folder: &str, name: &str) -> Option<&'static str> {
        // A project on a host has only a stand-in here, with no `.git` whatever the host's folder is.
        let is_stand_in = self.git.runs_on_host(self.project_path);
        // Before git's list, which leaves out another repository's checkout and a worktree that was pruned.
        if !is_stand_in && !self.has_no_git_entry(folder).await {
            return Some("it has a .git, and Kangentic does not use that name");
        }
        let Some(listing) = self.git_listing().await else {
            return is_stand_in.then_some(
                "git could not say whether it is a worktree, and Kangentic does not use that name",
            );
        };
        if is_stand_in && self.is_listed(listing, name).await {
            return Some("git lists it as a worktree, and Kangentic did not make it");
        }
        self.holds_listed(listing, name)
            .await
            .then_some("it holds a git worktree Kangentic did not make")
    }

    /// True only when the folder is known to hold no `.git`, so that nobody can use it as a worktree.
    async fn has_no_git_entry(&self, folder: &str) -> bool {
        let entry = self.disk.platform.join(&[folder, ".git"]);
        let look = self.disk.ask(move |files| {
            let looked = files.link_stat(&entry);
            looked.is_err_and(|error| DiskError::new(&error, "lstat", &entry).code() == "ENOENT")
        });
        look.await
    }

    /// Folders kept so far, for their mark or as somebody else's.
    #[must_use]
    pub fn kept_count(&self) -> usize {
        self.kept_elsewhere + self.kept_unreadable + self.kept_foreign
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
            ("kept_foreign", json!(self.kept_foreign)),
        ];
        counts
            .into_iter()
            .map(|(name, count)| (name.to_owned(), count))
            .collect()
    }

    /// `None` when git cannot list the worktrees.
    async fn count_listed_by_git(&self, orphans: &[String]) -> Option<usize> {
        let listing = self.git_listing().await?;
        let mut count = 0;
        for name in orphans {
            count += usize::from(self.is_listed(listing, name).await);
        }
        Some(count)
    }

    async fn git_listing(&self) -> Option<&Listing> {
        let listing = self.listing.get_or_init(|| self.list_worktrees());
        listing.await.as_ref()
    }

    async fn list_worktrees(&self) -> Option<Listing> {
        // A failure needs no line of its own: it keeps the stand-ins of a host and says so, and a report says
        // `unknown`. A folder here was already found to have no `.git`, and goes even when a worktree lies
        // further down in it.
        let printed = self.git.list_worktrees(self.project_path).await.ok()?;
        let listed: Vec<String> = parse_worktree_porcelain(&printed)
            .into_iter()
            .map(|worktree| worktree.path)
            .collect();
        if self.git.runs_on_host(self.project_path) {
            return Some(Listing::OnHost(listed));
        }
        let platform = self.disk.platform;
        let root = worktrees_root_for(self.project_path, platform);
        let resolve = self.disk.ask(move |files| {
            let real_path = |path: &String| {
                real_path_or_none(files, platform, path)
                    .or_else(|| moved_path_or_none(files, platform, path, &root))
            };
            listed.iter().filter_map(real_path).collect()
        });
        Some(Listing::Here(resolve.await))
    }

    /// Whether git lists the folder itself.
    async fn is_listed(&self, listing: &Listing, name: &str) -> bool {
        match listing {
            Listing::OnHost(listed) => {
                let end = format!("{WORKTREES_IN_PATH}{name}");
                listed.iter().any(|worktree| worktree.ends_with(&end))
            }
            Listing::Here(listed) => {
                let folder = self.real_folder(name).await;
                folder.is_some_and(|folder| listed.contains(&folder))
            }
        }
    }

    /// Whether a worktree lies further down in the folder, as `git worktree add ../fix/login` puts one in `fix`.
    async fn holds_listed(&self, listing: &Listing, name: &str) -> bool {
        match listing {
            Listing::OnHost(listed) => {
                let part = format!("{WORKTREES_IN_PATH}{name}/");
                listed.iter().any(|worktree| worktree.contains(&part))
            }
            Listing::Here(listed) => {
                let Some(folder) = self.real_folder(name).await else {
                    return false;
                };
                let start = folder + self.disk.platform.separator();
                listed.iter().any(|worktree| worktree.starts_with(&start))
            }
        }
    }

    async fn real_folder(&self, name: &str) -> Option<String> {
        let platform = self.disk.platform;
        let folder = platform.join(&[&worktrees_root_for(self.project_path, platform), name]);
        let look = self
            .disk
            .ask(move |files| real_path_or_none(files, platform, &folder));
        look.await
    }
}

/// The worktrees git lists for the project's repository.
enum Listing {
    /// As the host prints them. The folders here only stand in for the host's, so nothing but the end of a path
    /// can match.
    OnHost(Vec<String>),
    /// With their links resolved, because git prints a real path and a project can be opened through a link.
    Here(Vec<String>),
}

/// The path with its links resolved, or `None` when nothing is there. One that cannot be resolved for another
/// reason stays as it is written. Taken for missing, it would let the sweep move a folder with a worktree in it.
fn real_path_or_none(files: &dyn Files, platform: Platform, path: &str) -> Option<String> {
    files.real_path(path).map_or_else(
        |error| {
            let error = DiskError::new(&error, "realpath", path);
            let is_gone = matches!(error.code(), "ENOENT" | "ENOTDIR");
            (!is_gone).then(|| platform.resolve(&[path]))
        },
        Some,
    )
}

/// Where a worktree that git lists at a path that is gone lies in this project's worktrees folder. Git keeps the
/// old path when a project's folder moved, and lists one made in a container at the container's path.
fn moved_path_or_none(
    files: &dyn Files,
    platform: Platform,
    worktree: &str,
    root: &str,
) -> Option<String> {
    let (_, below) = worktree.rsplit_once(WORKTREES_IN_PATH)?;
    real_path_or_none(files, platform, &platform.join(&[root, below]))
}
