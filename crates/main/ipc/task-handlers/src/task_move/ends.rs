//! A move into a column where no agent runs: To Do, Done, or one that starts none.

use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::analytics::usage::OnboardingMilestone;
use kangentic_db_repositories::resolve_own_session_record;
use kangentic_shared_domain::agent::parse_model_id;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ArtifactsOnDone, Number, SessionRecord, SessionRecordStatus, SuspendedBy, TaskUpdateInput,
};
use kangentic_transition_engine::sessions::session_lifecycle::{QueuedFreshStartFate, SessionRows};
use kangentic_usage_stats::merge_tool_breakdowns;

use super::commit::Moved;
use super::{Move, Planned, filled, short};
use crate::app::{Failure, KeptRepos};

const OWN_MOVE_CALL: &str = "moved its own task";

/// What became of the record of a session that ends.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Settled {
    /// The conversation can go on later.
    Suspended,
    /// It never ran.
    Queued,
    Untouched,
}

/// Whether the session's conversation can go on later.
fn has_conversation(record: &SessionRecord) -> bool {
    filled(record.agent_session_id.as_deref()).is_some()
}

impl Move {
    /// `waitIfOwnAgentSession`: an agent that moves its own task ends its turn first. Answers whether it was so.
    pub(super) async fn wait_if_own_session(&self, moved: &Moved, session_id: &str) -> bool {
        if moved.own_session.as_deref() != Some(session_id) {
            return false;
        }
        let turns = &self.parts.own_turns;
        turns
            .wait(session_id, OWN_MOVE_CALL, Some(self.stop.token.clone()))
            .await;
        true
    }

    pub(super) fn own_record(
        &self,
        moved: &Moved,
        session_id: Option<&str>,
    ) -> Result<Option<SessionRecord>, Failure> {
        self.parts.with_sessions(&moved.project.id, |sessions| {
            resolve_own_session_record(sessions, session_id, &moved.task.id)
        })
    }

    fn latest_record(&self, moved: &Moved) -> Result<Option<SessionRecord>, Failure> {
        self.parts.with_sessions(&moved.project.id, |sessions| {
            sessions.get_latest_for_task(&moved.task.id)
        })
    }

    pub(super) fn mark_suspended(&self, moved: &Moved, record_id: &str) -> Result<(), Failure> {
        let stamps = &*self.parts.repos.stamps;
        self.parts.with_sessions(&moved.project.id, |sessions| {
            SessionRows { sessions, stamps }.mark_suspended(record_id, SuspendedBy::System)
        })?;
        Ok(())
    }

    fn capture_churn(&self, moved: &Moved, record_id: &str) {
        let numbers = &self.parts.numbers;
        numbers.capture_churn(&moved.project, &moved.task, record_id, &moved.base_branch);
    }

    /// Keeps what the session used, and writes down that it is paused. One that waited for its slot never ran.
    pub(super) fn settle_record(
        &self,
        moved: &Moved,
        session_id: &str,
        record: Option<&SessionRecord>,
        captures_churn: bool,
    ) -> Result<Settled, Failure> {
        let Some(record) = record else {
            return Ok(Settled::Untouched);
        };
        let has_run = matches!(
            record.status.known(),
            Some(SessionRecordStatus::Running | SessionRecordStatus::Exited)
        );
        let project_id = &moved.project.id;
        if has_run && has_conversation(record) {
            let numbers = &self.parts.numbers;
            numbers.capture(project_id, session_id, record)?;
            numbers.refine_tokens(project_id, session_id, &record.id);
            numbers.refine_tool_counts(project_id, session_id, &record.id);
            if captures_churn {
                self.capture_churn(moved, &record.id);
            }
            self.mark_suspended(moved, &record.id)?;
            return Ok(Settled::Suspended);
        }
        if record.status == SessionRecordStatus::Queued {
            let (stamps, browser) = (&*self.parts.repos.stamps, &*self.parts.browser);
            self.parts.with_sessions(project_id, |sessions| {
                let rows = SessionRows { sessions, stamps };
                rows.settle_queued(
                    browser,
                    record,
                    SuspendedBy::System,
                    QueuedFreshStartFate::End,
                )
            })?;
            return Ok(Settled::Queued);
        }
        Ok(Settled::Untouched)
    }

