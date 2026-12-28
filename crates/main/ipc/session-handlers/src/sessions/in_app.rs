//! What the app gives the messages about sessions. Each is as thin as it can be, so that a decision is never made
//! here.

use std::error::Error;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_accounts::accounts::AccountsOfApp;
use kangentic_accounts::service::note_launch_not_signed_in;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_common::terminal_links::link_path_service::{
    LinkPathDependencies, present_link_paths, reveal_link_path,
};
use kangentic_agent_common::terminal_links::resolve_link_path::SessionLinkFacts;
use kangentic_agent_core::adapter::{AgentAdapter, Conversation, Feature};
use kangentic_agent_core::project_context::AppAgents;
use kangentic_analytics::analytics::usage::AnalyticsFeature;
use kangentic_artifacts::artifacts::detection::{ArtifactDetection, PublishedArtifactLinks};
use kangentic_automations::stop_script::StopScripts;
use kangentic_automations::turn_end::TurnEndPasses;
use kangentic_ipc_helpers::app::ColumnSlots;
use kangentic_ipc_helpers::project_create::AppUsageCounts;
use kangentic_ipc_helpers::queue_snapshot::read_queue_snapshot;
use kangentic_ipc_helpers::resume_miss::{FailedResume, ResumeMissOutcome, ResumeMisses};
use kangentic_ipc_helpers::spawn_failure::SpawnFailureStep;
use kangentic_ipc_helpers::task_git::notices::SpawnNotices;
use kangentic_pr::linking::{LinkPrOptions, PrLinkResult, PrLinks};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::reports::launch::LaunchRetryOutcome;
use kangentic_pty_sessions::reports::output_class::LaunchOutputClass;
use kangentic_shared_domain::pty::ScrollbackInvokeResult;
use kangentic_shared_types::{
    ActivityReason, ActivityState, LaunchStartPath, Number, OrUnknown, PermissionMode,
    QueueSnapshot, Session, SessionEvent, SessionUsage, SpawnSessionInput, StartBlockedReason,
    StoredCliTarget, SuspendedBy, Task, TaskArtifactSource,
};
use kangentic_transition_engine::terminal_submit_scheduler::TerminalSubmitScheduler;
use kangentic_workflows::{RecoveryStates, SessionRefresh};
use serde_json::Value;

use super::parts::{
    ArtifactNews, IdleTasks, LaunchAccounts, LinkPaths, LiveSessions, QueueReads, ResumeMissMarks,
    SessionCounts, SessionPullRequests, SessionWindows, StartNotices, StartedAgent, StartedAgents,
    WorkflowRefresh,
};
use crate::app::{Failure, ProjectRepos, SessionPathContext, Sessions};
use crate::system::AppWindows;
use crate::task_parts::Work;

/// The sessions of the app.
#[derive(Clone)]
pub struct AppTerminals(pub Rc<SessionManager>);

impl Sessions for AppTerminals {
    fn list(&self) -> Vec<Session> {
        self.0.list_sessions()
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        self.0.sessions().session(session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.0.sessions().session_agent_name(session_id)
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.0.cli_target(session_id)
    }

    fn home_account_id(&self, session_id: &str) -> Option<String> {
        self.0.home_account_id(session_id)
    }

    fn path_context(&self, session_id: &str) -> Option<SessionPathContext> {
        let context = self.0.path_context(session_id)?;
        Some(SessionPathContext {
            project_id: context.project_id,
            command_folder: context.command_cwd,
            shell: context.shell,
            cli_target: context.cli_target,
        })
    }

    fn reported_plan_mode(&self, session_id: &str) -> Option<bool> {
        self.0.telemetry().reported_plan_mode(session_id)
    }

    fn end_command_terminal(&self, session_id: &str) {
        self.0.end_command_terminal(session_id, Default::default());
    }

    fn end_shell_pane(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let ending = self.0.end_shell_pane(session_id);
        Box::pin(async move {
            ending.await;
            Ok(())
        })
    }
}

impl AppTerminals {
    fn of<T>(&self, all: IndexMap<String, T>, project_id: Option<&str>) -> IndexMap<String, T> {
        match project_id {
            Some(project_id) => self.0.of_project(all, project_id),
            None => all,
        }
    }
}

impl LiveSessions for AppTerminals {
    fn project_of(&self, session_id: &str) -> Option<String> {
        self.0.sessions().session_project_id(session_id)
    }

