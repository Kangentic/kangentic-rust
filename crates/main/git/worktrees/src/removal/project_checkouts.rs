//! Every checkout that goes with a project's `.kangentic/` folder, and what would be lost with each. An agent that wants
//! to delete a project is refused on it.
//!
//! A folder that cannot be listed is a failure and never "none": whoever asks deletes what was not named.

use futures_util::future::join_all;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::paths::is_same_path;
pub use kangentic_git_core::worktree::worktree_head::CheckoutLoss;

use super::project_ownership::set_aside::SetAsideKind;
use crate::create::spare_worktree::is_spare_worktree_folder;
use crate::disk::{DiskError, DiskResult, WorktreeDisk};
use crate::worktrees::Worktrees;

/// A checkout of a project on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCheckout {
    pub folder: String,
    pub loss: CheckoutLoss,
}

/// An empty folder is what a removal leaves while a program still holds it, and is no checkout.
fn holds_anything(disk: &dyn WorktreeDisk, folder: &str) -> DiskResult<bool> {
    let entries = disk.entries_in(folder);
    let entries = entries.map_err(|error| DiskError::new(&error, "scandir", folder))?;
    Ok(!entries.is_empty())
}

impl Worktrees {
    /// The worktrees the project's tasks name (`recorded`), and the ones on disk that no task does, such as one that an
    /// agent made by hand or one that the sweep set aside. A spare one holds nobody's work.
    ///
    /// # Errors
    /// When one of the folders is there and cannot be listed.
    pub async fn project_checkouts(
        &self,
        project_path: &str,
        recorded: Vec<String>,
    ) -> DiskResult<Vec<ProjectCheckout>> {
        let folders = self.checkout_folders(project_path, recorded).await?;
        let read = folders.into_iter().map(|folder| async move {
            let loss = self.git().read_checkout_loss(&folder).await;
            ProjectCheckout { folder, loss }
        });
        Ok(join_all(read).await)
    }