    /// Ends the session, and takes it off the task along with `changes`.
    pub(super) async fn end_session(
        &self,
        moved: &Moved,
        session_id: &str,
        changes: TaskUpdateInput,
    ) -> Result<(), Failure> {
        self.parts.sessions.suspend(session_id, None).await?;
        let repos = self.parts.repos.kept(&moved.project.id)?;
        repos.tasks().update(TaskUpdateInput {
            session_id: Some(None),
            ..changes
        })?;
        Ok(())
    }

    fn stop_typing(&self, moved: &Moved) {
        self.parts.keystrokes.cancel(&moved.task.id);
        self.parts.progress.clear(&moved.task.id);
    }

    fn prune_later(&self, moved: &Moved) {
        if let Some(path) = filled(moved.project.path.as_deref()) {
            self.parts.worktrees.schedule_prune(path);
        }
    }

    /// The event that says a task was completed.
    pub(super) fn track_complete(&self, moved: &Moved) -> Result<(), Failure> {
        let task = &moved.task;
        let mut props = UmamiProps::new();
        let mut text = |name: &str, value: Option<&str>| {
            if let Some(value) = filled(value) {
                props.insert(name.to_owned(), value.into());
            }
        };
        text("agent", task.agent.as_deref());
        let latest = self.latest_record(moved)?;
        let model = latest
            .as_ref()
            .and_then(|record| record.model_id.as_deref());
        let model = filled(model).map(|model| parse_model_id(model).base_id);
        text("model", model.as_deref());
        text(
            "permissionMode",
            latest
                .as_ref()
                .and_then(|record| record.permission_mode.as_deref()),
        );
        let summary = self.parts.with_sessions(&moved.project.id, |sessions| {
            sessions.get_summary_for_task(&task.id, &|groups| merge_tool_breakdowns(&groups))
        })?;
        if let Some(summary) = summary {
            let seconds = js::round(summary.duration_ms.get() / 1000.0);
            let cost = js::round(summary.total_cost_usd.get() * 10_000.0) / 10_000.0;
            let numbers = [
                ("durationSeconds", Number::new(seconds)),
                ("costUsd", Number::new(cost)),
                ("inputTokens", summary.total_input_tokens),
                ("outputTokens", summary.total_output_tokens),
                ("toolCalls", summary.tool_call_count),
            ];
            let numbers = numbers.map(|(name, value)| (name.to_owned(), PropValue::from(value)));
            props.extend(numbers);
        }
        self.parts.analytics.track_event("task_complete", props);
        self.parts
            .analytics
            .track_milestone(OnboardingMilestone::FirstTaskComplete);
        Ok(())
    }

    /// Back to To Do: the task starts over, so its sessions, worktree and branch go.
    pub(super) async fn reset(&self, moved: &Moved) -> Result<Planned, Failure> {
        let task = &moved.task;
        self.stop_typing(moved);
        self.parts.sessions.kill_by_task(&task.id)?;
        let keep_shell_panes = filled(task.worktree_path.as_deref()).is_none();
        let signal = self.controller.signal();
        let cleaned = self
            .parts
            .cleanups
            .clean_up(&moved.project, task, signal, keep_shell_panes)
            .await;
        // Once more, because a branch may have been linked to its pull request while the cleanup ran.
        self.forget_pr_link(&moved.project.id, task);
        cleaned?;
        let updated = self
            .parts
            .repos
            .kept(&moved.project.id)?
            .tasks()
            .get_by_id(&task.id)?;
        let short_id = short(&task.id);
        if updated.is_some_and(|task| filled(task.worktree_path.as_deref()).is_some()) {
            tracing::warn!(
                "[TASK_MOVE] Partial cleanup for task {short_id} (moved to To Do, session removed but worktree \
                 directory could not be deleted - will retry on next startup)"
            );
        } else {
            tracing::info!(
                "[TASK_MOVE] Full cleanup for task {short_id} (moved to To Do, session + worktree + branch removed)"
            );
        }
        self.prune_later(moved);
        Ok(moved.settled())
    }

