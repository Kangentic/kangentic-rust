//! How a terminal starts and how it ends.

use std::cell::{Cell, OnceCell, RefCell};
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_core_link::TerminalOutput;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::SessionIdScanner;
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_pty_output::buffer::headless_frame::HeadlessFrame;
use kangentic_pty_output::buffer::manager::SessionStart;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::node_error::stream_error;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ActivityState, ExitSequenceStep, ProgramStatusFacts};
use tokio::sync::watch;

use super::Core;
use super::agent::{StreamParser, TerminalAgent};
use super::input::Typing;
use super::output::short;
use super::questions::{Part, Questions};
use super::roots::Root;
use super::terminal::{
    LastOutput, StartFailure, StartedTerminal, Terminal, TerminalExit, TerminalFeed,
    TerminalListener, TerminalStart, follow_terminal,
};
use super::windows::{ShownTerminal, Typed};
use crate::protocol::{
    HandledErrorCode, HostEvent, Outcome, RawArguments, RawSpawnAnswer, RawSpawnParams,
    RawSpawnRefusal, SpawnAnswer, SpawnParams, SpawnRefusal, Started,
};
use crate::spawn::own_executable::REFUSAL;

/// `HostSession`
pub(super) struct Session {
    pub session_id: String,
    pub project_id: String,
    pub agent_name: Option<String>,
    pub is_transient: bool,
    /// Looked for until it is found.
    pub agent: OnceCell<Rc<dyn TerminalAgent>>,
    pub stream_parser: RefCell<Option<Box<dyn StreamParser>>>,
    pub program_status_sent: RefCell<Option<ProgramStatusFacts>>,
    pub is_agent_session_id_known: Cell<bool>,
    pub scanner: RefCell<Option<SessionIdScanner>>,
    /// The ids in the texts the app sent, which are not the agent's own.
    pub quoted_session_ids: RefCell<Vec<String>>,
    pub activity: Cell<Option<ActivityState>>,
    /// The terminal it has now.
    pub pty: RefCell<Option<Rc<SessionPty>>>,
    pub last_user_input_report_at: Cell<Option<i64>>,
    /// `None` for a core whose windows have ports.
    pub shown: Option<ShownTerminal>,
}

impl Session {
    pub(super) fn live_pty(&self) -> Option<Rc<SessionPty>> {
        let pty = self.pty.borrow().clone();
        pty.filter(|pty| !pty.root.has_exited.get())
    }

    pub(super) fn has_agent(&self) -> bool {
        self.agent_name
            .as_ref()
            .is_some_and(|name| !name.is_empty())
    }

    pub(super) fn know_agent_session_id(&self) {
        self.is_agent_session_id_known.set(true);
        *self.scanner.borrow_mut() = None;
    }

    /// Takes note of the ids in a text, before the agent can print it.
    pub(super) fn note_quoted_session_ids(&self, session_ids: Vec<String>) {
        if !self.is_agent_session_id_known.get() {
            self.quoted_session_ids.borrow_mut().extend(session_ids);
        }
    }
}

/// `PtyEntry`: a terminal of a session.
pub(super) struct SessionPty {
    pub pty_id: u64,
    pub session_id: String,
    pub root: Root,
    /// The shell runs in WSL, where Windows sees nothing of what it starts.
    pub is_wsl: bool,
    pub exit_sequence: Vec<ExitSequenceStep>,
    pub task_id: Option<String>,
    pub typing: Typing,
    is_held: watch::Sender<bool>,
}

impl SessionPty {
    /// Holds its program up, or lets it go on. One that was sent a kill is read to its end, because Windows
    /// closes a console only once somebody reads what is left in it.
    pub(super) fn hold(&self, is_held: bool) {
        self.is_held
            .send_replace(is_held && !self.root.is_killed.get());
    }

    /// The task it works for.
    pub(super) fn task(&self) -> Option<&str> {
        self.task_id
            .as_deref()
            .filter(|task_id| !task_id.is_empty())
    }
}

/// `RawPtyEntry`: a terminal that is no session.
pub(super) struct RawPty<G> {
    pub pty_id: u64,
    pub root: Root,
    /// What its program's questions are answered from. `None` where the console answers them.
    pub screen: Option<RefCell<HeadlessFrame<G>>>,
}

