//! The terminal of one window: which session it shows, and its start, its change of branch and its end. In the
//! original this is in `CommandTerminalWindow.tsx`.
//!
//! A start can end long after its window is gone, so nothing here belongs to the component.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::use_hook;
use kangentic_artifact_viewer::bridge::messages::sessions::OnExit;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::command_terminal::COMMAND_TERMINAL_SLOT_TAKEN_ERROR_NAME;
use kangentic_shared_domain::sessions::is_live_session_status;
use kangentic_shared_types::{AppConfig, Session, SessionStatus, SpawnTransientSessionResult};
use kangentic_ui_hooks::ipc_error::{ipc_error_class_name, ipc_failure_toast_fields};
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::sessions::{
    SessionField, TransientKillOutcome, TransientSpawnError, TransientSpawnOptions,
    find_adoptable_transient_session, transient_key,
};
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{SessionState, Shared, Subscription};
use kangentic_ui_utils_board::board_prompt_start::{
    start_board_prompt_in_background, toast_board_prompt_failed, toast_board_prompt_start_warnings,
};
use kangentic_ui_utils_text::page::TimerId;

use crate::command_terminal_browser::{
    drop_browser_of_failed_start, hydrate_command_terminal_browser,
};
use crate::command_terminal_context::{
    CommandTerminalLayerContext, NextSlotOutcome, RefusedCommandTerminalStart,
    use_command_terminal_layer,
};
use crate::command_terminal_layer::{
    LayerActions, change_layout_around, find, show_landed_start, windows_of,
};
use crate::command_terminal_page::{CommandTerminalPage, failure_toast};
use crate::command_terminal_pane::TerminalGrid;
use crate::stop_command_terminal::kill_command_terminal_in_slot;

/// How long a window waits for the terminal that takes the place of one that went.
const RESPAWN_ADOPT_TIMEOUT_MS: f64 = 60_000.0;

/// The branch a terminal is on when nobody picked another one.
pub(crate) fn default_branch_of(config: &AppConfig) -> String {
    let branch = &config.git.default_base_branch;
    if branch.is_empty() {
        "main".to_owned()
    } else {
        branch.clone()
    }
}

/// The session a window finds in its slot when it opens.
#[derive(Clone)]
enum MountAttach {
    /// The slot is paired with it already.
    Reattach(Shared<Session>),
    Adopt(Shared<Session>),
}

impl MountAttach {
    fn session(&self) -> &Shared<Session> {
        match self {
            Self::Reattach(session) | Self::Adopt(session) => session,
        }
    }
}

fn resolve_mount_attach(page: &CommandTerminalPage, slot: &str) -> Option<MountAttach> {
    let project_id = page.project_id()?;
    let state = page.sessions.get();
    let paired = state
        .transient_sessions
        .get(&transient_key(&project_id, slot));
    let paired = paired.and_then(|entry| {
        let mut sessions = state.sessions.iter();
        sessions.find(|session| session.id == entry.session_id)
    });
    if let Some(session) = paired.filter(|session| is_live_session_status(session.status)) {
        return Some(MountAttach::Reattach(session.clone()));
    }
    adoptable(&state, &project_id, slot).map(MountAttach::Adopt)
}

fn adoptable(state: &SessionState, project_id: &str, slot: &str) -> Option<Shared<Session>> {
    find_adoptable_transient_session(&state.sessions, &state.transient_sessions, project_id, slot)
        .cloned()
}

fn has_first_output(state: &SessionState, session_id: &str) -> bool {
    state.session_first_output.get(session_id) == Some(&true)
}

fn is_still_booting(state: &SessionState, session: &Session) -> bool {
    session.status == SessionStatus::Queued
        || (session.resuming && !has_first_output(state, &session.id))
}

/// The error of a start, as the original throws it.
fn thrown(error: TransientSpawnError) -> CaughtError {
    match error {
        TransientSpawnError::Refused(refusal) => CaughtError {
            name: Some(RefusalError::NAME.to_owned()),
            message: refusal.to_string(),
            ..CaughtError::default()
        },
        TransientSpawnError::Failed(error) => error,
    }
}

