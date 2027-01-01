//! `pending-conversation-expired.ts`: notices of conversations that are gone, kept until their project is shown.

use std::cell::RefCell;
use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_shared_types::{ConversationExpiredNotice, Task};

use crate::app::{Failure, HANDLER_STEP, Reports};
use crate::projects::project_repos::ProjectRepos;

#[derive(Debug, Default)]
pub struct PendingConversationExpired {
    /// By project, then by task, the oldest first.
    pending: RefCell<HashMap<String, IndexMap<String, ConversationExpiredNotice>>>,
}

impl PendingConversationExpired {
    /// `queueConversationExpired`. The last notice of a task counts.
    pub fn queue(&self, notice: ConversationExpiredNotice) {
        let mut pending = self.pending.borrow_mut();
        let of_project = pending.entry(notice.project_id.clone()).or_default();
        of_project.shift_remove(&notice.task_id);
        of_project.insert(notice.task_id.clone(), notice);
    }

    /// `takeConversationExpired`
    pub fn take(&self, project_id: &str) -> Vec<ConversationExpiredNotice> {
        let taken = self.pending.borrow_mut().remove(project_id);
        taken.unwrap_or_default().into_values().collect()
    }

    /// `clearConversationExpired`
    pub fn clear(&self, project_id: &str) {
        self.pending.borrow_mut().remove(project_id);
    }
}

/// `keepNoticesForLiveTasks`: only of tasks the board still has, and that are not archived. Without a board to read,
/// every notice stays.
#[must_use]
pub fn keep_notices_for_live_tasks(
    reports: &dyn Reports,
    repos: &ProjectRepos,
    project_id: Option<&str>,
    notices: Vec<ConversationExpiredNotice>,
) -> Vec<ConversationExpiredNotice> {
    match live_tasks(repos, project_id, &notices) {
        Ok(live) => {
            let mut live = live.into_iter();
            let mut notices = notices;
            notices.retain(|_| live.next() == Some(true));
            notices
        }
        Err(error) => {
            let tags = [("area", "spawn"), ("step", "expired_notice_filter")];
            reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!(
                "[CONVERSATION-EXPIRED] Could not read the board to filter queued notices: {error}"
            );
            notices
        }
    }
}

/// Whether the task of each notice is live.
fn live_tasks(
    repos: &ProjectRepos,
    project_id: Option<&str>,
    notices: &[ConversationExpiredNotice],
) -> Result<Vec<bool>, Failure> {
    let repos = repos.of(project_id)?;
    let tasks = repos.tasks();
    let is_live = |notice: &ConversationExpiredNotice| {
        let task = tasks.get_by_id(&notice.task_id)?;
        let is_archived = |task: &Task| !task.archived_at.as_deref().unwrap_or_default().is_empty();
        Ok(task.is_some_and(|task| !is_archived(&task)))
    };
    notices.iter().map(is_live).collect()
}
