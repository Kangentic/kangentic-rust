//! Sessions whose agents work on while the app is replaced: what the next app needs to know of each, and how it takes one
//! over. Their terminals stay in the terminal host all that time.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{join_all, pending};
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_pty_host::client::KeptTerminal;
use kangentic_pty_host::host_link::handover::{AgentEnd, LastNumbers};
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::lifecycle::carried_session::{CarriedFiles, CarriedSession};
use kangentic_pty_lifecycle::lifecycle::session_spawn_flow::RejoinSpawn;
use kangentic_pty_lifecycle::pty_handle::PtyHandle;
use kangentic_pty_lifecycle::session_host::SessionHost as _;
use kangentic_shared_types::{
    ExitSequenceStep, LaunchStartPath, Number, ProgramStatusFacts, Session, SessionStatus,
    SpawnSessionInput,
};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use super::anchors::CarriedAnchors;
use super::grids::DEFAULT_PTY_GRID;
use super::spawning::{StartError, StartInput};
use super::{GracefulEnd, SessionManager};
use crate::agent::SessionAgent;
use crate::registry::{AgentRanBy, ManagedSession};
use crate::reports::launch::facts::label_of;
use crate::turns::{Answer, begin, within};

/// What the next app gets of one session. It holds what the user has typed and the variables of the agent, so it has no
/// `Debug` and is never written to the disk.
#[derive(Clone, Serialize, Deserialize)]
pub struct HandedOverSession {
    /// The start of the session, as far as it still counts. Its command is empty, because nobody types it again.
    pub input: SpawnSessionInput,
    pub terminal: KeptTerminal,
    session: CarriedSession,
    facts: CarriedFacts,
    anchors: CarriedAnchors,
    /// See `SessionManager::input_in_alternate_screen`.
    takes_input_in_alternate_screen: bool,
    took_prompt: bool,
    in_alternate_screen: Option<bool>,
    bracketed_paste: Option<bool>,
    prompt_draft: Option<String>,
    last_user_input_at: Option<f64>,
}

/// What became of the sessions of an earlier app.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TakenOver {
    pub sessions: Vec<Session>,
    /// Those whose agents were ended, by session.
    pub ended: Vec<String>,
}

/// An agent that works on when this app ends.
pub(super) struct LeavingAgent {
    handed_over: HandedOverSession,
    pty: Rc<dyn PtyHandle>,
    end: KeptEnd,
}

/// What the host and the next app need of the agents that work on.
pub struct LeavingAgents {
    pub sessions: Vec<HandedOverSession>,
    pub ends: Vec<AgentEnd>,
}

/// How often is looked whether the program of a terminal is gone, when the host says nothing of it any more.
const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(25);

/// How an agent ends whose session has no row.
struct KeptEnd {
    exit_sequence: Vec<ExitSequenceStep>,
    console_close_is_graceful: bool,
}

impl KeptEnd {
    fn of(
        session: &HandedOverSession,
        agent: Option<&dyn SessionAgent>,
        platform: Platform,
    ) -> Self {
        Self {
            exit_sequence: session.input.exit_sequence.clone().unwrap_or_default(),
            console_close_is_graceful: agent
                .is_some_and(|agent| agent.console_close_is_graceful(platform)),
        }
    }
}

/// What the row of a session has beyond its start.
macro_rules! carried_facts {
    ($($name:ident: $kind:ty,)+) => {
        #[derive(Clone, Serialize, Deserialize)]
        struct CarriedFacts {
            $($name: $kind,)+
            agent_ran_by: Option<String>,
            quoted_session_ids: Vec<String>,
            session_start_transcript: Option<(String, String)>,
        }

        impl CarriedFacts {
            fn of(session: &ManagedSession) -> Self {
                Self {
                    $($name: session.$name.get(),)+
                    agent_ran_by: session.agent_ran_by.get().map(|by| by.as_str().to_owned()),
                    quoted_session_ids: session.quoted_session_ids.borrow().clone(),
                    session_start_transcript: session.session_start_transcript.borrow().clone(),
                }
            }

            fn put_into(self, session: &ManagedSession) {
                $(session.$name.set(self.$name);)+
                let ran_by = self.agent_ran_by.as_deref();
                session.agent_ran_by.set(ran_by.and_then(AgentRanBy::from_text));
                *session.quoted_session_ids.borrow_mut() = self.quoted_session_ids;
                *session.session_start_transcript.borrow_mut() = self.session_start_transcript;
            }
        }
    };
}