/// What the window draws of its terminal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShownTerminal {
    pub session_id: Option<String>,
    /// Whether the terminal shows, though its agent has not drawn anything.
    pub is_ready: bool,
    /// Whether the start continues a conversation.
    pub is_resuming: bool,
    pub is_stopping: bool,
}

pub struct WindowTerminal {
    page: CommandTerminalPage,
    window_id: String,
    slot: String,
    pub grid: TerminalGrid,
    pub shown: Live<ShownTerminal>,
    layer: CommandTerminalLayerContext,
    /// What the layer did when the window opened. A start that is refused after a change of project goes nowhere.
    first_layer: LayerActions,
    attach: Option<MountAttach>,
    /// The session the window stands for now. It is set before the window is drawn with it.
    live_session_id: RefCell<Option<String>>,
    respawn_timer: Cell<Option<TimerId>>,
}

/// What a start is for.
struct Start {
    project_id: String,
    resume_agent_session_id: Option<String>,
    board_prompt_id: Option<String>,
    /// The terminal the window took before the start had an answer.
    early_session_id: Rc<RefCell<Option<String>>>,
}

impl WindowTerminal {
    pub fn new(
        page: &CommandTerminalPage,
        layer: CommandTerminalLayerContext,
        window_id: &str,
        slot: &str,
    ) -> Rc<Self> {
        let attach = resolve_mount_attach(page, slot);
        let state = page.sessions.get();
        let is_resume_asked = || {
            page.project_id().is_some_and(|project_id| {
                let key = transient_key(&project_id, slot);
                let prompt = state.pending_command_terminal_prompts.get(&key);
                prompt.is_none_or(String::is_empty)
                    && state.pending_command_terminal_resumes.contains_key(&key)
            })
        };
        let session = attach.as_ref().map(MountAttach::session);
        let session_id = session.map(|session| session.id.clone());
        let shown = Live::<ShownTerminal>::default();
        shown.set(|shown| {
            shown.0 = ShownTerminal {
                session_id: session_id.clone(),
                is_ready: session.is_some_and(|session| !is_still_booting(&state, session)),
                is_resuming: session.is_some_and(|session| session.resuming) || is_resume_asked(),
                is_stopping: false,
            };
        });
        Rc::new(Self {
            page: page.clone(),
            window_id: window_id.to_owned(),
            slot: slot.to_owned(),
            grid: TerminalGrid::default(),
            shown,
            first_layer: layer.actions(),
            layer,
            attach,
            live_session_id: RefCell::new(session_id),
            respawn_timer: Cell::default(),
        })
    }

    /// Changes the layout of the window, and has its terminals keep their picture over it.
    pub fn change_layout(&self, change: impl FnOnce()) {
        let frame = find(&format!(
            "[data-testid=\"window-frame-{}\"]",
            self.window_id
        ));
        change_layout_around(&self.page, frame, change);
    }

    fn close_window(&self) {
        self.change_layout(|| windows_of(&self.page).close_window(&self.window_id));
    }

    fn show_session(&self, session_id: &str) {
        self.live_session_id.replace(Some(session_id.to_owned()));
        self.shown
            .set(|shown| shown.0.session_id = Some(session_id.to_owned()));
    }

    /// Takes the terminal the window found, or starts one. False when no project is open.
    pub fn open(self: &Rc<Self>) -> bool {
        let Some(project_id) = self.page.project_id() else {
            return false;
        };
        match &self.attach {
            Some(MountAttach::Reattach(_)) => {}
            Some(MountAttach::Adopt(session)) => self.adopt(&project_id, session),
            None => self.start(project_id),
        }
        true
    }

    fn adopt(&self, project_id: &str, session: &Session) {
        self.page
            .sessions
            .set(|state| state.adopt_transient_session(project_id, &self.slot, session));
    }

