//! What the starts and the rows ask of the app, given by the crates that have it.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_launch::board_prompts::PromptVarsHost;
use kangentic_agent_launch::prompt::{
    ExpiredConversationRecapInput, TaskVarsInput, TemplateVars, WorkflowXmlInput,
    build_expired_conversation_recap, resolve_task_template_vars,
};
use kangentic_agent_mcp_http::request::caller_url::append_caller_session;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::turn_end::{
    RecapKind, RecapTurns, TurnOfSession, TurnReader, TypedMessages,
};
use kangentic_git_core::Git;
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_shared_types::{ConversationExpiredNotice, Task};
use kangentic_transition_engine::resume::expired_recap_sources::{ExpiredRecapSources, GitRuns};
use kangentic_transition_engine::transition_engine::StartApp;

use super::engine::StartApps;
use crate::worktrees::task_git::notices::SpawnNotices;

/// `readSessionFinalReply`
pub trait FinalReplies {
    /// The agent's last message of the turn. `None` when it said nothing, and when it cannot be read.
    fn read(&self, turn: TurnOfSession, timeout_ms: f64)
    -> LocalBoxFuture<'static, Option<String>>;
}

impl FinalReplies for Rc<TurnReader> {
    fn read(
        &self,
        turn: TurnOfSession,
        timeout_ms: f64,
    ) -> LocalBoxFuture<'static, Option<String>> {
        let reader = self.clone();
        Box::pin(async move { Some(reader.final_reply(&turn, timeout_ms).await.ok()??.text) })
    }
}

/// Git, for what a start asks of it: the commit a folder is at, and what a recap says of the branch.
pub trait StartGit: GitRuns + Clone + 'static {
    /// `readWorktreeHead(cwd).sha`
    fn head<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, Option<String>>;
}

impl StartGit for Git {
    fn head<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, Option<String>> {
        Box::pin(async move { self.read_worktree_head(folder).await.sha })
    }
}

/// The app around the starts of agents. `Host` says what the variables of a prompt stand for.
pub struct AppStarts<Host, Runs = Git> {
    pub host: Rc<Host>,
    /// The retrieval worker, for the summary of a conversation that is gone.
    pub worker: Arc<dyn RetrievalCalls>,
    pub git: Runs,
    pub notices: Rc<SpawnNotices>,
    pub recaps: Rc<RecapTurns>,
    pub typed: Rc<TypedMessages>,
}

impl<Host, Runs: Clone> Clone for AppStarts<Host, Runs> {
    fn clone(&self) -> Self {
        Self {
            host: self.host.clone(),
            worker: self.worker.clone(),
            git: self.git.clone(),
            notices: self.notices.clone(),
            recaps: self.recaps.clone(),
            typed: self.typed.clone(),
        }
    }
}

impl<Host, Runs> fmt::Debug for AppStarts<Host, Runs> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppStarts").finish_non_exhaustive()
    }
}

impl<Host: PromptVarsHost + 'static, Runs: StartGit> StartApps for AppStarts<Host, Runs> {
    fn of(&self, project_id: &str) -> Rc<dyn StartApp> {
        Rc::new(ProjectStarts {
            app: self.clone(),
            project_id: project_id.to_owned(),
        })
    }
}

struct ProjectStarts<Host, Runs> {
    app: AppStarts<Host, Runs>,
    project_id: String,
}

impl<Host: PromptVarsHost, Runs: StartGit> StartApp for ProjectStarts<Host, Runs> {
    fn template_vars(&self, input: &TaskVarsInput<'_>) -> TemplateVars {
        resolve_task_template_vars(input, &*self.app.host)
    }

    fn workflow_facts(&self, task: &Task, project_id: &str) -> Option<WorkflowXmlInput> {
        self.app.host.workflow_facts(task, project_id)
    }

    fn dev_port(&self, task_id: &str) -> Option<u16> {
        self.app.host.dev_port(task_id)
    }

    fn expired_recap<'a>(
        &'a self,
        input: &'a ExpiredConversationRecapInput,
    ) -> LocalBoxFuture<'a, String> {
        let (worker, git) = (self.app.worker.clone(), self.app.git.clone());
        let sources = ExpiredRecapSources::new(worker, git, self.project_id.clone());
        Box::pin(async move { build_expired_conversation_recap(input, &sources).await })
    }

    fn start_head<'a>(
        &'a self,
        cwd: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        Box::pin(async move { Ok(self.app.git.head(cwd).await) })
    }

    fn conversation_expired(&self, notice: ConversationExpiredNotice) {
        self.app.notices.conversation_expired(&notice);
    }

    fn note_typed(&self, project_id: &str, session_id: &str, text: &str) {
        self.app
            .typed
            .record_in_project(project_id, session_id, text);
    }

    fn mark_recap(&self, session_id: &str) {
        self.app.recaps.mark(session_id, RecapKind::Expired);
    }

    fn caller_url(&self, server_url: Option<&str>, session_id: &str) -> Option<String> {
        append_caller_session(server_url, session_id)
    }
}
