//! `resume-miss.ts`: what becomes of a resume whose CLI said that there is no such conversation.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_remote_hosts::hosting::record_host::host_of_record;
use kangentic_shared_domain::js;
use kangentic_transition_engine::resume::resume_conversation_guard::{
    Lineage, resolve_resume_lineage,
};
use kangentic_transition_engine::sessions::session_disk::SessionDisk;

use crate::app::{Agents, Failure, HANDLER_STEP, Reports, Sessions, TaskLocks};
use crate::projects::project_repos::ProjectRepos;

/// What the launch of a session printed last.
pub trait LaunchOutputs {
    /// Whether `launchOutputClass(sessionId)` is `conversation_missing`. It waits for the output to be read.
    fn is_conversation_missing(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>>;
}

/// `ResumeMissOutcome`, which decides whether the launch is tried again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeMissOutcome {
    /// The next start is a new conversation.
    Marked,
    /// The same resume would get the same answer.
    LeftUnmarked,
    /// The next resume asks the host itself.
    HostRetry,
    /// Nothing to say about this launch.
    NotAMiss,
}

/// The launch that failed.
#[derive(Debug, Clone, Copy)]
pub struct FailedResume<'a> {
    pub session_id: &'a str,
    pub task_id: &'a str,
    pub project_id: &'a str,
}

#[derive(Clone)]
pub struct ResumeMisses {
    pub sessions: Rc<dyn Sessions>,
    pub outputs: Rc<dyn LaunchOutputs>,
    pub agents: Rc<dyn Agents>,
    pub repos: ProjectRepos,
    pub locks: Rc<dyn TaskLocks>,
    pub disk: SessionDisk,
    pub reports: Rc<dyn Reports>,
}

impl ResumeMisses {
    /// `markResumeMiss`. A conversation that never had a turn is marked as a launch that failed, and one whose
    /// transcripts are all gone as missing. It never fails, because the caller's retry waits for it.
    pub async fn mark(&self, failed: FailedResume<'_>) -> ResumeMissOutcome {
        self.judge(failed).await.unwrap_or_else(|error| {
            let tags = [("area", "session_resume"), ("step", "resume_miss_mark")];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!(
                "[AGENT-LAUNCH] Could not mark a resume that found no conversation: {error}"
            );
            ResumeMissOutcome::NotAMiss
        })
    }

    async fn judge(&self, failed: FailedResume<'_>) -> Result<ResumeMissOutcome, Failure> {
        let FailedResume {
            session_id,
            task_id,
            project_id,
        } = failed;
        if !self.outputs.is_conversation_missing(session_id).await? {
            return Ok(ResumeMissOutcome::NotAMiss);
        }
        let agent_name = self.sessions.agent_name(session_id);
        let agent = agent_name
            .filter(|name| !name.is_empty())
            .and_then(|name| self.agents.get(&name));
        let project = self.repos.projects.get(project_id)?;

        let _lock = self.locks.lock(task_id).await;
        drop(self.repos.of(Some(project_id))?);
        let rows = self.repos.rows(project_id);
        let latest = rows.sessions(|sessions| sessions.get_latest_for_task(task_id))?;
        // A newer one means that a person started the task meanwhile.
        let Some(latest) = latest.filter(|latest| latest.id == session_id) else {
            return Ok(ResumeMissOutcome::NotAMiss);
        };
        if host_of_record(latest.cli_target.as_deref()).is_some_and(|host_id| !host_id.is_empty()) {
            return Ok(ResumeMissOutcome::HostRetry);
        }
        let project_path = project
            .map(|project| project.path)
            .filter(|path| !path.is_empty());
        let agent_session_id = latest.agent_session_id.filter(|id| !id.is_empty());
        let (Some(agent), Some(project_path), Some(agent_session_id)) =
            (agent, project_path, agent_session_id)
        else {
            return Ok(ResumeMissOutcome::LeftUnmarked);
        };
        let records = rows.sessions(|sessions| sessions.list_for_task_newest_first(task_id))?;
        let records = resolve_resume_lineage(&records, Some(session_id), &agent_session_id).lineage;
        let lineage = Lineage {
            agent: &*agent,
            disk: &self.disk,
            agent_session_id: &agent_session_id,
            records: &records,
            project_path: &project_path,
        };
        let session = js::first_units(session_id, 8);
        if !lineage.had_turns().await {
            rows.sessions(|sessions| sessions.mark_launch_failed(session_id))?;
            tracing::info!(
                "[AGENT-LAUNCH] session={session} resume found no conversation and the lineage has no turns, so the next start is fresh"
            );
            return Ok(ResumeMissOutcome::Marked);
        }
        if !lineage.transcripts_are_missing().await {
            tracing::info!(
                "[AGENT-LAUNCH] session={session} resume found no conversation and the lineage has turns, so it stays unmarked and is not retried"
            );
            return Ok(ResumeMissOutcome::LeftUnmarked);
        }
        rows.sessions(|sessions| sessions.mark_conversation_missing(session_id))?;
        tracing::info!(
            "[AGENT-LAUNCH] session={session} resume found no conversation and its transcript is gone, so the next start is fresh with a recap"
        );
        Ok(ResumeMissOutcome::Marked)
    }
}

impl fmt::Debug for ResumeMisses {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResumeMisses")
            .finish_non_exhaustive()
    }
}