carried_facts! {
    first_output_detected: bool,
    first_output_at: Option<f64>,
    last_output_at: Option<f64>,
    agent_output_at: Option<f64>,
    alt_screen_entered_at: Option<f64>,
    agent_start_observed_at: Option<f64>,
    agent_end_signaled_at: Option<f64>,
    agent_announced_end_at: Option<f64>,
    agent_hook_observed_at: Option<f64>,
    agent_hook_line_at: Option<f64>,
    agent_own_event_at: Option<f64>,
    agent_id_reported_at: Option<f64>,
    agent_ran_at: Option<f64>,
    ready_ceiling_at: Option<f64>,
    prompt_observed_at: Option<f64>,
    has_system_submit: bool,
    resize_applied_before_tui_ready: bool,
    program_status: Option<ProgramStatusFacts>,
}

impl SessionManager {
    /// Whether the agent of this session can work on without the app. Only a task's own agent that is past its start, on
    /// this computer: all others begin anew or are resumed after an update, as after any other end of the app.
    ///
    /// Nobody has tried it with an agent in a WSL distro, whose hooks reach the app on another way. So it is none.
    #[must_use]
    pub fn can_hand_over(&self, session_id: &str) -> bool {
        self.registry
            .get(session_id)
            .is_some_and(|session| self.agent_can_stay(&session))
    }

    fn agent_can_stay(&self, session: &ManagedSession) -> bool {
        let pty = session.pty.borrow();
        session.status.get() == SessionStatus::Running
            && pty.as_ref().is_some_and(|pty| pty.pid().is_some())
            && session.agent.is_some()
            && !session.task_id.is_empty()
            && !session.transient
            && session.workflow_id.is_none()
            && session.shell_for.is_none()
            && session.design_agent_for.is_none()
            && session.host_id.is_none()
            && session.cli_target.is_none()
            && !session.intentional_exit.get()
            && !self.is_hidden(&session.id)
            && self.first_output.has_emitted(&session.id)
    }

    /// Lets go of a session whose agent works on. This manager reads none of its files any more, and its row stays as it
    /// is. `None` when its agent cannot stay, and then nothing has changed.
    pub fn hand_over(&self, session_id: &str) -> Option<HandedOverSession> {
        let session = self.registry.get(session_id)?;
        if !self.agent_can_stay(&session) {
            return None;
        }
        let pty = session.pty.borrow().clone()?;
        let status_output_path = self.status.status_output_path(session_id);
        // What the agent has done until now belongs into the state, so the files are read first.
        let status = self.status.hand_over(session_id);
        let files = CarriedFiles::new(status, self.history.hand_over(session_id));
        let handed_over = HandedOverSession {
            session: CarriedSession {
                started_at: session.started_at.clone(),
                files,
                telemetry: self.telemetry.carried(session_id)?,
            },
            terminal: KeptTerminal {
                pty_id: pty.pty_id().0,
                session_id: session.id.clone(),
                pid: pty.pid()?,
                columns: pty.columns(),
                rows: pty.rows(),
            },
            input: input_of(&session, status_output_path),
            facts: CarriedFacts::of(&session),
            anchors: self.carried_anchors(session_id),
            takes_input_in_alternate_screen: self
                .input_in_alternate_screen
                .borrow()
                .contains(session_id),
            took_prompt: self.took_prompt.borrow().contains(session_id),
            in_alternate_screen: self.in_alt_screen.borrow().get(session_id).copied(),
            bracketed_paste: self.bracketed_paste.borrow().get(session_id).copied(),
            prompt_draft: self.prompt_drafts.borrow().get(session_id).cloned(),
            last_user_input_at: self.last_user_input_at.borrow().get(session_id).copied(),
        };
        self.session_files.detach_preserving_files(session_id);
        Some(handed_over)
    }

    /// `can_stay` says whether the host that runs now can outlive this version of the app. Without it every agent ends with
    /// the app.
    pub fn set_agents_can_stay(&self, can_stay: impl Fn() -> bool + 'static) {
        *self.agents_can_stay.borrow_mut() = Box::new(can_stay);
    }

