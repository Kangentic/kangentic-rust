//! The way back to the manager for the parts it holds. They live as long as it does, so this holds it weakly.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{
    ActivitySource, AgentSessionIdReport, EndedTurn, SessionIdCaptureSource, TelemetryHost, TurnStartCause,
    with_rate_limit_agent,
};
use kangentic_agent_common::agent::cli_target::is_plain_id_name;
use kangentic_agent_launch::launch::headless_cli_path;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_pty_host::client::{RawScrollbackOptions, SessionsLifecycle};
use kangentic_pty_host::protocol::HostCommand;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::{SessionIdCaptureOutcome, SessionIdHost};
use kangentic_pty_lifecycle::readers::session_history_reader::{SessionHistoryAttach, SessionHistoryHost};
use kangentic_pty_lifecycle::readers::status_file_reader::StatusFileHost;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::sessions::{is_command_terminal_session, is_workflow_agent_session};
use kangentic_shared_types::{
    Activity, ActivityReason, ActivityState, EventType, Number, OpeningPromptDelivery, OrUnknown,
    PromptReason, SessionEvent, SessionStatus, SessionUsage, SessionUsagePatch,
    SessionUsagePatchContextWindow, SpawnSessionInput,
};

use super::{AccountHome, SessionManager};
use crate::agent::{BackgroundMove, Conversation, HookLoadQuery, LoginQuery, StoreQuery};
use crate::events::{ManagerEvent, TurnEnded};
use crate::queue::QueueHost;
use crate::registry::{AgentRanBy, ManagedSession, is_synthetic_session_event};
use crate::reports::launch::facts::label_of;
use crate::reports::launch::{CaptureChecks, Check};

pub(super) struct Link(pub(super) Weak<SessionManager>);

impl Link {
    pub(super) fn manager(&self) -> Option<Rc<SessionManager>> {
        self.0.upgrade()
    }

    fn session(&self, session_id: &str) -> Option<Rc<ManagedSession>> {
        self.manager()?.registry.get(session_id)
    }
}

/// The usage, marked with whose it is.
fn of_agent(usage: SessionUsage, session: Option<&ManagedSession>) -> SessionUsage {
    let account_id = session.and_then(|session| session.account_id.borrow().clone());
    let agent_name = session.and_then(|session| session.agent_name.as_deref());
    with_rate_limit_agent(usage, agent_name, account_id.as_deref())
}

/// The usage as a change of every part it has.
fn whole_patch(usage: SessionUsage) -> SessionUsagePatch {
    let window = usage.context_window;
    SessionUsagePatch {
        context_window: Some(SessionUsagePatchContextWindow {
            used_percentage: Some(window.used_percentage),
            used_tokens: Some(window.used_tokens),
            cache_tokens: Some(window.cache_tokens),
            total_input_tokens: Some(window.total_input_tokens),
            total_output_tokens: Some(window.total_output_tokens),
            context_window_size: Some(window.context_window_size),
        }),
        cost: Some(usage.cost),
        model: Some(usage.model),
        session_id: usage.session_id,
        transcript_path: usage.transcript_path,
        rate_limits: usage.rate_limits,
        tool_call_count: usage.tool_call_count,
        first_capture_session_id: usage.first_capture_session_id,
    }
}

impl QueueHost for Link {
    fn active_count(&self) -> usize {
        self.manager().map_or(0, |manager| manager.active_count())
    }

    fn is_shutting_down(&self) -> bool {
        self.manager().is_none_or(|manager| manager.is_shutting_down())
    }

    fn spawn(&self, input: SpawnSessionInput) -> LocalBoxFuture<'static, Result<(), Caught>> {
        match self.manager() {
            Some(manager) => manager.spawn_from_queue(input),
            None => Box::pin(std::future::ready(Ok(()))),
        }
    }
}

impl SessionsLifecycle for Link {
    fn host_lost(&self, mut session_ids: Vec<String>) {
        let Some(manager) = self.manager() else {
            return;
        };
        session_ids.retain(|session_id| {
            manager.registry.get(session_id).is_none_or(|session| {
                session.status.get() != SessionStatus::Suspended && !session.intentional_exit.get()
            })
        });
        manager.emit(&ManagerEvent::HostLost { session_ids });
    }