/// A terminal whose start is answered. What it prints is read from here on.
pub(super) enum Followed<G> {
    Session {
        pty: Rc<SessionPty>,
        is_held: watch::Receiver<bool>,
        feed: TerminalFeed,
        typed: Option<Typed>,
    },
    Raw(Rc<RawPty<G>>, TerminalFeed),
}

/// `isWslRoot(file)`
fn is_wsl_root(file: &str) -> bool {
    let program = js::trim(file)
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default();
    program.eq_ignore_ascii_case("wsl") || program.eq_ignore_ascii_case("wsl.exe")
}

/// `processNotStartedError(exitCode)`, without the kind for a terminal whose output never connected.
fn error_of(failure: StartFailure) -> RemoteError {
    match failure {
        StartFailure::Refused(error) => error,
        StartFailure::NotStarted { code } => {
            RemoteError::new(format!("Cannot create process, error code: {code}"))
        }
    }
}

struct SessionListener<G> {
    core: Rc<Core<G>>,
    pty: Rc<SessionPty>,
    /// `None` where the console or a window answers.
    questions: Option<RefCell<Questions>>,
}

impl<G: Grid + 'static> SessionListener<G> {
    fn read(&self, text: &str) {
        let read = || self.core.on_pty_data(&self.pty, text);
        self.core.deps.monitor.time_sync_work("pty:data", read);
    }
}

impl<G: Grid + 'static> TerminalListener for SessionListener<G> {
    fn printed(&self, text: &str) {
        let Some(questions) = &self.questions else {
            self.read(text);
            return;
        };
        questions.borrow_mut().cut(text, |part| match part {
            Part::Text(text) => self.read(text),
            Part::Question(question) => self.core.answer(&self.pty, question),
        });
    }

    /// Those of the session's terminal of now. A terminal that was sent a kill waits for nobody, see
    /// [`SessionPty::hold`].
    fn windows(&self) -> Option<Arc<TerminalOutput>> {
        let session = self.core.session(&self.pty.session_id)?;
        let shown = session
            .shown
            .as_ref()
            .filter(|_| !self.pty.root.is_killed.get())?;
        Some(Arc::clone(&shown.output))
    }

    fn input_failed(&self, error: &io::Error) {
        self.core.on_input_failed(&self.pty.root, error);
    }

    fn exited(&self, exit: TerminalExit) {
        let rest = self
            .questions
            .as_ref()
            .map(|questions| questions.borrow_mut().rest());
        if let Some(rest) = rest.filter(|rest| !rest.is_empty()) {
            self.read(&rest);
        }
        self.core.on_pty_exit(&self.pty, exit);
    }
}

struct RawListener<G> {
    core: Rc<Core<G>>,
    pty: Rc<RawPty<G>>,
    questions: RefCell<Questions>,
}

impl<G: Grid + 'static> RawListener<G> {
    fn tell(&self, text: &str) {
        self.core.emit(HostEvent::RawData {
            pty_id: self.pty.pty_id,
            data: text.to_owned(),
        });
    }
}

impl<G: Grid + 'static> TerminalListener for RawListener<G> {
    fn printed(&self, text: &str) {
        let Some(screen) = &self.pty.screen else {
            self.tell(text);
            return;
        };
        self.questions.borrow_mut().cut(text, |part| match part {
            Part::Text(text) => {
                screen.borrow_mut().write(text);
                self.tell(text);
            }
            Part::Question(question) => {
                let answer = screen.borrow_mut().answer(question);
                if let Some(answer) = answer {
                    // One that takes no more input has ended.
                    let _ = self.pty.root.terminal.write(&answer);
                }
            }
        });
    }

    fn input_failed(&self, error: &io::Error) {
        self.core.on_input_failed(&self.pty.root, error);
    }

    fn exited(&self, exit: TerminalExit) {
        let rest = self.questions.borrow_mut().rest();
        if !rest.is_empty() {
            self.tell(&rest);
        }
        self.core.on_raw_exit(&self.pty, exit);
    }
}