    /// Whether an update of the app leaves this agent alone.
    #[must_use]
    pub fn works_on_through_an_update(&self, session_id: &str) -> bool {
        self.agents_can_stay.borrow()() && self.can_hand_over(session_id)
    }

    /// Has the host keep its news for the next app, and lets go of every session whose agent can work on. `false` when there
    /// is none, or when the host does not answer. Then the app ends as it does at any other time.
    pub fn begin_leaving(self: &Rc<Self>) -> Answer<bool> {
        let manager = self.clone();
        begin(&self.parts.main, async move {
            let ids = || {
                let rows = manager.registry.values().into_iter();
                rows.map(|session| session.id.clone())
                    .filter(|id| manager.works_on_through_an_update(id))
                    .collect::<Vec<_>>()
            };
            if ids().is_empty() {
                return false;
            }
            if let Err(error) = manager.parts.host.begin_handover().await {
                tracing::warn!(
                    "[SessionManager] The agents end with this app, because the host does not keep them: {error}"
                );
                return false;
            }
            // From here to the end nothing waits, so that no state is older than another.
            let leaving: Vec<_> = ids().iter().filter_map(|id| manager.leave(id)).collect();
            let is_any = !leaving.is_empty();
            manager.leaving.replace(leaving);
            is_any
        })
    }

    fn leave(&self, session_id: &str) -> Option<LeavingAgent> {
        let session = self.registry.get(session_id)?;
        let pty = session.pty.borrow().clone()?;
        let handed_over = self.hand_over(session_id)?;
        Some(LeavingAgent {
            handed_over,
            pty,
            end: KeptEnd {
                exit_sequence: session.exit_sequence.clone(),
                console_close_is_graceful: session.console_close_is_graceful,
            },
        })
    }

    /// Takes the sessions of [`Self::begin_leaving`] out of the list, so that the end of the others does not end them.
    /// Answers whether there are any.
    pub(super) fn set_leaving_apart(&self) -> bool {
        let leaving = self.leaving.borrow();
        for agent in &*leaving {
            let id = &agent.handed_over.terminal.session_id;
            if let Some(session) = self.registry.get(id) {
                for dispose in session.pty_disposables.take() {
                    dispose();
                }
            }
            self.registry.delete(id);
        }
        !leaving.is_empty()
    }

    /// The agents of [`Self::begin_leaving`].
    #[must_use]
    pub fn leaving_agents(&self) -> LeavingAgents {
        let leaving = self.leaving.borrow();
        LeavingAgents {
            sessions: leaving
                .iter()
                .map(|agent| agent.handed_over.clone())
                .collect(),
            ends: leaving
                .iter()
                .map(|agent| AgentEnd {
                    pty_id: agent.handed_over.terminal.pty_id,
                    exit_sequence: agent.end.exit_sequence.clone(),
                    console_close_is_graceful: agent.end.console_close_is_graceful,
                })
                .collect(),
        }
    }

    /// The host did not take the agents of [`Self::begin_leaving`]. So they end in order, and then the host.
    pub fn end_leaving(&self) -> Answer<()> {
        let endings: Vec<_> = self
            .leaving
            .take()
            .into_iter()
            .map(|agent| {
                let LeavingAgent {
                    handed_over,
                    pty,
                    end,
                } = agent;
                pty.seal_user_input();
                let (main, processes) =
                    (self.parts.main.clone(), Arc::clone(&self.parts.processes));
                let pid = handed_over.terminal.pid;
                self.parts.shutdown.end_gracefully(GracefulEnd {
                    pty,
                    exit_sequence: end.exit_sequence,
                    console_close_is_graceful: end.console_close_is_graceful,
                    clear_pty: Box::new(|| {}),
                    // The host may say nothing any more, so the process itself is looked for.
                    await_exit: Box::new(move |timeout| {
                        let (waits, processes) = (main.clone(), Arc::clone(&processes));
                        begin(&main, async move {
                            let gone = async {
                                while is_process_alive(&*processes, pid) {
                                    within(&waits, LOOKS_AGAIN_AFTER, pending::<()>()).await;
                                }
                            };
                            within(&waits, timeout, gone).await.is_some()
                        })
                    }),
                })
            })
            .collect();
        let transport = Arc::clone(self.parts.host.transport());
        begin(&self.parts.main, async move {
            join_all(endings).await;
            transport.shut_down(None);
        })
    }