    fn start(self: &Rc<Self>, project_id: String) {
        let sessions = &self.page.sessions;
        let prompt = sessions.take_command_terminal_prompt(&project_id, &self.slot);
        let board_prompt_id = prompt.filter(|id| !id.is_empty());
        let resume_agent_session_id = if board_prompt_id.is_some() {
            None
        } else {
            sessions.take_command_terminal_resume(&project_id, &self.slot)
        };
        let start = Rc::new(Start {
            project_id,
            resume_agent_session_id,
            board_prompt_id,
            early_session_id: Rc::default(),
        });
        // A prompt is delivered before the start answers, and its terminal shows meanwhile.
        let pairing = start
            .board_prompt_id
            .is_some()
            .then(|| self.pair_early(&start));
        let started = sessions.spawn_transient_session(
            &self.slot,
            TransientSpawnOptions {
                resume_agent_session_id: start.resume_agent_session_id.clone(),
                board_prompt_id: start.board_prompt_id.clone(),
                has_moved_on: Some(Box::new({
                    let (terminal, start) = (Rc::clone(self), Rc::clone(&start));
                    move || terminal.has_moved_on(&start)
                })),
                ..TransientSpawnOptions::default()
            },
        );
        let terminal = Rc::clone(self);
        drop(self.page.start(async move {
            match started.await {
                Ok(result) => terminal.have_started(&start, &result),
                Err(error) => terminal.have_failed_to_start(&start, &thrown(error)),
            }
            drop(pairing);
        }));
    }

    fn pair_early(self: &Rc<Self>, start: &Rc<Start>) -> Subscription {
        let (terminal, start) = (Rc::clone(self), Rc::clone(start));
        self.page.sessions.store().subscribe(move |state, changed| {
            let is_about_terminals = |field: &SessionField| {
                matches!(
                    field,
                    SessionField::Sessions | SessionField::TransientSessions
                )
            };
            if start.early_session_id.borrow().is_some() || !changed.iter().any(is_about_terminals)
            {
                return;
            }
            if let Some(session) = adoptable(state, &start.project_id, &terminal.slot) {
                start.early_session_id.replace(Some(session.id.clone()));
                terminal.live_session_id.replace(Some(session.id.clone()));
                terminal.adopt(&start.project_id, &session);
                terminal.show_session(&session.id);
            }
        })
    }

    /// Whether the slot has another terminal by now than the one this start gave it.
    fn has_moved_on(&self, start: &Start) -> bool {
        let early = start.early_session_id.borrow();
        let Some(early) = early.as_ref() else {
            return false;
        };
        let state = self.page.sessions.get();
        let paired = state
            .transient_sessions
            .get(&transient_key(&start.project_id, &self.slot));
        paired.map(|entry| &entry.session_id) != Some(early)
    }

    fn have_started(self: &Rc<Self>, start: &Start, result: &SpawnTransientSessionResult) {
        if self.has_moved_on(start) {
            return;
        }
        self.show_session(&result.session.id);
        show_landed_start(&self.page, &start.project_id, &self.slot);
        self.take_pending_resume();
        if start.board_prompt_id.is_some() {
            toast_board_prompt_start_warnings(&self.page, &start.project_id, result);
        } else {
            self.toast_checkout_error(result);
        }
    }

    fn toast_checkout_error(&self, result: &SpawnTransientSessionResult) {
        if let Some(error) = result
            .checkout_error
            .as_ref()
            .filter(|error| !error.is_empty())
        {
            self.page.toasts.add_toast(NewToast::timed(
                ToastVariant::Warning,
                t!("Couldn't check out branch"),
                error.clone(),
            ));
        }
    }