    fn task_of(&self, session_id: &str) -> Option<String> {
        self.0.sessions().session_task_id(session_id)
    }

    fn permission_mode(&self, session_id: &str) -> Option<OrUnknown<PermissionMode>> {
        self.0.sessions().session_permission_mode(session_id)
    }

    fn spawn(&self, input: SpawnSessionInput) -> Work<'static, Session> {
        let starting = self.0.spawn(input);
        Box::pin(async move { Ok(starting.await?) })
    }

    fn kill(&self, session_id: &str) -> Result<(), Failure> {
        self.0.kill(session_id);
        Ok(())
    }

    fn suspend(&self, session_id: &str, by: SuspendedBy) -> Work<'static, ()> {
        let suspending = self.0.suspend(session_id, Some(by));
        Box::pin(async move {
            suspending.await;
            Ok(())
        })
    }

    fn remove_of_task(&self, task_id: &str) {
        // The manager goes on with it by itself.
        drop(self.0.remove_by_task_id(task_id, true));
    }

    fn scrollback(&self, session_id: &str) -> Work<'static, String> {
        let reading = self.0.scrollback(session_id);
        Box::pin(async move { Ok(reading.await?) })
    }

    fn scrollback_for_page(
        &self,
        session_id: &str,
        page: u64,
        request: u64,
    ) -> Work<'static, ScrollbackInvokeResult> {
        let reading = self.0.scrollback_for_renderer(session_id, page, request);
        Box::pin(async move { Ok(reading.await?) })
    }

    fn usage(&self, project_id: Option<&str>) -> IndexMap<String, SessionUsage> {
        self.of(self.0.usage_cache(), project_id)
    }

    fn activity(&self, project_id: Option<&str>) -> IndexMap<String, ActivityState> {
        self.of(self.0.activity_cache(), project_id)
    }

    fn activity_reasons(&self, project_id: Option<&str>) -> IndexMap<String, ActivityReason> {
        self.of(self.0.activity_reasons_cache(), project_id)
    }

    fn events(&self, project_id: Option<&str>) -> IndexMap<String, Vec<SessionEvent>> {
        self.of(self.0.events_cache(), project_id)
    }

    fn usage_of(&self, session_id: &str) -> Option<SessionUsage> {
        self.0.usage_cache().swap_remove(session_id)
    }

    fn activity_of(&self, session_id: &str) -> Option<ActivityState> {
        self.0.activity_cache().get(session_id).copied()
    }

    fn is_focused(&self, session_id: &str) -> bool {
        self.0.focused_sessions().contains(session_id)
    }

    fn set_focused(&self, session_ids: &[String], page: u64) {
        self.0.set_focused_sessions(session_ids, page);
    }

    fn set_mounted(&self, session_ids: &[String], page: u64) {
        self.0.set_mounted_sessions(session_ids, page);
    }

    fn clear_focused(&self, page: u64) {
        self.0.clear_focused_sessions_for(page);
    }

    fn page_connected(&self, page: u64) {
        self.0.note_renderer_connected(page);
    }

    fn page_disconnected(&self, page: u64) {
        self.0.detach_renderer(page);
    }

    fn is_task_open(&self, session_id: &str) -> bool {
        self.0.is_task_open(session_id)
    }

    fn pending_draft(&self, session_id: &str) -> Option<String> {
        self.0.pending_draft(session_id)
    }

    fn has_background_shells(&self, session_id: &str) -> bool {
        !self
            .0
            .telemetry()
            .open_work(session_id)
            .background_shells
            .is_empty()
    }

    fn tool_calls(&self, session_id: &str) -> Number {
        self.0.telemetry().tool_call_count(session_id)
    }

    fn raw_scrollback(&self, session_id: &str) -> Work<'static, String> {
        let reading = self.0.raw_scrollback(session_id, None);
        Box::pin(async move { Ok(reading.await?) })
    }

    fn output_class(&self, session_id: &str) -> Work<'static, Option<LaunchOutputClass>> {
        let classing = self.0.launch_output_class(session_id);
        Box::pin(async move { Ok(classing.await) })
    }

    fn note_exited_at_start(&self, session_id: &str) {
        self.0.note_agent_exited_at_start(session_id);
    }

    fn mark_start_blocked(&self, session_id: &str, reason: StartBlockedReason) {
        self.0.mark_start_blocked(session_id, reason);
    }

    fn retry_reporter(&self, session_id: &str) -> Rc<dyn Fn(LaunchRetryOutcome)> {
        Rc::from(self.0.launch_retry_reporter(session_id))
    }

    fn may_retry(&self, session_id: &str) -> Work<'static, bool> {
        let judging = self.0.may_retry_launch(session_id);
        Box::pin(async move { Ok(judging.await) })
    }

    fn retire(&self, session_id: &str) {
        self.0.retire_agentless_session(session_id);
    }

    fn retire_refused(&self, session_id: &str) {
        self.0.retire_refused_start(session_id);
    }

    fn park_failed_launch(&self, session_id: &str) -> bool {
        self.0.park_failed_launch(session_id)
    }

    fn shell_died_before_launch(&self, session_id: &str) -> bool {
        self.0.shell_died_before_launch(session_id)
    }

    fn trail_read_landed(&self, session_id: &str) {
        self.0.transcript_read_landed(session_id);
    }

    fn trail_read_dropped(&self, session_id: &str) {
        self.0.transcript_read_dropped(session_id);
    }
}