    /// Knows the sessions that another app handed over, before the host tells anything of them. None of their tasks gets a
    /// second agent from here on. `last` are the numbers that the other app has given.
    pub fn hold_kept(&self, last: LastNumbers, sessions: Vec<HandedOverSession>) {
        let terminals = sessions.iter().map(|kept| kept.terminal.clone()).collect();
        self.parts.host.hold_kept(last, terminals);
        let by_id = sessions.into_iter();
        self.kept
            .borrow_mut()
            .extend(by_id.map(|kept| (kept.terminal.session_id.clone(), kept)));
    }

    /// Whether an agent of the earlier app still works on this task, and nobody has taken it over yet.
    pub(super) fn is_task_kept(&self, task_id: &str) -> bool {
        let kept = self.kept.borrow();
        kept.values().any(|kept| kept.input.task_id == task_id)
    }

    /// Goes on with each session of [`Self::hold_kept`]. One that cannot be shown here, or for which `find_agent` has none,
    /// is ended in order. Once its agent is gone its task can start one again.
    pub fn take_over_kept(
        self: &Rc<Self>,
        find_agent: impl Fn(&HandedOverSession) -> Option<Rc<dyn SessionAgent>> + 'static,
    ) -> Answer<TakenOver> {
        let manager = self.clone();
        begin(&self.parts.main, async move {
            let kept: Vec<_> = manager.kept.borrow().values().cloned().collect();
            let (mut taken_over, mut endings) = (TakenOver::default(), Vec::new());
            for session in kept {
                let id = session.terminal.session_id.clone();
                let agent = find_agent(&session);
                let end = KeptEnd::of(&session, agent.as_deref(), manager.parts.platform);
                let shown = match agent {
                    Some(agent) => manager.go_on_with(session, agent).await,
                    None => Ok(None),
                };
                match shown {
                    Ok(Some(session)) => {
                        manager.kept.borrow_mut().shift_remove(&id);
                        taken_over.sessions.push(session);
                    }
                    unshown => {
                        let why = unshown.err().map(|error| error.to_string());
                        tracing::warn!(
                            "[SessionManager] Session {} of the app before this one cannot be shown, so its agent ends: {}",
                            label_of(&id),
                            why.as_deref().unwrap_or(
                                "its tools, its record, its agent or its terminal is not there"
                            )
                        );
                        endings.push(manager.end_kept(id.clone(), end));
                        taken_over.ended.push(id);
                    }
                }
            }
            join_all(endings).await;
            taken_over
        })
    }

    /// Its task stays without an agent until the terminal has told of its exit.
    async fn end_kept(self: &Rc<Self>, session_id: String, end: KeptEnd) {
        let Some(pty) = self.parts.host.held_terminal(&session_id) else {
            self.kept.borrow_mut().shift_remove(&session_id);
            return;
        };
        let (tell, exited) = oneshot::channel::<()>();
        let (manager, id) = (self.this.clone(), session_id);
        let forgets = move |_| {
            if let Some(manager) = manager.upgrade() {
                // Nobody is left to hear what it printed.
                drop(manager.parts.host.release_held(&id));
                manager.kept.borrow_mut().shift_remove(&id);
            }
            // The wait for it may be over.
            let _ = tell.send(());
        };
        let listening = self.parts.host.on_pty_exit(pty.pty_id(), Box::new(forgets));
        // Only calling it takes the listener away.
        drop(listening);
        pty.seal_user_input();
        let exited = exited.map(|told| told.is_ok()).boxed_local().shared();
        let main = self.parts.main.clone();
        let ending = self.parts.shutdown.end_gracefully(GracefulEnd {
            pty,
            exit_sequence: end.exit_sequence,
            console_close_is_graceful: end.console_close_is_graceful,
            clear_pty: Box::new(|| {}),
            await_exit: Box::new(move |timeout| {
                let (waits, exited) = (main.clone(), exited.clone());
                let waiting = async move { within(&waits, timeout, exited).await == Some(true) };
                begin(&main, waiting)
            }),
        });
        ending.await;
    }