    fn have_failed_to_start(&self, start: &Start, error: &CaughtError) {
        let page = &self.page;
        if ipc_error_class_name(error).as_deref() == Some(COMMAND_TERMINAL_SLOT_TAKEN_ERROR_NAME) {
            let outcome = self
                .first_layer
                .start_in_next_slot(&RefusedCommandTerminalStart {
                    window_id: self.window_id.clone(),
                    slot: self.slot.clone(),
                    resume_agent_session_id: start.resume_agent_session_id.clone(),
                    board_prompt_id: start.board_prompt_id.clone(),
                });
            match (outcome, &start.board_prompt_id) {
                (NextSlotOutcome::Moved, _) => return,
                (NextSlotOutcome::PanelGone, Some(prompt_id)) => {
                    self.start_prompt_in_background(&start.project_id, prompt_id);
                    return;
                }
                _ => {}
            }
        }
        if start.board_prompt_id.is_some() {
            page.report_failure("launch_board_prompt", error);
            if !self.has_moved_on(start) {
                toast_board_prompt_failed(page, &start.project_id, error, ipc_failure_toast_fields);
                self.close_window();
            }
            return;
        }
        page.report_failure("spawn", error);
        let title = if start.resume_agent_session_id.is_some() {
            t!("Couldn't resume conversation")
        } else {
            t!("Couldn't start Command Terminal")
        };
        page.toasts.add_toast(failure_toast(title, error));
        drop_browser_of_failed_start(page, &start.project_id, &self.slot);
        self.close_window();
    }

    fn start_prompt_in_background(&self, project_id: &str, prompt_id: &str) {
        let (page, project_id, prompt_id) = (
            self.page.clone(),
            project_id.to_owned(),
            prompt_id.to_owned(),
        );
        drop(self.page.start(async move {
            start_board_prompt_in_background(
                &page,
                &page.failures,
                ipc_failure_toast_fields,
                &project_id,
                &prompt_id,
                None::<fn(&str)>,
            )
            .await;
        }));
    }

    /// Ends the terminal for one that takes its place.
    async fn stop_for_respawn(&self, project_id: &str) {
        let sessions = &self.page.sessions;
        let killed = sessions.kill_transient_session_by_slot(project_id, &self.slot, true);
        if killed.await == TransientKillOutcome::Failed {
            self.page.toasts.add_toast(NewToast::timed(
                ToastVariant::Warning,
                t!("Couldn't stop the old terminal"),
                t!("Its process may still be running."),
            ));
        }
        self.shown.set(|shown| {
            shown.0.session_id = None;
            shown.0.is_ready = false;
        });
    }

    async fn spawn_in_slot(
        self: &Rc<Self>,
        options: TransientSpawnOptions,
    ) -> Result<SpawnTransientSessionResult, CaughtError> {
        let started = self
            .page
            .sessions
            .spawn_transient_session(&self.slot, options);
        let result = started.await.map_err(thrown)?;
        self.show_session(&result.session.id);
        self.take_pending_resume();
        Ok(result)
    }

    fn set_resuming(&self, is_resuming: bool) {
        self.shown.set(|shown| shown.0.is_resuming = is_resuming);
    }

    /// Starts the terminal again on another branch. An empty name is the default one.
    pub fn change_branch(self: &Rc<Self>, branch: String) {
        let Some(project_id) = self.page.project_id() else {
            return;
        };
        let branch = if branch.is_empty() {
            default_branch_of(&self.page.configs.get().config)
        } else {
            branch
        };
        let grid = self.grid.now();
        self.live_session_id.replace(None);
        let terminal = Rc::clone(self);
        drop(self.page.start(async move {
            terminal.stop_for_respawn(&project_id).await;
            terminal.set_resuming(false);
            let options = TransientSpawnOptions {
                branch: Some(branch),
                grid,
                ..TransientSpawnOptions::default()
            };
            match terminal.spawn_in_slot(options).await {
                Ok(result) => terminal.toast_checkout_error(&result),
                Err(error) => {
                    terminal.page.report_failure("branch_switch", &error);
                    let toast = failure_toast(t!("Couldn't switch branch"), &error);
                    terminal.page.toasts.add_toast(toast);
                }
            }
        }));
    }

