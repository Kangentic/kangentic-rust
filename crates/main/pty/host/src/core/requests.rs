//! The commands and requests of the app, each to where it belongs.

use std::rc::Rc;

use kangentic_agent_common::process::CliStopMode;
use kangentic_config::platform::{AppNapCheckOutcome, AppNapCheckResult};
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_pty_output::buffer::manager::{Replay, SessionStart};
use kangentic_pty_output::buffer::output_peek::PEEK_LINE_COUNT;
use kangentic_pty_output::process_tag::census::HostMemoryCensus;
use kangentic_pty_output::process_tag::reap::{
    StopProcessResult, TaggedReapResult, TaskProbeResult,
};
use kangentic_pty_output::process_tag::scan::ProcessIdentity as ScannedIdentity;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::remote_link::Answer;
use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::{FromPtyHostPortMessage, ScrollbackInvokeResult};
use kangentic_shared_types::{Is, LeftoverStopOutcome, Number};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::Core;
use super::history_view::HistoryViews;
use super::input::Port;
use crate::protocol::{
    DimensionStats, HostCommand, HostDiagnostics, HostMethod, HostRequest, PipelineStats,
    SeedFrame, object_of,
};

/// Takes the answer of a request, on the thread of the core.
pub(crate) type Reply = Box<dyn FnOnce(Answer)>;

fn answer(value: &impl Serialize) -> Answer {
    let value = serde_json::to_value(value).map_err(|error| RemoteError::new(error.to_string()))?;
    Ok(Some(value))
}

/// Answers once `work` is done. Its first step is taken in this call, as an async function of the original
/// takes it.
fn answer_later<T: Serialize>(
    reply: Reply,
    work: impl Future<Output = Result<T, RemoteError>> + 'static,
) {
    let mut work = Box::pin(async move { reply(work.await.and_then(|value| answer(&value))) });
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    if work.as_mut().poll(&mut context).is_pending() {
        // The task looks again at once, which gives the work a waker that counts.
        tokio::task::spawn_local(work);
    }
}

fn dev_only(method: HostMethod) -> Answer {
    Err(RemoteError::new(format!("{} is dev-only", method.as_str())))
}

/// Milliseconds as `Math.round` gives them.
fn rounded_ms(from: Instant, to: Instant) -> Number {
    Number::new(js::round((to - from).as_secs_f64() * 1_000.0))
}