    fn host_restarted(&self) {
        let Some(manager) = self.manager() else {
            return;
        };
        let renderer_ids = manager.connected_renderers.borrow().iter().copied().collect();
        manager.emit(&ManagerEvent::RendererPortsLost { renderer_ids });
        let focused: Vec<(u64, Vec<String>)> = manager
            .focused
            .by_renderer
            .borrow()
            .iter()
            .map(|(renderer_id, session_ids)| (*renderer_id, session_ids.iter().cloned().collect()))
            .collect();
        for (renderer_id, session_ids) in focused {
            manager.post(HostCommand::SetRendererFocus {
                renderer_id,
                session_ids,
            });
        }
        manager.publish_tapped();
        manager.emit(&ManagerEvent::HostRestarted);
    }
}

impl SessionIdHost for Link {
    fn has_agent_session_id(&self, session_id: &str) -> bool {
        self.manager()
            .is_some_and(|manager| manager.telemetry.has_agent_session_id(session_id))
    }

    fn notify_agent_session_id(
        &self,
        session_id: &str,
        agent_session_id: &str,
        source: SessionIdCaptureSource,
    ) {
        if let Some(manager) = self.manager() {
            manager
                .telemetry
                .notify_agent_session_id(session_id, agent_session_id, source);
        }
    }

    fn session_exists(&self, session_id: &str) -> bool {
        self.session(session_id).is_some()
    }

    fn agent_session_id_of(&self, session_id: &str) -> Option<String> {
        self.session(session_id)?.agent_session_id.borrow().clone()
    }

    fn claimed_session_ids_besides(&self, session_id: &str) -> HashSet<String> {
        let Some(manager) = self.manager() else {
            return HashSet::new();
        };
        let session = manager.registry.get(session_id);
        session.map_or_else(HashSet::new, |session| manager.claimed_ids_besides(&session))
    }

    fn typed_line_ran_at(&self, session_id: &str) -> Option<f64> {
        self.session(session_id)?.agent_output_at.get()
    }

    fn may_have_been_prompted(&self, session_id: &str) -> bool {
        self.session(session_id).is_none_or(|session| {
            session.opening_prompt != Some(OpeningPromptDelivery::None)
                || session.has_user_input.get()
                || session.has_system_submit.get()
                || session.prompt_observed_at.get().is_some()
        })
    }

    fn on_capture_window_passed(&self, session_id: &str) {
        let Some(manager) = self.manager() else {
            return;
        };
        if let Some(session) = manager.registry.get(session_id) {
            let checks = capture_checks(&manager, &session);
            manager
                .parts
                .launches
                .note_session_id_capture_window_passed(&session, checks);
        }
    }

    fn on_capture_outcome(&self, session_id: &str, outcome: SessionIdCaptureOutcome) {
        let Some(manager) = self.manager() else {
            return;
        };
        let status = manager
            .registry
            .get(session_id)
            .map(|session| session.status.get());
        manager
            .parts
            .launches
            .report_session_id_capture_outcome(session_id, outcome, status, |session| {
                manager.launch_output_reader_of(session)
            });
    }
}

