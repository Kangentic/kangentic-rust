//! What the terminal host tells, and the output and hosts somebody listens to.

use std::rc::Rc;

use kangentic_activity_tracking::{SessionIdCaptureSource, mark_rate_limits};
use kangentic_pty_host::client::transport::RequestOptions;
use kangentic_pty_host::protocol::{HostCommand, HostEvent, HostRequest, RemoteLinkState};
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_lifecycle::lifecycle::quoted_session_ids::is_quoted_session_id;
use kangentic_remote_link::protocol::messages::RemoteHostRequest;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::sessions::is_shell_pane_session;
use kangentic_shared_types::SessionStatus;
use serde_json::{Value, json};

use super::SessionManager;
use super::outside::RemoteRelay;
use crate::events::{EventKind, ManagerEvent, RemoteFileChunk, RemoteHookFile, Subscription};
use crate::registry::{AgentRanBy, ManagedSession};
use crate::reports::launch::LaunchStep;
use crate::reports::launch::facts::label_of;
use crate::reports::logged;
use crate::terminal_trace::TerminalTraceProcess;

/// What made the terminal of a program that starts get its size again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReassertTrigger {
    FirstOutput,
    AltScreenEnter,
}

impl ReassertTrigger {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::FirstOutput => "first-output",
            Self::AltScreenEnter => "alt-screen-enter",
        }
    }
}

/// Has the host send a session's output for as long as it is kept.
#[must_use = "the output stops when this is dropped"]
pub struct DataTapHold {
    manager: std::rc::Weak<SessionManager>,
    session_id: String,
}

impl Drop for DataTapHold {
    fn drop(&mut self) {
        let Some(manager) = self.manager.upgrade() else {
            return;
        };
        {
            let mut taps = manager.data_taps.borrow_mut();
            match taps.get_mut(&self.session_id) {
                Some(count) if *count > 1 => *count -= 1,
                _ => {
                    taps.shift_remove(&self.session_id);
                }
            }
        }
        manager.publish_tapped();
    }
}

impl SessionManager {
    pub(super) fn is_on_host_with_link_down(&self, session: &ManagedSession) -> bool {
        let down = self.hosts_with_link_down.borrow();
        session
            .host_id
            .as_ref()
            .is_some_and(|host_id| down.contains(host_id))
    }

    fn note_link_restored(&self, host_id: &str) {
        let of_host = |session: &Rc<ManagedSession>| {
            session.host_id.as_deref() == Some(host_id)
                && session.status.get() == SessionStatus::Running
                && !is_shell_pane_session(&**session)
        };
        let sessions = self.registry.values().into_iter().filter(of_host);
        let session_ids: Vec<String> = sessions.map(|session| session.id.clone()).collect();
        self.telemetry.note_link_restored(&session_ids);
        for session_id in &session_ids {
            let is_failed = self.registry.get(session_id).is_some_and(|session| {
                session.launch_failure_identified_at.get().is_some()
                    && !session.launch_failure_noted.get()
            });
            if is_failed {
                self.retire_agentless_session(session_id);
            }
        }
    }