impl SessionWindows for AppWindows {
    fn is_closed(&self) -> bool {
        self.main.is_destroyed()
    }

    fn broadcast(&self, channel: &str, values: &[Value]) {
        self.others.send(&*self.main, channel, values);
    }

    fn send(&self, channel: &str, values: &[Value]) {
        self.main.send(channel, values);
    }
}

impl SessionPullRequests for PrLinks {
    fn link(&self, asked: LinkPrOptions) -> Work<'static, PrLinkResult> {
        let links = self.clone();
        Box::pin(async move { Ok(links.link_pr(asked).await?) })
    }

    fn link_when_due(&self, task_id: &str, project_id: &str) {
        self.auto_link_pr_for_task(task_id, Some(project_id));
    }

    fn record_pushed_branch(&self, session_id: &str, branch: &str) -> Work<'static, ()> {
        let (links, session_id, branch) = (self.clone(), session_id.to_owned(), branch.to_owned());
        Box::pin(async move {
            links
                .record_pushed_branch_for_session(&session_id, &branch)
                .await?;
            Ok(())
        })
    }
}

impl SessionCounts for AppUsageCounts {
    fn feature(&self, feature: AnalyticsFeature) {
        self.usage.track_feature_used(feature);
    }
}

struct AppAgent(Arc<dyn AgentAdapter>);

impl StartedAgents for AppAgents {
    fn get(&self, name: &str) -> Option<Rc<dyn StartedAgent>> {
        Some(Rc::new(AppAgent(self.0.get(name)?.clone())))
    }

    fn get_by_session_type(&self, session_type: &str) -> Option<Rc<dyn StartedAgent>> {
        Some(Rc::new(AppAgent(
            self.0.get_by_session_type(session_type)?.clone(),
        )))
    }
}

impl StartedAgent for AppAgent {
    fn describes_startup_failure(&self) -> bool {
        self.0.has(Feature::DescribesStartupFailure)
    }

    fn describe_startup_failure(&self, output: &str) -> Option<String> {
        self.0.describe_startup_failure(output)
    }

    fn user_setup_line(&self, output: &str) -> Option<String> {
        Some(self.0.identify_user_setup_failure(output)?.line)
    }

    fn locate_history(&self, conversation: Conversation) -> Work<'static, Option<String>> {
        let locating = self.0.locate_session_history_file(conversation);
        Box::pin(async move { Ok(locating.await?) })
    }

    fn locate_resume_history(
        &self,
        conversation: Conversation,
    ) -> Option<Work<'static, Option<String>>> {
        let locating = self.0.locate_resume_history_file(conversation)?;
        Some(Box::pin(async move { Ok(locating.await?) }))
    }

    fn running_home_may_hold(
        &self,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<Work<'static, bool>> {
        let asking = self
            .0
            .running_home_may_hold_conversation(agent_session_id, place)?;
        Some(Box::pin(async move { Ok(asking.await?) }))
    }
}

impl StartNotices for SpawnNotices {
    fn blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
    ) -> Result<(), Failure> {
        self.spawn_blocked(task, step, error, Some(project_id), LaunchStartPath::Board);
        Ok(())
    }
}

/// The accounts of the app.
pub struct AppLaunchAccounts(pub AccountsOfApp);