    /// Continues an ended conversation in this window, in place of its terminal.
    fn resume_in_place(self: &Rc<Self>, project_id: String, agent_session_id: String) {
        let grid = self.grid.now();
        let state = self.page.sessions.get();
        let paired = state
            .transient_sessions
            .get(&transient_key(&project_id, &self.slot));
        let branch = paired.and_then(|entry| entry.branch.clone());
        self.live_session_id.replace(None);
        let terminal = Rc::clone(self);
        drop(self.page.start(async move {
            terminal.stop_for_respawn(&project_id).await;
            terminal.set_resuming(true);
            let resumes = TransientSpawnOptions {
                grid,
                resume_agent_session_id: Some(agent_session_id),
                ..TransientSpawnOptions::default()
            };
            let Err(error) = terminal.spawn_in_slot(resumes).await else {
                return;
            };
            terminal.page.report_failure("resume_in_place", &error);
            let toast = failure_toast(t!("Couldn't resume conversation"), &error);
            terminal.page.toasts.add_toast(toast);
            terminal.set_resuming(false);
            let starts_again = TransientSpawnOptions {
                branch,
                grid,
                ..TransientSpawnOptions::default()
            };
            if let Err(error) = terminal.spawn_in_slot(starts_again).await {
                terminal
                    .page
                    .report_failure("start_after_refused_resume", &error);
                terminal.close_window();
            }
        }));
    }

    /// Continues the conversation that was asked for while this window had a terminal: in its place when nobody
    /// typed into it, or else beside it.
    fn take_pending_resume(self: &Rc<Self>) {
        let live_session_id = self.live_session_id.borrow().clone();
        let (Some(live_session_id), Some(project_id)) = (live_session_id, self.page.project_id())
        else {
            return;
        };
        let state = self.page.sessions.get();
        let key = transient_key(&project_id, &self.slot);
        if !state.pending_command_terminal_resumes.contains_key(&key) {
            return;
        }
        let taken = self
            .page
            .sessions
            .take_command_terminal_resume(&project_id, &self.slot);
        let Some(agent_session_id) = taken.filter(|id| !id.is_empty()) else {
            return;
        };
        let session = state
            .sessions
            .iter()
            .find(|session| session.id == live_session_id);
        if session.and_then(|session| session.has_user_input) == Some(true) {
            self.layer.actions().resume_beside(&agent_session_id);
        } else {
            self.resume_in_place(project_id, agent_session_id);
        }
    }

    /// Hears of the conversations this window should continue.
    #[must_use]
    pub fn follow_resumes(self: &Rc<Self>) -> Subscription {
        let terminal = Rc::clone(self);
        self.page.sessions.store().subscribe(move |_, changed| {
            if changed.contains(&SessionField::PendingCommandTerminalResumes) {
                terminal.take_pending_resume();
            }
        })
    }

    fn clear_respawn_timer(&self) {
        if let Some(timer) = self.respawn_timer.take() {
            self.page.windows.timers.clear_timeout(timer);
        }
    }

    /// Takes the terminal that a restart put in place of the one that shows. When none comes, the window closes.
    fn follow(self: &Rc<Self>, state: &SessionState) {
        let live_session_id = self.live_session_id.borrow().clone();
        let (Some(live_session_id), Some(project_id)) = (live_session_id, self.page.project_id())
        else {
            return;
        };
        let is_there =
            |state: &SessionState, id: &str| state.sessions.iter().any(|session| session.id == id);
        if is_there(state, &live_session_id) {
            self.clear_respawn_timer();
            return;
        }
        let Some(next) = adoptable(state, &project_id, &self.slot) else {
            if self.respawn_timer.get().is_none() {
                let terminal = Rc::clone(self);
                let late = move || {
                    terminal.respawn_timer.set(None);
                    let is_same =
                        terminal.live_session_id.borrow().as_ref() == Some(&live_session_id);
                    if is_same && !is_there(&terminal.page.sessions.get(), &live_session_id) {
                        terminal.close_window();
                    }
                };
                let timers = &self.page.windows.timers;
                let timer = timers.set_timeout(RESPAWN_ADOPT_TIMEOUT_MS, Box::new(late));
                self.respawn_timer.set(Some(timer));
            }
            return;
        };
        self.clear_respawn_timer();
        self.live_session_id.replace(Some(next.id.clone()));
        self.adopt(&project_id, &next);
        self.shown.set(|shown| {
            shown.0.session_id = Some(next.id.clone());
            shown.0.is_ready = false;
            shown.0.is_resuming = true;
        });
    }