    async fn go_on_with(
        self: &Rc<Self>,
        handed_over: HandedOverSession,
        agent: Rc<dyn SessionAgent>,
    ) -> Result<Option<Session>, StartError> {
        let id = handed_over.terminal.session_id;
        let running = self.registry.get(&id);
        if let Some(session) = running.filter(|row| row.status.get() == SessionStatus::Running) {
            return Ok(Some(session.to_session()));
        }
        let Some(pty) = self.parts.host.held_terminal(&id) else {
            return Ok(None);
        };
        let start = StartInput {
            input: handed_over.input,
            agent: Some(agent),
            rebuild_command: None,
        };
        let rejoin = RejoinSpawn {
            pty,
            opening_text: None,
            carried: Some(Box::new(handed_over.session)),
        };
        let session = self.do_spawn(start, Some(rejoin)).await?;

        // From here on nothing waits, so nobody sees the session without these.
        if let Some(row) = self.registry.get(&id) {
            handed_over.facts.put_into(&row);
            let agent_session_id = row.agent_session_id.borrow().clone();
            if let Some(agent_session_id) = agent_session_id {
                self.remember_claimed_id(&agent_session_id, &id);
            }
        }
        self.take_over_anchors(&id, handed_over.anchors);
        let sets = [
            (
                &self.input_in_alternate_screen,
                handed_over.takes_input_in_alternate_screen,
            ),
            (&self.took_prompt, handed_over.took_prompt),
        ];
        for (sessions, _) in sets.into_iter().filter(|(_, is_one)| *is_one) {
            sessions.borrow_mut().insert(id.clone());
        }
        let own = |value: Option<bool>| value.map(|value| (id.clone(), value));
        self.in_alt_screen
            .borrow_mut()
            .extend(own(handed_over.in_alternate_screen));
        self.bracketed_paste
            .borrow_mut()
            .extend(own(handed_over.bracketed_paste));
        self.prompt_drafts
            .borrow_mut()
            .extend(handed_over.prompt_draft.map(|draft| (id.clone(), draft)));
        self.last_user_input_at
            .borrow_mut()
            .extend(handed_over.last_user_input_at.map(|at| (id.clone(), at)));
        self.mark_agent_ready(&id);
        for event in self.parts.host.release_held(&id) {
            self.handle_host_event(event);
        }
        Ok(Some(session))
    }
}

/// The start that gives this row again, without what only a program that starts needs.
fn input_of(session: &ManagedSession, status_output_path: Option<String>) -> SpawnSessionInput {
    let set = |is_set: bool| is_set.then_some(true);
    let grid = session.last_pty_grid.get().unwrap_or(DEFAULT_PTY_GRID);
    SpawnSessionInput {
        id: Some(session.id.clone()),
        task_id: session.task_id.clone(),
        project_id: session.project_id.clone(),
        command: String::new(),
        cwd: session.command_cwd.clone(),
        start_path: session
            .start_path
            .unwrap_or(LaunchStartPath::StartupRecovery),
        opening_prompt: session.opening_prompt,
        session_id_creation: session.session_id_creation,
        minted_agent_session_id: set(session.minted_agent_session_id),
        agent_cli_version: Some(session.agent_cli_version.clone()),
        agent_cli_path: Some(session.agent_cli_path.clone()),
        resume_evidence: Some(session.resume_evidence.clone()),
        env: session.adapter_env.clone(),
        status_output_path,
        events_output_path: session.events_output_path.clone(),
        resuming: Some(session.resuming),
        resumed_by: None,
        transient: None,
        workflow_id: None,
        shell_for: None,
        design_agent_for: None,
        design_agent_last_turn_ms: None,
        process_tag: None,
        command_terminal_slot: None,
        command_terminal_branch: None,
        agent_name: session.agent_name.clone(),
        account_id: Some(session.account_id.borrow().clone()),
        account_kind: Some(session.account_kind.clone()),
        permission_mode: Some(session.permission_mode.clone()),
        exit_sequence: Some(session.exit_sequence.clone()),
        agent_session_id: Some(session.agent_session_id.borrow().clone()),
        isolated_swimlane_id: session.isolated_swimlane_id.clone(),
        cols: Some(Number::from(grid.cols)),
        rows: Some(Number::from(grid.rows)),
        restored_grid: None,
        has_user_input: Some(session.has_user_input.get()),
        shell: Some(session.shell.clone()),
        cli_target: None,
        remote: None,
        seed_idle: None,
        hidden_until_adopted: None,
        input_in_alternate_screen: None,
        renderer_from: Some(session.renderer_from),
    }
}
