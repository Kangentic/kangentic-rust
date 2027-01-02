//! `set-aside.ts`: where the sweep puts what no row names. That is a guess, and such a folder can hold work with
//! no other copy, so it stays there for two weeks.

use kangentic_mobile_bridge_relay::uploads::sweep::TreeDeletion;

use super::VerifiedOwnership;
use crate::removal::removed_worktrees::{While, aside_time_of};
use crate::worktrees::Worktrees;

/// `SET_ASIDE_RETENTION_MS`
pub const SET_ASIDE_RETENTION_MS: i64 = 14 * 24 * 60 * 60 * 1000;

/// What is set aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetAsideKind {
    Worktrees,
    Tasks,
    Artifacts,
}

impl SetAsideKind {
    const ALL: [Self; 3] = [Self::Worktrees, Self::Tasks, Self::Artifacts];

    const fn folder(self) -> &'static str {
        match self {
            Self::Worktrees => "worktrees",
            Self::Tasks => "tasks",
            Self::Artifacts => "artifacts",
        }
    }
}

impl Worktrees {
    pub(crate) fn set_aside_root_for(&self, project_path: &str, kind: SetAsideKind) -> String {
        self.platform()
            .join(&[project_path, ".kangentic", "set-aside", kind.folder()])
    }

    /// `moveIntoSetAside(projectPath, kind, folderPath)`: where it is now, or `None` when a program holds it.
    /// Then nothing changed, and the caller leaves it there.
    pub async fn move_into_set_aside(
        &self,
        project_path: &str,
        kind: SetAsideKind,
        folder_path: &str,
    ) -> Option<String> {
        let root = self.set_aside_root_for(project_path, kind);
        self.move_into_folder_with_unique_name(&root, folder_path)
            .await
            .inspect_err(|error| {
                let name = self.platform().basename(folder_path);
                let code = error.code();
                tracing::warn!("[SET_ASIDE] Could not move {name} aside (code={code}): {error}");
            })
            .ok()
    }

    /// `purgeExpiredSetAside(ownership, nowMs)`: deletes what was set aside too long ago, and says how many.
    /// The time is in the name. A name without one is not this app's, and stays.
    pub async fn purge_expired_set_aside(
        &self,
        ownership: &VerifiedOwnership,
        now_ms: i64,
    ) -> usize {
        let platform = self.platform();
        let mut purged = 0;
        for kind in SetAsideKind::ALL {
            let root = self.set_aside_root_for(ownership.project_path(), kind);
            let folder = root.clone();
            let names = self
                .on_disk(move |disk| disk.readdir(&folder, platform))
                .await;
            for name in names.unwrap_or_default() {
                if self.is_shutting_down() {
                    return purged;
                }
                let is_expired = aside_time_of(&name)
                    .is_some_and(|time| now_ms - time >= SET_ASIDE_RETENTION_MS);
                if !is_expired {
                    continue;
                }
                let watch = While(|| !self.is_shutting_down());
                let path = platform.join(&[&root, &name]);
                match self
                    .delete_tree_without_following_links(&path, &watch)
                    .await
                {
                    Ok(TreeDeletion::Deleted) => purged += 1,
                    Ok(TreeDeletion::Stopped) => {}
                    Err(error) => tracing::warn!("[SET_ASIDE] Could not delete {name}: {error}"),
                }
            }
        }
        purged
    }
}

#[cfg(test)]
mod tests {
    use super::super::grant_ownership;
    use super::*;
    use crate::disk::LinkKind;
    use crate::test_support::{FaultyDisk, TempFolder, fake_worktrees, make_link};
    use std::sync::Arc;