    /// [`Self::follow`] from now on.
    #[must_use]
    pub fn follow_session(self: &Rc<Self>) -> Subscription {
        let terminal = Rc::clone(self);
        let follows = self.page.sessions.store().subscribe(move |state, changed| {
            if changed.contains(&SessionField::Sessions) {
                terminal.follow(state);
            }
        });
        self.follow(&self.page.sessions.get());
        let terminal = Rc::clone(self);
        Subscription::new(move || {
            drop(follows);
            terminal.clear_respawn_timer();
        })
    }

    /// Ends the terminal, and closes the window.
    pub fn terminate(self: &Rc<Self>) {
        if self.shown.get().0.is_stopping {
            return;
        }
        self.shown.set(|shown| shown.0.is_stopping = true);
        let killed = kill_command_terminal_in_slot(&self.page, &self.slot);
        let terminal = Rc::clone(self);
        drop(self.page.start(async move {
            killed.await;
            terminal.close_window();
            terminal.shown.set(|shown| shown.0.is_stopping = false);
        }));
    }
}

/// The terminal of this window, from the time the window opens until it closes.
#[must_use]
pub fn use_window_terminal(
    page: &CommandTerminalPage,
    window_id: &str,
    slot: &str,
) -> Rc<WindowTerminal> {
    let layer = use_command_terminal_layer();
    let hide_layer = layer.hide_layer;
    let terminal = use_hook(|| WindowTerminal::new(page, layer, window_id, slot));
    let project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    use_effect_on(project_id, {
        let (page, slot) = (page.clone(), slot.to_owned());
        move |project_id| {
            if let Some(project_id) = project_id {
                drop(hydrate_command_terminal_browser(&page, project_id, &slot));
            }
        }
    });
    use_effect_on((), {
        let terminal = Rc::clone(&terminal);
        move |()| {
            if !terminal.open() {
                hide_layer.call(());
            }
        }
    });
    terminal
}

/// What this window draws of its terminal. It needs [`use_window_terminal`] before it.
#[must_use]
pub fn use_shown_terminal(
    page: &CommandTerminalPage,
    terminal: &Rc<WindowTerminal>,
) -> ShownTerminal {
    let mut shown = use_live(&terminal.shown);
    let has_agent_on_screen = use_store(page.sessions.store(), {
        let session_id = shown.session_id.clone();
        move |state| {
            session_id
                .as_ref()
                .is_some_and(|id| has_first_output(state, id))
        }
    });
    shown.is_ready |= has_agent_on_screen;
    // An agent that ends before it drew anything has something to say all the same.
    let waits_for = shown.session_id.clone().filter(|_| !shown.is_ready);
    use_effect_on(waits_for, {
        let (page, terminal) = (page.clone(), Rc::clone(terminal));
        move |waits_for| {
            let session_id = waits_for.clone()?;
            Some(page.hear(move |exit: OnExit| {
                if exit.session_id == session_id {
                    terminal.shown.set(|shown| shown.0.is_ready = true);
                }
            }))
        }
    });
    use_effect_on((), {
        let terminal = Rc::clone(terminal);
        move |()| {
            let follows = (terminal.follow_resumes(), terminal.follow_session());
            Subscription::new(move || drop(follows))
        }
    });
    shown
}