/// What can be looked up about a session whose id did not come in time.
fn capture_checks(manager: &Rc<SessionManager>, session: &Rc<ManagedSession>) -> CaptureChecks {
    let read_output = manager.launch_output_reader_of(session);
    let Some(agent) = &session.agent else {
        return CaptureChecks {
            read_output,
            ..CaptureChecks::default()
        };
    };
    let cli_target = session.cli_target.clone();
    let account_home = manager.account_home_of(session);
    let launched = session
        .agent_cli_path
        .clone()
        .filter(|_| session.host_id.is_none() && account_home != AccountHome::Unknown);
    let cli_path = launched.map(|path| {
        if cli_target.is_some() {
            path
        } else {
            headless_cli_path(&*manager.parts.main.files, manager.parts.platform, &path)
        }
    });
    let spawned_at = Some(session.started_at_ms()).filter(|at| at.is_finite());

    let store = agent.session_id_store().map(|look| {
        let (manager, session, cli_target) = (Rc::downgrade(manager), session.clone(), cli_target.clone());
        let check: Check<_> = Rc::new(move || {
            let claimed = manager
                .upgrade()
                .map(|manager| manager.claimed_ids_besides(&session));
            look(StoreQuery {
                cwd: session.command_cwd.clone(),
                cli_target: cli_target.clone(),
                spawned_at,
                claimed_session_ids: claimed.unwrap_or_default(),
            })
        });
        check
    });
    let login = agent.session_id_login().map(|look| {
        let query = LoginQuery {
            cli_path,
            cli_target: cli_target.clone(),
            account_home: account_home.into_path(),
        };
        let check: Check<_> = Rc::new(move || look(query.clone()));
        check
    });
    let hook_load = agent.session_id_hook_load().map(|look| {
        let session = session.clone();
        let check: Rc<dyn Fn(_) -> _> = Rc::new(move |phase| {
            look(HookLoadQuery {
                cwd: session.command_cwd.clone(),
                events_output_path: session.events_output_path.clone(),
                cli_target: cli_target.clone(),
                spawned_at,
                phase,
            })
        });
        check
    });
    let conversation_starts_at_first_prompt = agent
        .session_id()
        .is_some_and(|strategy| strategy.conversation_starts_at_first_prompt());
    CaptureChecks {
        store,
        login,
        hook_load,
        conversation_starts_at_first_prompt,
        read_output,
    }
}

impl SessionHistoryHost for Link {
    fn on_usage_update(&self, session_id: &str, usage: SessionUsage) {
        if let Some(manager) = self.manager() {
            let session = manager.registry.get(session_id);
            let usage = of_agent(usage, session.as_deref());
            manager
                .telemetry
                .set_session_usage(session_id, whole_patch(usage));
        }
    }

    fn on_events(&self, session_id: &str, events: Vec<SessionEvent>) {
        if let Some(manager) = self.manager() {
            let suppresses = manager.history_suppresses_output_guess(session_id);
            manager.telemetry.ingest_events(session_id, events, suppresses);
        }
    }

    fn on_activity(&self, session_id: &str, activity: Activity) {
        if let Some(manager) = self.manager() {
            manager.telemetry.force_activity(session_id, activity);
        }
    }

    fn on_first_telemetry(&self, session_id: &str) {
        let Some(manager) = self.manager() else {
            return;
        };
        let source = manager.activity_source_of(session_id);
        if source == Some(ActivitySource::HooksAndPty) && manager.history_suppresses_output_guess(session_id)
        {
            manager.telemetry.suppress_pty(session_id);
        }
    }
}

impl StatusFileHost for Link {
    fn on_usage_parsed(&self, session_id: &str, usage: SessionUsage) {
        if let Some(manager) = self.manager() {
            let session = manager.registry.get(session_id);
            let usage = manager.usage_on_host(session_id, usage);
            manager
                .telemetry
                .process_status_update(session_id, of_agent(usage, session.as_deref()));
        }
    }

    fn on_events_parsed(&self, session_id: &str, raw_lines: &[String], events: Vec<SessionEvent>) {
        let Some(manager) = self.manager() else {
            return;
        };
        let session = manager.registry.get(session_id);
        if let Some(session) = session.filter(|_| !raw_lines.is_empty()) {
            manager.set_once(&session.agent_hook_line_at);
            for event in &events {
                match event.r#type {
                    OrUnknown::Known(EventType::SessionEnd) => {
                        session.agent_announced_end_at.set(Some(manager.now()))
                    }
                    OrUnknown::Known(EventType::SessionStart) => session.agent_announced_end_at.set(None),
                    _ => {}
                }
            }
            manager.telemetry.notify_hook_lines(session_id);
        }
        manager.telemetry.capture_hook_session_ids(session_id, raw_lines);
        manager.telemetry.note_session_start_hooks(session_id, raw_lines);
        manager.telemetry.ingest_events(session_id, events, false);
    }

    fn on_first_status(&self, session_id: &str) {
        if let Some(manager) = self.manager() {
            manager.history.detach(session_id);
        }
    }
}