    /// To Done: the conversation is kept, and the worktree goes with everything that ran in it.
    pub(super) async fn complete(&self, moved: &Moved) -> Result<Planned, Failure> {
        let (task, project_id) = (&moved.task, moved.project.id.as_str());
        let parts = &self.parts;
        let short_id = short(&task.id);
        self.stop_typing(moved);
        if let Some(session_id) = moved.session_id() {
            self.wait_if_own_session(moved, session_id).await;
            let record = self.own_record(moved, Some(session_id))?;
            // The churn is counted after everything that writes in the worktree has ended.
            let settled = self.settle_record(moved, session_id, record.as_ref(), false)?;
            let record_id = record
                .as_ref()
                .map(|record| short(&record.id))
                .unwrap_or_default();
            match settled {
                Settled::Suspended => {
                    tracing::info!(
                        "[TASK_MOVE] Suspended session record {record_id} for task {short_id}"
                    );
                }
                Settled::Queued => {
                    tracing::info!(
                        "[TASK_MOVE] Settled queued session record {record_id} for task {short_id}"
                    );
                }
                Settled::Untouched => {}
            }
            self.end_session(moved, session_id, TaskUpdateInput::no_change(&task.id))
                .await?;
        } else if let Some(record) = self.latest_record(moved)?.filter(|record| {
            has_conversation(record)
                && record.session_type != "run_script"
                && record.status == SessionRecordStatus::Exited
        }) {
            self.mark_suspended(moved, &record.id)?;
            let record_id = short(&record.id);
            tracing::info!("[TASK_MOVE] Preserved exited session {record_id} for future resume");
        }
        let belongings = &parts.belongings;
        belongings.end_design_agent(project_id, &task.id).await?;
        belongings.close_windows(project_id, &task.id);
        belongings.end_shell_panes(&task.id).await?;
        let signal = self.controller.signal();
        let reaped = parts.cleanups.reap(&moved.project, task, signal).await?;
        let reap_left_running = reaped.tasks_left_running_in_worktree.contains(&task.id);
        if let Some(record) = self.own_record(moved, task.session_id.as_deref())? {
            self.capture_churn(moved, &record.id);
        }
        if filled(task.worktree_path.as_deref()).is_some() {
            self.delete_worktree(moved, reap_left_running).await?;
        }
        {
            let repos = parts.repos.kept(project_id)?;
            let tasks = repos.tasks();
            if tasks.get_by_id(&task.id)?.is_some() {
                tasks.set_worktree_skip_reason(&task.id, None)?;
            }
        }
        let config = match filled(moved.project.path.as_deref()) {
            Some(path) => parts.settings.effective(path),
            None => parts.settings.global(),
        };
        if config
            .artifacts
            .as_ref()
            .is_some_and(|artifacts| artifacts.on_done == Some(ArtifactsOnDone::Delete.into()))
        {
            belongings.remove_artifacts(&moved.project, &task.id);
        }
        Ok(moved.settled())
    }

    async fn delete_worktree(&self, moved: &Moved, reap_left_running: bool) -> Result<(), Failure> {
        let task = &moved.task;
        let cleanups = &self.parts.cleanups;
        let deleting = cleanups.delete_worktree(&moved.project, task, reap_left_running);
        let short_id = short(&task.id);
        if deleting.await? {
            tracing::info!(
                "[TASK_MOVE] Deleted worktree for task {short_id} (moved to Done; branch + session preserved)"
            );
        } else {
            tracing::warn!(
                "[TASK_MOVE] Partial worktree delete for task {short_id} (moved to Done; directory could not be \
                 deleted - will retry shortly, then on next startup)"
            );
            cleanups.retry_removal(moved.project.path.as_deref(), &task.id, reap_left_running);
        }
        self.prune_later(moved);
        Ok(())
    }

    /// To a column that starts no agent: the one that runs is paused there.
    pub(super) async fn park(&self, moved: &Moved) -> Result<Planned, Failure> {
        let task = &moved.task;
        let short_id = short(&task.id);
        self.stop_typing(moved);
        if let Some(session_id) = moved.session_id() {
            self.wait_if_own_session(moved, session_id).await;
            let record = self.own_record(moved, Some(session_id))?;
            self.settle_record(moved, session_id, record.as_ref(), true)?;
            self.end_session(moved, session_id, TaskUpdateInput::no_change(&task.id))
                .await?;
            tracing::info!(
                "[TASK_MOVE] Suspended session for task {short_id} (target column has auto_spawn=false)"
            );
        } else if let Some(record) = self.latest_record(moved)? {
            let stamps = &*self.parts.repos.stamps;
            let has_ended = self.parts.with_sessions(&moved.project.id, |sessions| {
                SessionRows { sessions, stamps }.end_kept_fresh_start(&record)
            })?;
            if has_ended {
                let record_id = short(&record.id);
                tracing::info!(
                    "[TASK_MOVE] Ended kept fresh start {record_id} for task {short_id} (target column has \
                     auto_spawn=false)"
                );
            }
        }
        Ok(moved.settled())
    }
}