    #[tokio::test]
    async fn keeps_what_was_set_aside_for_two_weeks() {
        const NOW: i64 = 1_790_000_000_000;
        let folder = TempFolder::new();
        let disk = FaultyDisk::default();
        let fake = fake_worktrees(disk.clone());
        let project = folder.path();
        fake.clock.advance(NOW);
        folder.write("live/kept.txt", "kept");
        for kind in SetAsideKind::ALL {
            folder.write("orphan/work.txt", "work");
            make_link(&folder, "live", "orphan/link", LinkKind::Junction);
            let orphan = folder.at("orphan");
            let moved = fake
                .worktrees
                .move_into_set_aside(&project, kind, &orphan)
                .await;
            assert!(
                moved
                    .unwrap()
                    .starts_with(&folder.at(".kangentic/set-aside"))
            );
        }
        folder.write(".kangentic/set-aside/tasks/by-hand/work.txt", "work");
        let ownership = grant_ownership(&project);
        let purge = |after: i64| {
            let worktrees = &fake.worktrees;
            worktrees.purge_expired_set_aside(&ownership, NOW + after)
        };
        assert_eq!(purge(SET_ASIDE_RETENTION_MS - 1).await, 0);
        fake.reports.set_shutting_down(true);
        assert_eq!(purge(SET_ASIDE_RETENTION_MS).await, 0);
        fake.reports.set_shutting_down(false);
        assert_eq!(folder.names_in(".kangentic/set-aside/tasks").len(), 2);
        // One that will not go is no reason to give up on the others.
        disk.fail_times("unlink", "work.txt", "ENAMETOOLONG", 1);
        assert_eq!(purge(SET_ASIDE_RETENTION_MS).await, 2);
        assert_eq!(purge(SET_ASIDE_RETENTION_MS).await, 1);
        assert_eq!(folder.names_in(".kangentic/set-aside/tasks"), ["by-hand"]);
        assert!(folder.exists("live/kept.txt"));
        // One that is held stays where it is.
        folder.write("orphan/work.txt", "work");
        disk.fail_always("rename", "orphan", "EBUSY");
        let orphan = folder.at("orphan");
        let moved = fake
            .worktrees
            .move_into_set_aside(&project, SetAsideKind::Tasks, &orphan);
        assert_eq!(moved.await, None);
        assert!(folder.exists("orphan/work.txt"));
    }

    #[tokio::test]
    async fn a_purge_that_the_end_of_the_app_stops_counts_nothing_and_goes_no_further() {
        let folder = TempFolder::new();
        let disk = FaultyDisk::default();
        let fake = fake_worktrees(disk.clone());
        let project = folder.path();
        let now = 1_790_000_000_000;
        fake.clock.advance(now);
        for kind in [SetAsideKind::Worktrees, SetAsideKind::Tasks] {
            for number in 0..20 {
                folder.write(&format!("orphan/{number:02}.txt"), "work");
            }
            let orphan = folder.at("orphan");
            let moved = fake
                .worktrees
                .move_into_set_aside(&project, kind, &orphan)
                .await;
            assert!(moved.is_some());
        }
        let files_in = |kind: &str| {
            let root = format!(".kangentic/set-aside/{kind}");
            let copy = folder.names_in(&root).remove(0);
            folder.names_in(&format!("{root}/{copy}")).len()
        };
        let reports = Arc::clone(&fake.reports);
        disk.on("unlink", ".txt", move || reports.set_shutting_down(true));
        let ownership = grant_ownership(&project);
        let purge = || {
            let worktrees = &fake.worktrees;
            worktrees.purge_expired_set_aside(&ownership, now + SET_ASIDE_RETENTION_MS)
        };
        assert_eq!(purge().await, 0);
        // One batch of 8 was on its way.
        assert_eq!((files_in("worktrees"), files_in("tasks")), (12, 20));
        fake.reports.set_shutting_down(false);
        assert_eq!(purge().await, 2);
    }

    /// These go in one step, so the delete itself never asks whether the app closes.
    #[tokio::test]
    async fn a_purge_while_the_app_closes_leaves_what_goes_in_one_step() {
        let folder = TempFolder::new();
        let fake = fake_worktrees(FaultyDisk::default());
        let project = folder.path();
        let now = 1_790_000_000_000;
        fake.clock.advance(now);
        folder.write("live/kept.txt", "kept");
        folder.make_folder("empty");
        folder.write("file", "work");
        make_link(&folder, "live", "link", LinkKind::Junction);
        for name in ["empty", "file", "link"] {
            let orphan = folder.at(name);
            let moved = fake
                .worktrees
                .move_into_set_aside(&project, SetAsideKind::Tasks, &orphan)
                .await;
            assert!(moved.is_some(), "{name}");
        }
        let ownership = grant_ownership(&project);
        let purge = || {
            let worktrees = &fake.worktrees;
            worktrees.purge_expired_set_aside(&ownership, now + SET_ASIDE_RETENTION_MS)
        };
        fake.reports.set_shutting_down(true);
        assert_eq!(purge().await, 0);
        assert_eq!(folder.names_in(".kangentic/set-aside/tasks").len(), 3);
        fake.reports.set_shutting_down(false);
        assert_eq!(purge().await, 3);
        assert!(folder.exists("live/kept.txt"));
    }
}