impl SessionManager {
    pub(super) fn history_suppresses_output_guess(&self, session_id: &str) -> bool {
        let agent = self
            .registry
            .get(session_id)
            .and_then(|session| session.agent.clone());
        agent.is_none_or(|agent| agent.history_suppresses_output_guess())
    }

    pub(super) fn activity_source_of(&self, session_id: &str) -> Option<ActivitySource> {
        let session = self.registry.get(session_id)?;
        session.agent.as_ref()?.session_parser()?.activity_source()
    }

    /// The payload of a turn that ended. `None` when nobody is told of this session's turns.
    fn ended_turn(
        &self,
        session: &ManagedSession,
        turn: EndedTurn,
        held_reported: bool,
        is_held: bool,
    ) -> Box<TurnEnded> {
        let started_at = turn.started_at;
        let transcript_anchor = if is_held {
            self.peek_turn_anchor(&session.id, started_at)
        } else {
            self.take_turn_anchor(&session.id, started_at)
        };
        Box::new(TurnEnded {
            session_id: session.id.clone(),
            task_id: session.task_id.clone(),
            project_id: session.project_id.clone(),
            agent_session_id: session.agent_session_id.borrow().clone(),
            isolated_swimlane_id: session.isolated_swimlane_id.clone().flatten(),
            turn_started_at: started_at,
            work_serial: turn.work_serial,
            transcript_anchor,
            held_reported,
        })
    }