impl<G: Grid + 'static> Core<G> {
    fn start_terminal(
        &self,
        label: &str,
        start: TerminalStart<'_>,
    ) -> Result<StartedTerminal, StartFailure> {
        if self.deps.own.is_program(start.file) {
            return Err(StartFailure::Refused(RemoteError::new(REFUSAL)));
        }
        let monitor = &self.deps.monitor;
        monitor.time_sync_work(label, || self.deps.terminals.start(start))
    }

    /// `spawn(params)`. The terminal is followed once its answer is on its way, so nothing it prints comes
    /// before that.
    pub(super) fn spawn(&self, params: SpawnParams) -> (SpawnAnswer, Option<Followed<G>>) {
        let session_id = params.session_id.as_str();
        let carried_from = params
            .carryover_from_session_id
            .as_deref()
            .filter(|id| !id.is_empty());
        let (previous_scrollback, previous_geometry) = {
            let buffers = self.buffers.borrow();
            carried_from.map_or_else(Default::default, |from| {
                (
                    buffers.raw_scrollback(from, false).to_owned(),
                    buffers.carryover_geometry(from),
                )
            })
        };
        let spawned_at_ms = self.deps.clock.now_ms();
        let args = RawArguments::List(params.args);
        let started = self.start_terminal(
            "pty:spawn",
            TerminalStart {
                file: &params.file,
                args: &args,
                cwd: &params.cwd,
                env: &params.env,
                columns: params.cols,
                rows: params.rows,
                name: "xterm-256color",
            },
        );
        let StartedTerminal { terminal, feed } = match started {
            Ok(started) => started,
            Err(failure) => {
                // A program Windows could not start has taken the session's place by then in the original, and
                // the session goes with it. A refused one leaves the session as it was.
                if matches!(failure, StartFailure::NotStarted { .. }) {
                    self.drop_session(session_id);
                }
                let refusal = SpawnRefusal {
                    error: error_of(failure).into(),
                    previous_scrollback,
                };
                return (Outcome(Err(refusal)), None);
            }
        };

        let (is_held, held) = watch::channel(false);
        let pty = Rc::new(SessionPty {
            pty_id: params.pty_id,
            session_id: session_id.to_owned(),
            root: Root::new(terminal, spawned_at_ms),
            is_wsl: is_wsl_root(&params.file),
            exit_sequence: params
                .exit_sequence
                .unwrap_or_else(|| vec![ExitSequenceStep::Keys("\x03".to_owned())]),
            task_id: params.task_id,
            typing: Typing::default(),
            is_held,
        });
        self.history_views.remove(session_id);
        let (shown, typed) = self.deps.windows.as_ref().map(ShownTerminal::open).unzip();
        let session = Session {
            session_id: session_id.to_owned(),
            project_id: params.project_id,
            agent_name: params.agent_name,
            is_transient: params.transient,
            agent: OnceCell::new(),
            stream_parser: RefCell::default(),
            program_status_sent: RefCell::default(),
            is_agent_session_id_known: Cell::new(params.agent_session_id_known),
            scanner: RefCell::default(),
            quoted_session_ids: RefCell::new(params.quoted_session_ids),
            activity: Cell::default(),
            pty: RefCell::new(Some(Rc::clone(&pty))),
            last_user_input_report_at: Cell::default(),
            shown,
        };
        self.sessions
            .borrow_mut()
            .insert(session_id.to_owned(), Rc::new(session));
        let start = SessionStart {
            previous_scrollback,
            previous_geometry,
            columns: params.cols as usize,
            rows: params.rows as usize,
            is_transient: params.transient,
        };
        let answers = pty.root.terminal.asks_the_host();
        self.with_buffers(|buffers, now| {
            buffers.init_session(session_id, start, now);
            if answers {
                buffers.will_answer(session_id);
            }
        });
        self.mirror_alt_screen(session_id);
        self.ptys
            .borrow_mut()
            .insert(params.pty_id, Rc::clone(&pty));
        self.pin_root_of(&pty.root);
        self.mirror_live_roots();
        let answer = Outcome(Ok(Started {
            pid: pty.root.terminal.pid(),
        }));
        let followed = Followed::Session {
            pty,
            is_held: held,
            feed,
            typed,
        };
        (answer, Some(followed))
    }

    /// `spawnRaw(params)`. None is opened once the end has begun, because its kill has gone to all there were. Stopping a
    /// question to an agent's program can be what asks for one: the search for models then opens that program itself.
    pub(super) fn spawn_raw(
        &self,
        params: &RawSpawnParams,
    ) -> (RawSpawnAnswer, Option<Followed<G>>) {
        if self.is_shutting_down.get() {
            let error = RemoteError::new("The pty host is ending").into();
            return (Outcome(Err(RawSpawnRefusal { error })), None);
        }
        let spawned_at_ms = self.deps.clock.now_ms();
        let started = self.start_terminal(
            "pty:spawnRaw",
            TerminalStart {
                file: &params.file,
                args: &params.args,
                cwd: &params.cwd,
                env: &params.env,
                columns: params.cols,
                rows: params.rows,
                name: &params.name,
            },
        );
        let StartedTerminal { terminal, feed } = match started {
            Ok(started) => started,
            Err(failure) => {
                let error = error_of(failure).into();
                return (Outcome(Err(RawSpawnRefusal { error })), None);
            }
        };
        let screen = terminal.asks_the_host().then(|| {
            let buffers = self.buffers.borrow();
            RefCell::new(buffers.new_screen(params.cols as usize, params.rows as usize))
        });
        let pty = Rc::new(RawPty {
            pty_id: params.pty_id,
            root: Root::new(terminal, spawned_at_ms),
            screen,
        });
        self.raw_ptys
            .borrow_mut()
            .insert(params.pty_id, Rc::clone(&pty));
        self.pin_root_of(&pty.root);
        self.mirror_live_roots();
        let answer = Outcome(Ok(Started {
            pid: pty.root.terminal.pid(),
        }));
        (answer, Some(Followed::Raw(pty, feed)))
    }

    pub(super) fn follow(self: &Rc<Self>, followed: Followed<G>) {
        let core = Rc::clone(self);
        let last_output = LastOutput::of_system(self.on_windows());
        match followed {
            Followed::Session {
                pty,
                is_held,
                feed,
                typed,
            } => {
                if let Some(typed) = typed {
                    self.take_typing(&pty.session_id, typed);
                }
                let questions = pty.root.terminal.asks_the_host().then(RefCell::default);
                let listener = SessionListener {
                    core,
                    pty,
                    questions,
                };
                tokio::task::spawn_local(follow_terminal(feed, is_held, last_output, listener));
            }
            Followed::Raw(pty, feed) => {
                let (never, held) = watch::channel(false);
                let listener = RawListener {
                    core,
                    pty,
                    questions: RefCell::default(),
                };
                tokio::task::spawn_local(async move {
                    follow_terminal(feed, held, last_output, listener).await;
                    drop(never);
                });
            }
        }
    }

    /// `guardInput(holder, pty)`: input that a terminal took and could not pass on.
    fn on_input_failed(&self, root: &Root, error: &io::Error) {
        if !root.is_killed.get() && !root.has_exited.get() && !self.is_shutting_down.get() {
            let errors = &self.deps.errors;
            errors.report(
                HandledErrorCode::ConsoleInputWrite,
                &stream_error(error, "write"),
            );
        }
    }

    /// `onPtyExit(entry, exitCode, signal)`
    fn on_pty_exit(self: &Rc<Self>, pty: &Rc<SessionPty>, exit: TerminalExit) {
        if pty.root.has_exited.replace(true) {
            return;
        }
        let session_id = pty.session_id.as_str();
        let root_exited_at_ms = self.unpin_root(&pty.root);
        self.ptys.borrow_mut().shift_remove(&pty.pty_id);
        self.mirror_live_roots();
        pty.typing.drop_queue();
        if let Some(session) = self.session(session_id) {
            let is_its_terminal = session
                .pty
                .borrow()
                .as_ref()
                .is_some_and(|own| Rc::ptr_eq(own, pty));
            if is_its_terminal {
                session.pty.borrow_mut().take();
                self.clear_draft(session_id);
                self.history_views.remove(session_id);
                self.note_session_gone(session_id);
            }
        }
        self.backpressure.borrow_mut().release(session_id);
        self.flush_coalesced(session_id);
        self.transcripts.borrow_mut().flush(session_id);
        self.emit(HostEvent::Exit {
            pty_id: pty.pty_id,
            session_id: session_id.to_owned(),
            exit_code: exit.code,
            signal: exit.signal.filter(|signal| *signal != 0),
        });
        match self.end_orphans_of(pty, root_exited_at_ms) {
            Some(cleanup) => self.record_orphaned_root(pty, cleanup),
            None => self.release_terminal(&*pty.root.terminal),
        }
    }

    fn on_raw_exit(&self, pty: &RawPty<G>, exit: TerminalExit) {
        pty.root.has_exited.set(true);
        self.unpin_root(&pty.root);
        self.raw_ptys.borrow_mut().shift_remove(&pty.pty_id);
        self.mirror_live_roots();
        self.emit(HostEvent::RawExit {
            pty_id: pty.pty_id,
            exit_code: exit.code,
            signal: exit.signal,
        });
        self.release_terminal(&*pty.root.terminal);
    }

    /// `releaseExitedPty(pty)` and `releaseKilledPty(pty)`
    pub(super) fn release_terminal(&self, terminal: &dyn Terminal) {
        if self.on_windows() {
            terminal.release();
        }
    }

    pub(super) fn kill_raw(&self, pty_id: u64) -> bool {
        let Some(raw) = self.raw_ptys.borrow().get(&pty_id).cloned() else {
            return false;
        };
        if !raw.root.is_killed.replace(true) {
            // It fails for a program that is gone already, which is what the kill wanted.
            let _ = raw.root.terminal.kill();
        }
        true
    }

    /// `kill(ptyId)`
    pub(super) fn kill(self: &Rc<Self>, pty_id: u64) {
        let Some(pty) = self.running_pty(pty_id) else {
            return;
        };
        if pty.root.is_killed.replace(true) {
            return;
        }
        pty.hold(false);
        pty.typing.drop_queue();
        let descendants = self.list_descendants_before_kill(&pty);
        self.record_killed_root(&pty, descendants.clone());
        let Some(descendants) = descendants else {
            self.kill_now(&pty);
            return;
        };
        let core = Rc::clone(self);
        tokio::task::spawn_local(async move {
            descendants.await;
            core.kill_now(&pty);
        });
    }

    /// The app is being replaced, and only these terminals go on. It has ended the others itself, but for one that was
    /// just being started.
    pub(super) fn keep_only(self: &Rc<Self>, kept: &[u64]) {
        let others = |ids: Vec<u64>| ids.into_iter().filter(|id| !kept.contains(id));
        let pty_ids = self.ptys.borrow().keys().copied().collect();
        for pty_id in others(pty_ids) {
            self.kill(pty_id);
        }
        let raw_ids = self.raw_ptys.borrow().keys().copied().collect();
        for pty_id in others(raw_ids) {
            self.kill_raw(pty_id);
        }
        self.deps.programs.stop_all_cli();
    }

    fn kill_now(&self, pty: &SessionPty) {
        if pty.root.has_exited.get() {
            return;
        }
        if let Err(error) = pty.root.terminal.kill()
            && !error.has_code("EACCES")
            && !error.has_code("ESRCH")
        {
            tracing::warn!("[pty-host] pty.kill() failed: {error}");
            self.deps.errors.report(HandledErrorCode::PtyKill, &error);
        }
    }

    /// The terminal with this id, while it runs.
    pub(super) fn running_pty(&self, pty_id: u64) -> Option<Rc<SessionPty>> {
        let pty = self.ptys.borrow().get(&pty_id).cloned();
        pty.filter(|pty| !pty.root.has_exited.get())
    }

    pub(super) fn log_unread_lifetime(pty: &SessionPty) {
        tracing::warn!(
            "[pty-host] session {}'s shell exited on its own, but its lifetime could not be read; what it ran \
             is left running",
            short(&pty.session_id)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wsl_shell_is_told_by_its_program() {
        for (file, is_wsl) in [
            ("wsl", true),
            (" WSL.exe ", true),
            (r"C:\Windows\System32\wsl.exe", true),
            ("/mnt/c/wsl.exe", true),
            ("mywsl.exe", false),
            ("wsl.exe -d Ubuntu", false),
            ("pwsh.exe", false),
        ] {
            assert_eq!(is_wsl_root(file), is_wsl, "{file}");
        }
    }
}
