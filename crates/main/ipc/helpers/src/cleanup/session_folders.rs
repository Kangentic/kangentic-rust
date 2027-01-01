//! `session-folders.ts`: the folders of sessions that are over.

use std::collections::HashSet;
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, join_all};
use kangentic_agent_common::Platform;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_shared_types::SessionStatus;

use crate::app::{Failure, Sessions};

/// Removes a folder with all that is in it.
pub trait FolderRemoval {
    /// Five more tries for an entry that is in use, each 100 ms later than the one before. A folder that is not
    /// there is no failure.
    fn remove(&self, folder: String) -> LocalBoxFuture<'_, Result<(), Failure>>;
}

impl FolderRemoval for Worktrees {
    fn remove(&self, folder: String) -> LocalBoxFuture<'_, Result<(), Failure>> {
        let options = RemoveWithRetryOptions {
            delays: vec![Duration::ZERO],
            inner_max_retries: 5,
            inner_retry_delay: Duration::from_millis(100),
            budget: None,
        };
        Box::pin(async move { Ok(self.remove_with_retry(&folder, &options).await?) })
    }
}

/// `removeSessionFolders`. A session that runs or waits keeps its folder.
pub async fn remove_session_folders(
    platform: Platform,
    removal: &dyn FolderRemoval,
    sessions: &dyn Sessions,
    project_path: &str,
    session_ids: &[String],
) {
    if session_ids.is_empty() {
        return;
    }
    let live: HashSet<String> = sessions
        .list()
        .into_iter()
        .filter(|session| {
            matches!(
                session.status,
                SessionStatus::Running | SessionStatus::Queued
            )
        })
        .map(|session| session.id)
        .collect();
    let over = session_ids
        .iter()
        .filter(|session_id| !live.contains(*session_id));
    join_all(over.map(async |session_id| {
        let folder = platform.join(&[project_path, ".kangentic", "sessions", session_id]);
        if let Err(error) = removal.remove(folder.clone()).await {
            tracing::warn!("[CLEANUP] Failed to remove session dir {folder}: {error}");
        }
    }))
    .await;
}