    fn note_event(&self, session_id: &str, event: &SessionEvent) {
        let session = self.registry.get(session_id);
        if event.r#type == EventType::SessionStart {
            self.mark_agent_ready(session_id);
            if let Some(session) = self.registry.get(session_id) {
                self.set_once(&session.agent_start_observed_at);
            }
        }
        if let Some(session) = session.as_ref().filter(|_| event.r#type != EventType::SessionEnd) {
            self.set_once(&session.agent_hook_observed_at);
            let is_synthetic = is_synthetic_session_event(event);
            if !is_synthetic {
                self.set_once(&session.agent_own_event_at);
            }
            let by = if is_synthetic {
                AgentRanBy::SyntheticEvent
            } else {
                AgentRanBy::Hook
            };
            self.note_agent_ran(session, by);
        }
        if event.r#type == EventType::Prompt {
            self.took_prompt.borrow_mut().insert(session_id.to_owned());
            let is_guess = event.detail.as_deref() == Some(PromptReason::PtyActivity.as_str());
            if let Some(session) = self.registry.get(session_id).filter(|_| !is_guess) {
                self.set_once(&session.prompt_observed_at);
                self.set_start_stalled(session_id, false);
            }
        }
        self.note_command_terminal_event(session_id, event);
        self.emit(&ManagerEvent::Event {
            session_id: session_id.to_owned(),
            event: Box::new(event.clone()),
        });
    }

    fn note_agent_session_id(&self, session_id: &str, agent_session_id: &str, report: AgentSessionIdReport) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        self.set_once(&session.agent_id_reported_at);
        self.note_agent_ran(&session, AgentRanBy::SessionId);
        if session.host_id.is_some() && !is_plain_id_name(agent_session_id) {
            tracing::warn!(
                "[SESSION] dropped an agent session id from a host for {}: it is no plain name",
                label_of(session_id)
            );
            return;
        }
        self.session_ids.note_captured(session_id, report.source);
        self.remember_claimed_id(agent_session_id, session_id);
        if !report.inferred {
            self.post(HostCommand::SetAgentSessionIdKnown {
                session_id: session_id.to_owned(),
            });
        }
        if session.agent_session_id.borrow().as_deref() != Some(agent_session_id) {
            *session.agent_session_id.borrow_mut() = Some(agent_session_id.to_owned());
            self.session_changed(&session);
        }
        let relay = self.relay.borrow().clone();
        if let Some(relay) = relay {
            relay.set_agent_session_id(session_id, agent_session_id);
        }
        self.emit(&ManagerEvent::AgentSessionId {
            session_id: session_id.to_owned(),
            task_id: session.task_id.clone(),
            project_id: session.project_id.clone(),
            agent_session_id: agent_session_id.to_owned(),
        });
        let hook = session.agent.as_ref().and_then(|agent| agent.session_history());
        let Some(hook) = hook.filter(|_| !self.status.has_received_status(session_id)) else {
            return;
        };
        if report.conversation_moved {
            if session.status.get() != SessionStatus::Running {
                return;
            }
            self.history.detach(session_id);
        }
        let wait_for_file = report.conversation_moved.then(|| {
            let (this, id) = (self.this.clone(), session_id.to_owned());
            let is_running = move || {
                let session = this.upgrade().and_then(|manager| manager.registry.get(&id));
                session.is_some_and(|session| session.status.get() == SessionStatus::Running)
            };
            Box::new(is_running) as Box<dyn Fn() -> bool>
        });
        self.history.attach(SessionHistoryAttach {
            session_id: session_id.to_owned(),
            agent_session_id: agent_session_id.to_owned(),
            cwd: session.cwd.clone(),
            hook,
            agent_name: session.agent_name.clone(),
            cli_target: session.cli_target.clone(),
            reports_background_commands: session.reports_background_commands,
            start_at_end: false,
            wait_for_file,
        });
    }

    /// Asks the session's agent about its conversation. `None` when it has none yet.
    fn ask_of_conversation<T>(
        &self,
        session_id: &str,
        ask: impl FnOnce(&dyn crate::agent::SessionAgent, Conversation<'_>) -> T,
    ) -> Option<T> {
        let session = self.registry.get(session_id)?;
        let agent = session.agent.clone()?;
        let agent_session_id = session.agent_session_id.borrow().clone();
        let agent_session_id = agent_session_id.filter(|id| !id.is_empty())?;
        let transcript_path = self.telemetry.reported_transcript_path(session_id);
        let conversation = Conversation {
            cwd: &session.cwd,
            agent_session_id: &agent_session_id,
            cli_target: session.cli_target.as_ref(),
            transcript_path: transcript_path.as_deref(),
        };
        Some(ask(&*agent, conversation))
    }
}

impl TelemetryHost for Link {
    fn on_usage_change(&self, session_id: &str, usage: &SessionUsage) {
        if let Some(manager) = self.manager() {
            manager.emit(&ManagerEvent::Usage {
                session_id: session_id.to_owned(),
                usage: Box::new(usage.clone()),
            });
        }
    }

    fn on_activity_change(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason) {
        let Some(manager) = self.manager() else {
            return;
        };
        manager.post(HostCommand::SetActivity {
            session_id: session_id.to_owned(),
            activity,
        });
        if activity == ActivityState::Idle {
            let position = manager.sample_transcript_position(session_id);
            manager
                .idle_positions
                .borrow_mut()
                .insert(session_id.to_owned(), position);
        }
        if is_active(Some(activity)) {
            manager.release_turn_stop(session_id);
        }
        manager.time_design_agent_turn(session_id, activity);
        manager.emit(&ManagerEvent::Activity {
            session_id: session_id.to_owned(),
            activity,
            reason: Some(manager.with_stopped_mark(session_id, reason.clone())),
        });
    }

    fn on_reason_change(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason) {
        if let Some(manager) = self.manager() {
            manager.emit(&ManagerEvent::ActivityReason {
                session_id: session_id.to_owned(),
                activity,
                reason: manager.with_stopped_mark(session_id, reason.clone()),
            });
        }
    }