    async fn checkout_folders(
        &self,
        project_path: &str,
        recorded: Vec<String>,
    ) -> DiskResult<Vec<String>> {
        let platform = self.platform();
        let project = project_path.to_owned();
        let roots = [
            platform.join(&[project_path, ".kangentic", "worktrees"]),
            self.set_aside_root_for(project_path, SetAsideKind::Worktrees),
        ];
        self.on_disk(move |disk| {
            // It may be on a drive that is not plugged in. So its worktrees are unread, and not absent.
            if !disk.exists(&project) {
                return Ok(recorded);
            }
            let mut folders = Vec::new();
            for root in roots {
                let entries = match disk.entries_in(&root) {
                    Ok(entries) => entries,
                    Err(error) => {
                        let error = DiskError::new(&error, "scandir", &root);
                        if error.is("ENOENT") {
                            continue;
                        }
                        return Err(error);
                    }
                };
                for (name, kind) in entries {
                    let folder = platform.join(&[&root, &name]);
                    if kind == EntryKind::Directory
                        && !is_spare_worktree_folder(&name)
                        && holds_anything(disk, &folder)?
                    {
                        folders.push(folder);
                    }
                }
            }
            let listed = folders.len();
            for folder in recorded {
                let is_listed = folders[..listed]
                    .iter()
                    .any(|known| is_same_path(known, &folder, platform));
                if !is_listed && disk.exists(&folder) && holds_anything(disk, &folder)? {
                    folders.push(folder);
                }
            }
            Ok(folders)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        FaultyDisk, Repository, TempFolder, fake_worktrees, git_in, real_worktrees,
    };

    async fn named(
        worktrees: &Worktrees,
        project: &str,
        recorded: &[String],
    ) -> DiskResult<Vec<(String, CheckoutLoss)>> {
        let found = worktrees
            .project_checkouts(project, recorded.to_vec())
            .await?;
        let platform = worktrees.platform();
        let mut named: Vec<(String, CheckoutLoss)> = found
            .into_iter()
            .map(|checkout| {
                (
                    platform.basename(&checkout.folder).to_owned(),
                    checkout.loss,
                )
            })
            .collect();
        named.sort_by(|left, right| left.0.cmp(&right.0));
        Ok(named)
    }

    fn expect(rows: &[(&str, CheckoutLoss)]) -> Vec<(String, CheckoutLoss)> {
        rows.iter()
            .map(|(name, loss)| ((*name).to_owned(), *loss))
            .collect()
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn finds_each_checkout_with_what_is_only_there() {
        let repository = Repository::new();
        repository.commit_file("base");
        let (project, elsewhere) = (repository.path(), TempFolder::new());
        let below = |name: &str| format!("{project}/.kangentic/{name}");
        let add = |branch: &str, folder: &str| {
            repository.git(&["worktree", "add", "-q", "-b", branch, folder]);
        };
        add("one", &below("worktrees/1"));
        add("by-hand", &below("worktrees/größe plan"));
        add("aside", &below("set-aside/worktrees/2-t-x"));
        add("far", &elsewhere.at("far"));
        add("far-and-clean", &elsewhere.at("clean"));
        for folder in [
            below("worktrees/größe plan"),
            below("set-aside/worktrees/2-t-x"),
        ] {
            std::fs::write(format!("{folder}/note.txt"), "only here").unwrap();
        }
        let far = elsewhere.at("far");
        git_in(&far, &["checkout", "-q", "--detach"]);
        git_in(&far, &["commit", "-q", "--allow-empty", "-m", "only here"]);
        // What a removal left behind, a file, and a folder that is no checkout.
        std::fs::create_dir_all(below("worktrees/empty")).unwrap();
        std::fs::write(below("worktrees/a-file"), "x").unwrap();
        std::fs::create_dir_all(below("worktrees/plain/src")).unwrap();

        // One of them is named twice, and another is gone.
        let recorded = [
            below("worktrees/1"),
            far,
            elsewhere.at("clean"),
            elsewhere.at("gone"),
        ];
        let found = named(&real_worktrees(), &project, &recorded).await;
        assert_eq!(
            found.unwrap(),
            expect(&[
                ("1", CheckoutLoss::Nothing),
                ("2-t-x", CheckoutLoss::UncommittedFiles),
                ("clean", CheckoutLoss::Nothing),
                ("far", CheckoutLoss::CommitsOnNoBranch),
                ("größe plan", CheckoutLoss::UncommittedFiles),
                ("plain", CheckoutLoss::Unreadable),
            ])
        );
    }

    // runs-here: it starts only git, in folders of its own.
    #[tokio::test]
    async fn a_project_that_is_not_there_has_its_worktrees_unread() {
        let folder = TempFolder::new();
        let recorded = [folder.at("project/.kangentic/worktrees/1")];
        let found = named(&real_worktrees(), &folder.at("project"), &recorded).await;
        assert_eq!(found.unwrap(), expect(&[("1", CheckoutLoss::Unreadable)]));
        // One that never had a worktree has none.
        folder.make_folder("bare");
        let found = named(&real_worktrees(), &folder.at("bare"), &[]).await;
        assert_eq!(found.unwrap(), []);
    }

    #[tokio::test]
    async fn a_spare_worktree_counts_for_nobody_and_a_failed_look_for_none_found() {
        let folder = TempFolder::new();
        folder.write("project/.kangentic/worktrees/spare_0a1b2c3d/file", "x");
        folder.make_folder("project/.kangentic/worktrees/1");
        folder.write("project/.kangentic/worktrees/1/file", "x");
        let disk = FaultyDisk::default();
        let fake = fake_worktrees(disk.clone());
        let project = folder.at("project");
        let folders = async || fake.worktrees.checkout_folders(&project, Vec::new()).await;
        let found = folders().await.unwrap();
        assert_eq!(found.len(), 1, "{found:?}");

        for part in ["worktrees", "1"] {
            disk.fail_always("scandir", part, "EACCES");
            assert!(folders().await.unwrap_err().is("EACCES"), "{part}");
            disk.heal();
        }
        assert_eq!(folders().await.unwrap(), found);
    }
}