    pub(super) fn handle_host_event(self: &Rc<Self>, event: HostEvent) {
        if self.keep_for_ready_shell(&event) {
            return;
        }
        match event {
            HostEvent::PromptDraft {
                session_id,
                draft,
                sent,
            } => {
                let is_gone = draft.is_none();
                match draft {
                    Some(draft) => self
                        .prompt_drafts
                        .borrow_mut()
                        .insert(session_id.clone(), draft),
                    None => self.prompt_drafts.borrow_mut().remove(&session_id),
                };
                if is_gone && sent != Some(false) {
                    self.note_design_agent_message(&session_id);
                }
            }
            HostEvent::UserInput { session_id, at } => {
                self.mark_user_input(&session_id);
                #[expect(clippy::cast_precision_loss, reason = "milliseconds since 1970 fit")]
                let at = at.map_or_else(|| self.now(), |at| at as f64);
                self.last_user_input_at.borrow_mut().insert(session_id, at);
            }
            #[expect(
                clippy::cast_precision_loss,
                reason = "JavaScript counts the output in the same way"
            )]
            HostEvent::Tap {
                session_id,
                data,
                end_offset,
            } => {
                self.emit(&ManagerEvent::DataTap {
                    session_id,
                    data,
                    end_offset: end_offset as f64,
                });
            }
            HostEvent::OutputSeen { session_id, .. } => self.note_output(&session_id),
            HostEvent::FirstOutput {
                session_id,
                in_alt_screen,
            } => {
                let Some(session) = self.registry.get(&session_id) else {
                    return;
                };
                if session.first_output_detected.replace(true) {
                    return;
                }
                if session.agent.is_none() {
                    self.mark_agent_ready(&session_id);
                }
                self.reassert_grid_of_booting_program(
                    &session_id,
                    ReassertTrigger::FirstOutput,
                    in_alt_screen,
                );
            }
            HostEvent::AgentOutput { session_id } => {
                let session = self.registry.get(&session_id);
                if let Some(session) =
                    session.filter(|session| session.agent_output_at.get().is_none())
                {
                    session.agent_output_at.set(Some(self.now()));
                    self.parts
                        .launches
                        .log_step(&session, LaunchStep::TypedLineRan);
                    self.parts.launches.note_typed_line_ran(&session);
                    self.set_start_slow(&session, false);
                    // The stand-in that was kept back counts from here, so whoever waits for it is told.
                    if session.reports_agent_start && session.agent_hook_observed_at.get().is_some()
                    {
                        self.note_agent_ran(&session, AgentRanBy::SyntheticEvent);
                    }
                }
                self.mark_agent_ready(&session_id);
            }
            HostEvent::AltScreen {
                session_id,
                in_alt_screen,
            } => {
                let Some(session) = self.registry.get(&session_id) else {
                    return;
                };
                self.in_alt_screen
                    .borrow_mut()
                    .insert(session_id.clone(), in_alt_screen);
                if !in_alt_screen {
                    return;
                }
                self.set_once(&session.alt_screen_entered_at);
                self.note_agent_ran(&session, AgentRanBy::AltScreen);
                self.mark_agent_ready(&session_id);
                self.reassert_grid_of_booting_program(
                    &session_id,
                    ReassertTrigger::AltScreenEnter,
                    true,
                );
                self.may_take_input.notify_waiters();
            }
            HostEvent::PasteMode {
                session_id,
                bracketed,
            } => {
                if self.registry.has(&session_id) {
                    self.bracketed_paste
                        .borrow_mut()
                        .insert(session_id, bracketed);
                    if bracketed {
                        self.may_take_input.notify_waiters();
                    }
                }
            }
            HostEvent::PtyIdle { session_id } => {
                if self.tracks_activity(&session_id) {
                    self.telemetry.notify_pty_idle(&session_id);
                }
            }
            HostEvent::PtyData { session_id } => {
                if self.tracks_activity(&session_id) {
                    self.telemetry.notify_pty_data(&session_id);
                }
            }
            HostEvent::AgentSessionId {
                session_id,
                captured_id,
            } => {
                let Some(session) = self.registry.get(&session_id) else {
                    return;
                };
                // A program on a host from before `quotedSessionIds` still reads one of these back. It then looks for
                // no other, so the agent's own id is left to the scan at a pause.
                if is_quoted_session_id(&captured_id, &session.quoted_session_ids.borrow()) {
                    return;
                }
                if !self.telemetry.has_agent_session_id(&session_id) {
                    self.telemetry.notify_agent_session_id(
                        &session_id,
                        &captured_id,
                        SessionIdCaptureSource::Output,
                    );
                }
            }
            HostEvent::StreamTelemetry {
                session_id,
                usage,
                events,
            } => {
                let Some(session) = self.registry.get(&session_id) else {
                    return;
                };
                if let Some(usage) = usage {
                    let account_id = session.account_id.borrow().clone();
                    let mut usage = *usage;
                    mark_rate_limits(
                        usage.rate_limits.as_deref_mut(),
                        session.agent_name.as_deref(),
                        account_id.as_deref(),
                    );
                    self.telemetry.set_session_usage(&session_id, usage);
                }
                if let Some(events) = events.filter(|events| !events.is_empty()) {
                    let suppresses = session
                        .agent
                        .as_ref()
                        .is_none_or(|agent| agent.stream_suppresses_output_guess());
                    self.telemetry
                        .ingest_events(&session_id, events, suppresses);
                }
            }
            HostEvent::ProgramStatus { session_id, facts } => {
                if let Some(session) = self.registry.get(&session_id) {
                    session.program_status.set(Some(facts));
                }
            }
            HostEvent::Trace {
                session_id,
                event,
                detail,
                ts,
            } => {
                let process = TerminalTraceProcess::PtyHost;
                self.parts
                    .trace
                    .record(&session_id, &event, detail, ts, process);
            }
            HostEvent::RemoteLink {
                host_id,
                state,
                detail,
            } => {
                if state == RemoteLinkState::Connected {
                    let was_down = self.hosts_with_link_down.borrow_mut().remove(&host_id);
                    if was_down {
                        self.note_link_restored(&host_id);
                    }
                } else {
                    self.hosts_with_link_down
                        .borrow_mut()
                        .insert(host_id.clone());
                }
                self.emit(&ManagerEvent::RemoteLink {
                    host_id,
                    state,
                    detail,
                });
            }
            HostEvent::HookFile {
                session_id,
                folder,
                name,
                content,
                claim,
            } => {
                self.emit(&ManagerEvent::RemoteHookFile(Box::new(RemoteHookFile {
                    session_id,
                    folder,
                    name,
                    content,
                    claim,
                })));
            }
            HostEvent::FileChunk {
                session_id,
                key,
                offset,
                reset,
                size,
                data,
            } => {
                self.emit(&ManagerEvent::RemoteFileChunk(Box::new(RemoteFileChunk {
                    session_id,
                    key,
                    offset,
                    reset,
                    size,
                    data,
                })));
            }
            HostEvent::RemoteSessions {
                host_id, adoptable, ..
            } => {
                if !adoptable.is_empty() {
                    let (host, count) = (label_of(&host_id), adoptable.len());
                    tracing::info!(
                        "[remote] host {host} runs {count} session(s) this app has not taken back"
                    );
                }
            }
            HostEvent::HandledError { code, error } => (self.parts.report_host_error)(code, &error),
            // The host's client deals with these.
            HostEvent::AppNapState { .. }
            | HostEvent::Exit { .. }
            | HostEvent::RawData { .. }
            | HostEvent::RawExit { .. }
            | HostEvent::CliSpawned { .. }
            | HostEvent::CliData { .. }
            | HostEvent::CliError { .. }
            | HostEvent::CliExit { .. }
            | HostEvent::CliClose { .. } => {}
        }
    }

    /// `cell ??= Date.now()`
    pub(super) fn set_once(&self, moment: &std::cell::Cell<Option<f64>>) {
        if moment.get().is_none() {
            moment.set(Some(self.now()));
        }
    }

    fn note_output(self: &Rc<Self>, session_id: &str) {
        let session = self.registry.get(session_id);
        if let Some(session) = &session {
            if session.first_output_at.get().is_none() {
                session.first_output_at.set(Some(self.now()));
                self.parts
                    .launches
                    .log_step(session, LaunchStep::FirstOutput);
            }
            session.last_output_at.set(Some(self.now()));
        }
        let engine = self.telemetry.engine();
        engine.mark_pty_chunk(session_id);
        engine.mark_pty_output(session_id);
        self.emit(&ManagerEvent::OutputSeen {
            session_id: session_id.to_owned(),
        });
        if session.is_some_and(|session| self.awaits_launch_start(&session)) {
            self.check_pending_launch_output(session_id);
        }
    }

    /// `subscribeDataTap(sessionId)`
    pub fn tap_output(&self, session_id: &str) -> DataTapHold {
        *self
            .data_taps
            .borrow_mut()
            .entry(session_id.to_owned())
            .or_default() += 1;
        self.publish_tapped();
        DataTapHold {
            manager: self.this.clone(),
            session_id: session_id.to_owned(),
        }
    }

    pub(super) fn publish_tapped(&self) {
        let session_ids = self.data_taps.borrow().keys().cloned().collect();
        self.post(HostCommand::SetTapped { session_ids });
    }

    #[must_use]
    pub fn host_pid(&self) -> Option<u32> {
        self.parts.host.transport().host_pid()
    }

    /// `setRemoteSessionRelay(relay)`
    pub fn set_relay(&self, relay: Rc<dyn RemoteRelay>) {
        *self.relay.borrow_mut() = Some(relay.clone());
        let files = relay.clone();
        let hears_files = self.events.on(EventKind::RemoteHookFile, move |event| {
            if let ManagerEvent::RemoteHookFile(file) = event {
                files.deliver(file);
            }
        });
        let chunks = relay.clone();
        let hears_chunks = self.events.on(EventKind::RemoteFileChunk, move |event| {
            if let ManagerEvent::RemoteFileChunk(chunk) = event {
                chunks.deliver_chunk(chunk);
            }
        });
        let listening: Vec<Subscription> = vec![hears_files, hears_chunks];
        *self.relay_listening.borrow_mut() = listening;
        let this = self.this.clone();
        relay.on_session_id_found(Box::new(move |session_id, agent_session_id| {
            if let Some(manager) = this.upgrade() {
                manager
                    .telemetry
                    .notify_inferred_agent_session_id(session_id, agent_session_id);
            }
        }));
    }

    /// `remoteTranscriptSettled(sessionId)`. `None` when no host has such a session.
    #[must_use]
    pub fn remote_transcript_settled(
        &self,
        session_id: &str,
    ) -> Option<futures_util::future::LocalBoxFuture<'static, ()>> {
        let relay = self.relay.borrow().clone()?;
        relay.transcript_settled(session_id)
    }

    /// `remoteHostRequest(request)`
    pub fn remote_host_request(
        self: &Rc<Self>,
        request: RemoteHostRequest,
    ) -> impl Future<Output = Result<Option<Value>, HostRequestError>> + 'static {
        let session_ids: Vec<String> = match &request {
            RemoteHostRequest::AddHost {
                sessions: Some(sessions),
                ..
            } => sessions
                .iter()
                .map(|session| session.session_id.clone())
                .collect(),
            _ => Vec::new(),
        };
        let answer = self.parts.host.transport().remote(request);
        let manager = self.clone();
        async move {
            let answer = answer.await?;
            for session_id in session_ids {
                let activity = manager.shown_activity(&session_id);
                if let Some(activity) = activity.filter(|activity| is_active(Some(*activity))) {
                    manager.post(HostCommand::SetActivity {
                        session_id,
                        activity,
                    });
                }
            }
            Ok(answer)
        }
    }

    /// `closeProjectInPtyHost(projectId)`: the host lets go of the project's database.
    pub fn close_project_in_host(
        self: &Rc<Self>,
        project_id: &str,
    ) -> impl Future<Output = ()> + 'static {
        // They end now, and nothing here has to wait for it.
        drop(self.end_ready_shells_of(project_id));
        let request = HostRequest::CloseProject {
            project_id: project_id.to_owned(),
        };
        let closed = self
            .parts
            .host
            .transport()
            .ask_json(request, RequestOptions::default());
        let manager = self.clone();
        async move {
            if let Err(error) = closed.await {
                let error = super::caught(&error);
                manager.report(&error, "project_close");
                tracing::warn!(
                    "[pty-host] closing a project database failed: {}",
                    logged(&error)
                );
            }
        }
    }

    pub(super) fn trace_failed_resize(
        &self,
        session_id: &str,
        event: &str,
        leg: &str,
        trigger: Option<ReassertTrigger>,
    ) {
        let message = format!(
            "Error: {}",
            kangentic_pty_lifecycle::pty_handle::PtyExitedError
        );
        let detail = match trigger {
            Some(trigger) => json!({ "trigger": trigger.as_str(), "leg": leg, "message": message }),
            None => json!({ "leg": leg, "message": message }),
        };
        self.trace(session_id, event, detail);
    }
}