impl LaunchAccounts for AppLaunchAccounts {
    fn note_output_class(
        &self,
        output_class: Option<LaunchOutputClass>,
        account_id: Option<&str>,
    ) -> Result<(), Failure> {
        let output_class = output_class.map(LaunchOutputClass::as_str);
        Ok(note_launch_not_signed_in(
            self.0.get(),
            output_class,
            account_id,
        )?)
    }
}

impl ResumeMissMarks for ResumeMisses {
    fn mark(&self, failed: FailedResume<'_>) -> Work<'static, ResumeMissOutcome> {
        let misses = self.clone();
        let [session_id, task_id, project_id] =
            [failed.session_id, failed.task_id, failed.project_id].map(str::to_owned);
        Box::pin(async move {
            let failed = FailedResume {
                session_id: &session_id,
                task_id: &task_id,
                project_id: &project_id,
            };
            Ok(misses.mark(failed).await)
        })
    }
}

/// What stops with an agent that idled too long.
#[derive(Clone)]
pub struct AppIdleTasks {
    pub recoveries: Rc<RecoveryStates>,
    pub typing: Rc<TerminalSubmitScheduler>,
    pub passes: Rc<TurnEndPasses>,
    pub stop_scripts: Rc<StopScripts>,
}

impl IdleTasks for AppIdleTasks {
    fn is_under_recovery(&self, task_id: &str) -> bool {
        self.recoveries.is_under_recovery(task_id)
    }

    fn cancel_typing(&self, task_id: &str) {
        self.typing.cancel(task_id);
    }

    fn supersede_deliveries(&self, task_id: &str) {
        self.passes.supersede_deliveries(task_id);
    }

    fn start_parked_stop(&self, project_id: &str, task_id: &str) {
        self.stop_scripts.start_parked(project_id, task_id);
    }
}

/// The line of agents, with the names of their tasks.
#[derive(Clone)]
pub struct AppQueue {
    pub repos: ProjectRepos,
    pub slots: Rc<dyn ColumnSlots>,
}

impl QueueReads for AppQueue {
    fn snapshot(&self) -> Result<QueueSnapshot, Failure> {
        read_queue_snapshot(&self.repos, &*self.slots)
    }
}

/// The paths a terminal prints, on this computer's disk.
#[derive(Clone)]
pub struct AppLinkPaths(pub Rc<dyn LinkPathDependencies>);

impl LinkPaths for AppLinkPaths {
    fn present(
        &self,
        printed_paths: Vec<String>,
        facts: SessionLinkFacts,
    ) -> Work<'static, Vec<bool>> {
        let paths = self.0.clone();
        Box::pin(async move { Ok(present_link_paths(&printed_paths, &facts, &*paths).await) })
    }

    fn reveal(&self, printed_path: String, facts: SessionLinkFacts) -> Work<'static, bool> {
        let paths = self.0.clone();
        Box::pin(async move { Ok(reveal_link_path(&printed_path, &facts, &*paths).await) })
    }
}

/// Links the artifacts that agents publish. `registerArtifactPublishing` and `registerArtifactAnswerTurns`, which
/// the original starts at the same place, listen for themselves.
#[derive(Clone)]
pub struct AppArtifactNews(pub Arc<ArtifactDetection>);

impl ArtifactNews for AppArtifactNews {
    fn published(&self, session_id: &str, urls: &[String], title: Option<&str>) {
        let published = PublishedArtifactLinks {
            urls: urls.to_vec(),
            title: title.map(str::to_owned),
            source: TaskArtifactSource::Publish,
        };
        self.0.published(session_id, &published);
    }

    fn turn_ended(
        &self,
        session_id: &str,
        task_id: &str,
        project_id: &str,
    ) -> LocalBoxFuture<'static, ()> {
        let detection = self.0.clone();
        let [session_id, task_id, project_id] =
            [session_id, task_id, project_id].map(str::to_owned);
        Box::pin(async move {
            detection
                .turn_ended(&session_id, &task_id, &project_id)
                .await
        })
    }
}

impl WorkflowRefresh for SessionRefresh {
    fn session_changed(&self, session_id: &str, session: &Session) {
        Self::session_changed(self, session_id, session);
    }

    fn session_removed(&self, session_id: &str, session: &Session) {
        Self::session_removed(self, session_id, session);
    }
}

macro_rules! opaque {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}

opaque!(
    AppTerminals,
    AppLaunchAccounts,
    AppIdleTasks,
    AppQueue,
    AppLinkPaths,
    AppArtifactNews
);
