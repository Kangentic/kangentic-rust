//! `remove-folder-within-budget.ts`: the folder of a project that was deleted.

use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::error::WorktreeError;
use crate::removal::removed_worktrees::While;
use crate::removal::rm_with_retry::{remove_until_deadline, retry_delays};
use crate::worktrees::Worktrees;

const FOLDER_REMOVAL_BUDGET: Duration = Duration::from_secs(30);

impl Worktrees {
    /// `removeFolderWithinBudget(folder, signal)`: deletes it, again while another program holds something in
    /// it. No link is entered, not even one that is made meanwhile. When it is called off, or the app closes,
    /// it ends well with the rest still there.
    ///
    /// # Errors
    /// With the last try's error, when the time is over.
    pub async fn remove_folder_within_budget(
        &self,
        folder: &str,
        signal: Option<&CancellationToken>,
    ) -> Result<(), WorktreeError> {
        let is_called_off =
            || signal.is_some_and(CancellationToken::is_cancelled) || self.is_shutting_down();
        let watch = While(|| !is_called_off());
        let pass = || async {
            let deletion = self.delete_tree_without_following_links(folder, &watch);
            deletion.await.map(|_| ())
        };
        let removal =
            remove_until_deadline(folder, retry_delays(), FOLDER_REMOVAL_BUDGET, pass, signal);
        match removal.await {
            Err(_) if is_called_off() => Ok(()),
            Err(WorktreeError::RemovalTimeout(timeout)) => Err(timeout
                .cause
                .clone()
                .map_or(WorktreeError::RemovalTimeout(timeout), WorktreeError::from)),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::LinkKind;
    use crate::test_support::{FaultyDisk, TempFolder, fake_worktrees, make_link};
    use tokio::time::Instant;

    fn project() -> TempFolder {
        let folder = TempFolder::new();
        folder.write("live/kept.txt", "kept");
        for number in 0..20 {
            folder.write(&format!("project/src/{number:02}.txt"), "x");
        }
        folder.set_read_only("project/src/00.txt");
        make_link(&folder, "live", "project/link", LinkKind::Junction);
        folder
    }

    #[tokio::test]
    async fn removes_the_folder_and_not_what_a_link_points_at() {
        let folder = project();
        let fake = fake_worktrees(FaultyDisk::default());
        let path = folder.at("project");
        fake.worktrees
            .remove_folder_within_budget(&path, None)
            .await
            .unwrap();
        assert!(!folder.exists("project") && folder.exists("live/kept.txt"));
    }

    #[tokio::test]
    async fn stops_when_nobody_waits_for_it() {
        let folder = project();
        let disk = FaultyDisk::default();
        let signal = CancellationToken::new();
        let stops = signal.clone();
        disk.on("unlink", ".txt", move || stops.cancel());
        let fake = fake_worktrees(disk);
        let path = folder.at("project");
        let removal = fake
            .worktrees
            .remove_folder_within_budget(&path, Some(&signal));
        removal.await.unwrap();
        assert_eq!(folder.names_in("project/src").len(), 12);
    }

    #[tokio::test(start_paused = true)]
    async fn fails_as_the_last_try_did_when_the_time_is_over() {
        let folder = project();
        let disk = FaultyDisk::default();
        disk.fail_always("unlink", "07.txt", "ENAMETOOLONG");
        let fake = fake_worktrees(disk);
        let path = folder.at("project");
        let started = Instant::now();
        let removal = fake.worktrees.remove_folder_within_budget(&path, None);
        let error = removal.await.unwrap_err();
        assert!(matches!(&error, WorktreeError::Disk(error) if error.code() == "ENAMETOOLONG"));
        assert_eq!(started.elapsed(), Duration::from_millis(29_700));
        // Closing the app is no failure.
        fake.reports.set_shutting_down(true);
        let removal = fake.worktrees.remove_folder_within_budget(&path, None);
        removal.await.unwrap();
        assert!(folder.exists("project"));
    }

    #[tokio::test(start_paused = true)]
    async fn ends_well_when_it_is_called_off_between_two_tries() {
        let folder = project();
        let disk = FaultyDisk::default();
        disk.fail_always("unlink", "07.txt", "ENAMETOOLONG");
        let fake = fake_worktrees(disk);
        let path = folder.at("project");
        let signal = CancellationToken::new();
        let started = Instant::now();
        let removal = fake
            .worktrees
            .remove_folder_within_budget(&path, Some(&signal));
        let (removed, ()) = tokio::join!(removal, async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            signal.cancel();
        });
        removed.unwrap();
        assert_eq!(started.elapsed(), Duration::from_secs(1));
        assert!(folder.exists("project/src/07.txt") && folder.exists("live/kept.txt"));
    }
}