impl<G: Grid + 'static> Core<G> {
    /// `handleRequest(method, params)`
    pub(crate) fn handle_request(self: &Rc<Self>, request: HostRequest, reply: Reply) {
        let method = request.method();
        let is_development = self.deps.trace.is_some();
        match request {
            HostRequest::Spawn(params) => {
                let (started, followed) = self.spawn(*params);
                reply(answer(&started));
                if let Some(followed) = followed {
                    self.follow(followed);
                }
            }
            HostRequest::SpawnRaw(params) => {
                let (started, followed) = self.spawn_raw(&params);
                reply(answer(&started));
                if let Some(followed) = followed {
                    self.follow(followed);
                }
            }
            HostRequest::GetScrollback { session_id, settle } => {
                let core = Rc::clone(self);
                answer_later(reply, async move {
                    Ok(core.scrollback(&session_id, settle).await)
                });
            }
            HostRequest::GetScrollbackForRenderer {
                session_id,
                settle,
                renderer_id,
                request_id,
                whole,
            } => {
                let core = Rc::clone(self);
                answer_later(reply, async move {
                    let replay = core.replay_for_window(&session_id, settle, whole);
                    Ok(core
                        .scrollback_for_renderer(replay, renderer_id, request_id)
                        .await)
                });
            }
            HostRequest::DrainWrites { pty_id } => {
                let pty = self.ptys.borrow().get(&pty_id).cloned();
                answer_later(reply, async move {
                    if let Some(pty) = pty {
                        pty.typing.drained().await;
                    }
                    Ok(true)
                });
            }
            HostRequest::GetPromptDraft { session_id } => {
                let draft = self.drafts.borrow().get(&session_id);
                reply(answer(&draft));
            }
            HostRequest::GetSerializedFrame { session_id, settle } => {
                let core = Rc::clone(self);
                answer_later(reply, async move {
                    Ok(core.seed_frame(&session_id, settle, None).await.frame)
                });
            }
            HostRequest::GetSeedFrame {
                session_id,
                settle,
                scrollback_lines,
            } => {
                let core = Rc::clone(self);
                answer_later(reply, async move {
                    Ok(core.seed_frame(&session_id, settle, scrollback_lines).await)
                });
            }
            HostRequest::GetRawScrollback {
                session_id,
                own_output_only,
                tail_chars,
            } => {
                let buffers = self.buffers.borrow();
                let ring = buffers.raw_scrollback(&session_id, own_output_only == Some(true));
                let units = tail_chars.and_then(|units| usize::try_from(units.as_i64()?).ok());
                let tail = units.map_or(ring, |units| js::last_units(ring, units));
                let tail = answer(&tail);
                drop(buffers);
                reply(tail);
            }
            HostRequest::GetOutputPeek { session_id } => {
                let lines = self
                    .buffers
                    .borrow()
                    .output_peek(&session_id, PEEK_LINE_COUNT);
                reply(answer(&lines));
            }
            HostRequest::OpenHistoryView { session_id } => {
                let opening =
                    HistoryViews::open(Rc::clone(&self.history_views), Rc::clone(self), session_id);
                answer_later(reply, async move { Ok(opening.await) });
            }
            HostRequest::GetDiagnostics {} => reply(answer(&self.diagnostics())),
            HostRequest::Ping {} => reply(answer(&"pong")),
            HostRequest::CloseProject { project_id } => {
                let transcripts = self.deps.transcripts.as_ref();
                let closed = transcripts.map(|transcripts| transcripts.close_project(&project_id));
                answer_later(reply, async move {
                    if let Some(closed) = closed {
                        closed.await;
                    }
                    Ok(true)
                });
            }
            HostRequest::Exec(request) => {
                let answered = self.deps.programs.exec(*request);
                answer_later(reply, async move { Ok(answered.await) });
            }
            HostRequest::ListProcesses { shell_pid } => {
                let listed = self.list_processes_for(shell_pid);
                answer_later(reply, async move { Ok(listed.await) });
            }
            HostRequest::ReapTaggedProcesses(request) => {
                let without = TaggedReapResult::default();
                answer_later(
                    reply,
                    self.ask_reaper(without, |reaper| reaper.reap(request)),
                );
            }
            HostRequest::StopReportedProcess(request) => {
                let without = StopProcessResult::answer(LeftoverStopOutcome::Failed);
                answer_later(
                    reply,
                    self.ask_reaper(without, move |reaper| reaper.stop(&request)),
                );
            }
            HostRequest::CheckReportedProcesses { identities } => {
                let without = vec![None; identities.len()];
                let identities = identities.into_iter().map(|identity| ScannedIdentity {
                    pid: identity.pid,
                    start_key: identity.start_key,
                });
                let identities: Vec<_> = identities.collect();
                let check =
                    self.ask_reaper(without, move |reaper| reaper.check_running(&identities));
                answer_later(reply, check);
            }
            HostRequest::ProbeTaskProcesses(request) => {
                let without = TaskProbeResult {
                    entries: Vec::new(),
                    failed: true,
                };
                answer_later(
                    reply,
                    self.ask_reaper(without, move |reaper| reaper.probe(&request)),
                );
            }
            HostRequest::CensusHostMemory(request) => {
                let without = HostMemoryCensus::empty(self.on_windows(), true);
                answer_later(
                    reply,
                    self.ask_reaper(without, move |reaper| reaper.census(&request)),
                );
            }
            HostRequest::AwaitAgentExit { task_ids } => {
                let waited = self.await_agent_exit(&task_ids);
                answer_later(reply, async move { Ok(waited.await) });
            }
            HostRequest::AppNapSelfCheck {} => reply(answer(&self.app_nap_self_check())),
            HostRequest::Remote(_) => {
                reply(Err(RemoteError::new("SSH hosts are not available here")));
            }
            HostRequest::DevArmRoundTripProbe { .. }
            | HostRequest::DevReadRoundTripProbe {}
            | HostRequest::DevLagReport {}
                if !is_development =>
            {
                reply(dev_only(method));
            }
            HostRequest::DevArmRoundTripProbe { duration_ms } => {
                reply(answer(&self.deps.probe.arm(duration_ms.get())));
            }
            HostRequest::DevReadRoundTripProbe {} => reply(answer(&self.deps.probe.read())),
            HostRequest::DevLagReport {} => reply(answer(&self.deps.monitor.report())),
        }
    }

    pub(super) async fn scrollback(&self, session_id: &str, settle: bool) -> String {
        if settle {
            self.wait_for_repaint(session_id).await;
        }
        self.with_buffers(|buffers, _| buffers.replay_snapshot(session_id))
    }

    /// The same for a window, which takes only the end of a long output unless it asks for the `whole`.
    pub(super) async fn replay_for_window(
        &self,
        session_id: &str,
        settle: bool,
        whole: bool,
    ) -> Replay {
        if settle {
            self.wait_for_repaint(session_id).await;
        }
        self.with_buffers(|buffers, _| buffers.replay_for_window(session_id, whole))
    }

    /// `getScrollbackForRenderer(params)`. The answer goes through the port that asked, after the output that was
    /// sent before it. A window that got another port meanwhile asks again there.
    ///
    /// The original can also fail to make the scrollback, and tells that port so (`scrollbackFailed`). Nothing
    /// here can.
    async fn scrollback_for_renderer(
        &self,
        replay: impl Future<Output = Replay>,
        renderer_id: u64,
        request_id: u64,
    ) -> ScrollbackInvokeResult {
        let port = || self.ports.borrow().get(&renderer_id).cloned();
        let number = |port: &Port| port.number;
        let asking = port().as_ref().map(number);
        let Replay { text: data, is_cut } = replay.await;
        let port = port().filter(|port| asking.is_none_or(|asking| asking == port.number));
        let Some(port) = port else {
            return ScrollbackInvokeResult::Returned {
                sent_to_port: Is,
                data,
                is_cut,
            };
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "a window counts its requests from one"
        )]
        let request_id = Number::new(request_id as f64);
        port.post(&FromPtyHostPortMessage::Scrollback {
            request_id,
            data,
            is_cut,
        });
        ScrollbackInvokeResult::SentToPort { sent_to_port: Is }
    }

    async fn seed_frame(&self, session_id: &str, settle: bool, lines: Option<u32>) -> SeedFrame {
        let settle_started = Instant::now();
        if settle {
            self.wait_for_repaint(session_id).await;
        }
        let serialize_started = Instant::now();
        let lines = lines.map(|lines| lines as usize);
        let seed = self.buffers.borrow().seed_frame(session_id, lines);
        SeedFrame {
            frame: seed.frame,
            barrier_offset: seed.barrier_offset as u64,
            settle_ms: rounded_ms(settle_started, serialize_started),
            serialize_ms: rounded_ms(serialize_started, Instant::now()),
        }
    }

    /// `getDiagnostics()`
    fn diagnostics(&self) -> HostDiagnostics {
        let (buffers, backpressure) = (self.buffers.borrow(), self.backpressure.borrow());
        let mut diagnostics = HostDiagnostics::default();
        for session_id in buffers.session_ids() {
            let buffer = buffers.buffer_stats(session_id);
            diagnostics.pipeline.push(PipelineStats {
                session_id: session_id.to_owned(),
                pending_bytes: buffer.map_or(0, |buffer| buffer.pending as u64),
                scrollback_bytes: buffer.map_or(0, |buffer| buffer.scrollback as u64),
                paused: backpressure.is_paused(session_id),
                in_flight_bytes: backpressure.in_flight(session_id) as u64,
            });
            if let Some(state) = buffers.dimension_state(session_id) {
                diagnostics.dimensions.push(DimensionStats {
                    session_id: session_id.to_owned(),
                    last_cols: u32::try_from(state.columns).unwrap_or(u32::MAX),
                    last_rows: u32::try_from(state.rows).unwrap_or(u32::MAX),
                    pending_repaint_at: state
                        .pending_repaint_at_ms
                        .and_then(|at| u64::try_from(at).ok()),
                    pending_repaint_stacked: state.is_repaint_stacked,
                    in_alt_screen: state.in_alt_screen,
                    geometry_changed_at_ring_index: state.geometry_changed_at.map(|at| at as u64),
                });
            }
        }
        diagnostics
    }

    fn app_nap_self_check(&self) -> AppNapCheckResult {
        self.app_nap.as_ref().map_or(
            AppNapCheckResult {
                outcome: AppNapCheckOutcome::Unsupported,
                error_name: None,
            },
            |app_nap| app_nap.activity.self_check(),
        )
    }

    fn note_quoted_session_ids(&self, session_id: &str, session_ids: Vec<String>) {
        if !session_ids.is_empty()
            && let Some(session) = self.session(session_id)
        {
            session.note_quoted_session_ids(session_ids);
        }
    }

    /// `handleCommand(command)`
    pub(crate) fn handle_command(self: &Rc<Self>, command: HostCommand) {
        match command {
            HostCommand::Write {
                pty_id,
                data,
                quoted_session_ids,
            } => {
                if let Some(raw) = self.raw_ptys.borrow().get(&pty_id) {
                    // It fails once the program has ended, and its exit is told on its own.
                    let _ = raw.root.terminal.write(&data);
                } else if let Some(pty) = self.running_pty(pty_id) {
                    self.note_quoted_session_ids(&pty.session_id, quoted_session_ids);
                    self.stamp_input(&pty.session_id, &data);
                    // It fails once the program has ended, and its exit is told on its own.
                    let _ = pty.root.terminal.write(&data);
                }
            }
            HostCommand::EnqueueWrite {
                pty_id,
                data,
                origin,
                quoted_session_ids,
            } => {
                if let Some(pty) = self.running_pty(pty_id) {
                    self.note_quoted_session_ids(&pty.session_id, quoted_session_ids);
                    if !pty.typing.is_sealed.get() {
                        self.enqueue_write(&pty, &data, origin);
                    }
                }
            }
            HostCommand::SealUserInput { pty_id } => {
                if let Some(pty) = self.ptys.borrow().get(&pty_id) {
                    pty.typing.is_sealed.set(true);
                    pty.typing.drop_queue();
                }
            }
            HostCommand::ResizePty { pty_id, cols, rows } => self.resize_pty(pty_id, cols, rows),
            HostCommand::ResizeBuffer {
                session_id,
                cols,
                rows,
            } => {
                self.with_buffers(|buffers, now| {
                    buffers.on_resize(&session_id, cols as usize, rows as usize, now)
                });
            }
            HostCommand::MarkResized { session_id } => {
                #[expect(clippy::cast_precision_loss, reason = "a time of day fits a double")]
                let now = self.now() as f64;
                self.resizes.borrow_mut().notify_resize(&session_id, now);
            }
            HostCommand::ResetTerminalModes {
                session_id,
                keep_input_modes,
            } => self.reset_terminal_modes(&session_id, keep_input_modes),
            HostCommand::CloseHistoryView { session_id } => {
                self.history_views.close(&**self, &session_id)
            }
            HostCommand::Kill { pty_id } => {
                if !self.kill_raw(pty_id) {
                    self.kill(pty_id);
                }
            }
            HostCommand::SetRendererFocus {
                renderer_id,
                session_ids,
            } => self.set_renderer_focus(renderer_id, session_ids),
            HostCommand::ForgetRenderer { renderer_id } => self.forget_renderer(renderer_id),
            HostCommand::SetTapped { session_ids } => {
                *self.attention.tapped.borrow_mut() = session_ids.into_iter().collect();
            }
            HostCommand::ReleaseBackpressure { session_ids } => {
                for session_id in session_ids {
                    self.backpressure.borrow_mut().release(&session_id);
                }
            }
            HostCommand::SetActivity {
                session_id,
                activity,
            } => {
                if let Some(session) = self.session(&session_id) {
                    session.activity.set(Some(activity));
                    if session.pty.borrow().is_some() {
                        self.note_remote_activity(&session_id, activity);
                    }
                }
            }
            HostCommand::SetAgentSessionIdKnown { session_id } => {
                if let Some(session) = self.session(&session_id) {
                    session.know_agent_session_id();
                }
            }
            HostCommand::FinalizeTranscript { session_id } => {
                self.transcripts.borrow_mut().flush(&session_id);
            }
            HostCommand::RemoveSession { session_id } => self.drop_session(&session_id),
            // It keeps the original from starting a terminal a second time, which nothing here does.
            HostCommand::CancelSpawn { .. } => {}
            HostCommand::InitSession {
                session_id,
                scrollback,
                cols,
            } => {
                let start = SessionStart {
                    previous_scrollback: scrollback,
                    columns: cols as usize,
                    ..SessionStart::default()
                };
                self.with_buffers(|buffers, now| buffers.init_session(&session_id, start, now));
                self.mirror_alt_screen(&session_id);
            }
            HostCommand::CliSpawn { params } => self.deps.programs.start_cli(params),
            HostCommand::CliWrite { process_id, data } => {
                self.deps.programs.write_cli(process_id, &data)
            }
            HostCommand::CliEndInput { process_id, data } => {
                self.deps
                    .programs
                    .end_cli_input(process_id, data.as_deref());
            }
            HostCommand::CliStop { process_id, mode } => {
                self.deps
                    .programs
                    .stop_cli(process_id, mode.unwrap_or(CliStopMode::Tree));
            }
            HostCommand::Shutdown { .. } => self.shut_down(),
        }
    }

    fn resize_pty(&self, pty_id: u64, cols: u32, rows: u32) {
        if let Some(raw) = self.raw_ptys.borrow().get(&pty_id) {
            // It fails once the program has ended, and its exit is told on its own.
            let _ = raw.root.terminal.resize(cols, rows);
            if let Some(screen) = &raw.screen {
                screen.borrow_mut().resize(cols as usize, rows as usize);
            }
            return;
        }
        let Some(pty) = self.running_pty(pty_id) else {
            return;
        };
        if let Err(error) = pty.root.terminal.resize(cols, rows) {
            let message = format!("Error: {error}");
            let detail = json!({ "cols": cols, "rows": rows, "message": message });
            self.trace(&pty.session_id, "resize-failed", object_of(&detail));
        }
    }

    /// `finalizeTranscripts()`
    pub(crate) fn finalize_transcripts(&self) {
        self.transcripts.borrow_mut().flush_all();
    }

    /// The app quits. It has already sent each session its kill, or its exit keys.
    fn shut_down(&self) {
        self.is_shutting_down.set(true);
        if let Some(app_nap) = &self.app_nap {
            app_nap.holder.dispose();
        }
        self.stale_check_at.set(None);
        self.finalize_transcripts();
        let raw: Vec<u64> = self.raw_ptys.borrow().keys().copied().collect();
        for pty_id in raw {
            self.kill_raw(pty_id);
        }
        self.deps.programs.stop_all_cli();
    }

    /// The error for a request this core does not have.
    pub(crate) fn unknown_method(method: &str) -> RemoteError {
        RemoteError::new(format!("unknown pty host method: {method}"))
    }

    /// Asks with the name and the parameters a request has as JSON.
    pub(crate) fn handle_json_request(self: &Rc<Self>, method: &str, params: Value, reply: Reply) {
        match HostRequest::read(method, params) {
            Some(request) => self.handle_request(request, reply),
            None => reply(Err(Self::unknown_method(method))),
        }
    }
}