    fn on_turn_ended(&self, session_id: &str, turn: EndedTurn, held_reported: bool) {
        let Some(manager) = self.manager() else {
            return;
        };
        let Some(session) = manager.registry.get(session_id) else {
            return;
        };
        if session.transient {
            manager.emit(&ManagerEvent::TransientTurnEnded {
                session_id: session_id.to_owned(),
                turn_started_at: turn.started_at,
            });
            return;
        }
        let ended = manager.ended_turn(&session, turn, held_reported, false);
        manager.emit(&ManagerEvent::TurnEnded(ended));
    }

    fn on_turn_ended_held(&self, session_id: &str, turn: EndedTurn) {
        let Some(manager) = self.manager() else {
            return;
        };
        let session = manager.registry.get(session_id);
        if let Some(session) = session.filter(|session| !session.transient) {
            let ended = manager.ended_turn(&session, turn, false, true);
            manager.emit(&ManagerEvent::TurnEndedHeld(ended));
        }
    }

    fn on_turn_started(&self, session_id: &str, started_at: Number, cause: TurnStartCause) {
        if let Some(manager) = self.manager() {
            manager.note_turn_started(session_id, started_at, cause);
        }
    }

    fn on_event(&self, session_id: &str, event: &SessionEvent) {
        if let Some(manager) = self.manager() {
            manager.note_event(session_id, event);
        }
    }

    fn on_idle_timeout(&self, session_id: &str) {
        let Some(manager) = self.manager() else {
            return;
        };
        if let Some(session) = manager.registry.get(session_id) {
            manager.emit(&ManagerEvent::IdleTimeout {
                session_id: session_id.to_owned(),
                task_id: session.task_id.clone(),
                minutes: manager.telemetry.idle_timeout_minutes(),
            });
        }
    }

    fn on_plan_exit(&self, session_id: &str) {
        if let Some(manager) = self.manager() {
            manager.emit(&ManagerEvent::PlanExit {
                session_id: session_id.to_owned(),
            });
        }
    }

    fn on_pull_request_candidate(&self, session_id: &str) {
        let Some(manager) = self.manager() else {
            return;
        };
        let session_id = session_id.to_owned();
        let output = manager
            .parts
            .host
            .raw_output(&session_id, RawScrollbackOptions::default());
        let waiting = manager.clone();
        manager.parts.main.spawn(async move {
            let scrollback = output.await.unwrap_or_default();
            waiting.emit(&ManagerEvent::PullRequestCandidate {
                session_id,
                scrollback,
            });
        });
    }

    fn on_branch_pushed(&self, session_id: &str, branch: &str) {
        if let Some(manager) = self.manager() {
            manager.emit(&ManagerEvent::BranchPushed {
                session_id: session_id.to_owned(),
                branch: branch.to_owned(),
            });
        }
    }

    fn on_artifact_published(&self, session_id: &str, urls: &[String], title: Option<&str>) {
        if let Some(manager) = self.manager() {
            manager.emit(&ManagerEvent::ArtifactLinks {
                session_id: session_id.to_owned(),
                urls: urls.to_vec(),
                title: title.map(str::to_owned),
            });
        }
    }

    fn on_artifact_published_without_link(&self, session_id: &str) {
        if let Some(manager) = self.manager() {
            manager.emit(&ManagerEvent::ArtifactPublishedWithoutLink {
                session_id: session_id.to_owned(),
            });
        }
    }

    fn on_agent_session_id(&self, session_id: &str, agent_session_id: &str, report: AgentSessionIdReport) {
        if let Some(manager) = self.manager() {
            manager.note_agent_session_id(session_id, agent_session_id, report);
        }
    }

    fn agent_session_id_of(&self, session_id: &str) -> Option<String> {
        SessionIdHost::agent_session_id_of(self, session_id)
    }

    fn on_session_start_transcript_path(
        &self,
        session_id: &str,
        agent_session_id: &str,
        transcript_path: &str,
    ) {
        if let Some(manager) = self.manager() {
            manager.note_session_start_transcript(session_id, agent_session_id, transcript_path);
        }
    }

    fn confirm_background_move(
        &self,
        session_id: &str,
        from_agent_session_id: &str,
        to_agent_session_id: &str,
        done: Box<dyn FnOnce(bool)>,
    ) {
        let Some(manager) = self.manager() else {
            return;
        };
        let confirmed = manager.registry.get(session_id).and_then(|session| {
            session.agent.as_ref()?.confirm_background_move(BackgroundMove {
                cwd: session.cwd.clone(),
                from_agent_session_id: from_agent_session_id.to_owned(),
                to_agent_session_id: to_agent_session_id.to_owned(),
                cli_target: session.cli_target.clone(),
                transcript_path: manager.telemetry.reported_transcript_path(session_id),
            })
        });
        manager.parts.main.spawn(async move {
            done(match confirmed {
                Some(confirmed) => confirmed.await,
                None => false,
            });
        });
    }

    fn request_suspend(&self, session_id: &str) {
        let Some(manager) = self.manager() else {
            return;
        };
        let session = manager.registry.get(session_id);
        if session.is_some_and(|session| is_workflow_agent_session(&*session)) {
            drop(manager.suspend(session_id, None));
        }
    }

    fn is_session_running(&self, session_id: &str) -> bool {
        self.session(session_id)
            .is_some_and(|session| session.status.get() == SessionStatus::Running)
    }

    fn is_idle_timeout_exempt(&self, session_id: &str) -> bool {
        let Some(manager) = self.manager() else {
            return false;
        };
        manager.is_hidden(session_id)
            || manager.registry.get(session_id).is_some_and(|session| {
                manager.is_on_host_with_link_down(&session)
                    || is_command_terminal_session(&*session)
                    || session.idle_pause_loses_conversation
            })
    }

    fn is_task_open(&self, session_id: &str) -> bool {
        self.manager()
            .is_some_and(|manager| manager.is_task_open(session_id))
    }

    fn is_activity_held(&self, session_id: &str) -> bool {
        self.manager().is_some_and(|manager| {
            let session = manager.registry.get(session_id);
            session.is_some_and(|session| manager.is_on_host_with_link_down(&session))
        })
    }

    fn session_root_pid(&self, session_id: &str) -> Option<u32> {
        let session = self.session(session_id)?;
        let pty = session.pty.borrow().clone()?;
        pty.pid()
    }

    fn background_shell_output_file(&self, session_id: &str, shell_id: &str) -> Option<PathBuf> {
        let session = self.session(session_id)?;
        let agent = session.agent.as_ref()?;
        agent.background_shell_output_file(&session.cwd, shell_id, session.cli_target.as_ref())
    }

    fn terminated_background_shells(&self, session_id: &str, shell_ids: &[String]) -> Vec<String> {
        let ended = self.manager().and_then(|manager| {
            manager.ask_of_conversation(session_id, |agent, conversation| {
                agent.terminated_shells(conversation, shell_ids)
            })
        });
        ended.unwrap_or_default()
    }

    fn rejected_permission_tools(
        &self,
        session_id: &str,
        tool_ids: &[&str],
        since_ms: Number,
    ) -> Vec<String> {
        let rejected = self.manager().and_then(|manager| {
            manager.ask_of_conversation(session_id, |agent, conversation| {
                agent.rejected_prompt_tools(conversation, tool_ids, since_ms)
            })
        });
        rejected.unwrap_or_default()
    }

    fn approves_plan_automatically(&self, session_id: &str) -> bool {
        let approves = self
            .manager()
            .and_then(|manager| manager.approves_plans.borrow().clone());
        approves.is_some_and(|approves| approves(session_id))
    }

    fn may_approve_plan_tool(&self, session_id: &str, tool: &str) -> bool {
        let agent = self.session(session_id).and_then(|session| session.agent.clone());
        agent.is_some_and(|agent| agent.may_approve_plan_tool(tool))
    }

    fn is_agent_absence_candidate(&self, session_id: &str) -> bool {
        self.manager()
            .is_some_and(|manager| manager.is_agent_absence_candidate(session_id))
    }

    fn retire_agentless_session(&self, session_id: &str) {
        if let Some(manager) = self.manager() {
            manager.retire_agentless_session(session_id);
        }
    }
}
