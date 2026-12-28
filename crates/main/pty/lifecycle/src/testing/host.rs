//! The terminal host and the session manager of a start's story. Each call is logged as the recordings write it,
//! and a call they cannot see is logged as `["unrecorded", ...]`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{Number, SessionStatus};
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::log::StoryLog;
use super::pty::FakePty;
use crate::pty_handle::{PtyDisposable, PtyHandle, PtyId};
use crate::session_host::{PtyExit, SessionHost, SpawnParams, SpawnSessions};
use crate::session_row::{Grid, SessionRow};
use crate::spawn::pty_spawn::KEEP_AGENT_LINES_OUT_OF_HISTORY;
use crate::spawn::start_error::SpawnFailure;

type Listeners = Rc<RefCell<HashMap<PtyId, Box<dyn FnOnce(PtyExit)>>>>;

pub struct FakeHost {
    log: StoryLog,
    /// What each start answers: the number of its terminal, or why there is none.
    pub starts: RefCell<VecDeque<Result<u64, SpawnFailure>>>,
    pub held: RefCell<Vec<String>>,
    pub scrollback: RefCell<Option<String>>,
    /// Runs while the host starts a terminal.
    pub during_start: RefCell<Option<Box<dyn FnOnce()>>>,
    /// The arguments of the last start, with what the original does not pass.
    pub last_args: RefCell<Vec<String>>,
    listeners: Listeners,
}

/// Takes out what the original does not pass: [`KEEP_AGENT_LINES_OUT_OF_HISTORY`].
fn without_history_setup(args: &mut Value) {
    let args = args.as_array_mut().unwrap();
    if args.ends_with(&KEEP_AGENT_LINES_OUT_OF_HISTORY.map(Value::from)) {
        args.truncate(args.len() - KEEP_AGENT_LINES_OUT_OF_HISTORY.len());
    }
}

impl FakeHost {
    pub fn new(log: &StoryLog) -> Self {
        Self {
            log: log.clone(),
            starts: RefCell::default(),
            held: RefCell::default(),
            scrollback: RefCell::default(),
            during_start: RefCell::default(),
            last_args: RefCell::default(),
            listeners: Rc::default(),
        }
    }

    /// Ends a terminal, as the host tells it.
    pub fn exit(&self, pty: u64, exit: PtyExit) {
        let listener = self.listeners.borrow_mut().remove(&PtyId(pty));
        if let Some(listener) = listener {
            listener(exit);
        }
    }
}

impl SessionHost for FakeHost {
    fn spawn(
        &self,
        params: SpawnParams,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PtyHandle>, SpawnFailure>> {
        self.last_args.replace(params.args.clone());
        let mut recorded = json!(params);
        without_history_setup(&mut recorded["args"]);
        self.log.push(json!(["host.spawn", recorded]));
        if let Some(during) = self.during_start.take() {
            during();
        }
        let start = self
            .starts
            .borrow_mut()
            .pop_front()
            .expect("a start with an answer");
        let started = start.map(|number| FakePty::logged(number, &self.log) as Rc<dyn PtyHandle>);
        Box::pin(async { started })
    }

    fn on_pty_exit(&self, pty_id: PtyId, listener: Box<dyn FnOnce(PtyExit)>) -> PtyDisposable {
        self.log.push(json!(["host.onPtyExit", pty_id.0]));
        self.listeners.borrow_mut().insert(pty_id, listener);
        Box::new(|| {})
    }

    fn init_session(&self, session_id: &str, scrollback: String, cols: u32) {
        let command = json!({ "type": "initSession", "sessionId": session_id, "scrollback": scrollback, "cols": cols });
        self.log.push(json!(["host", command]));
    }

    fn resize_session(&self, session_id: &str, grid: Grid) {
        let command = json!({ "type": "resizeBuffer", "sessionId": session_id, "cols": grid.cols, "rows": grid.rows });
        self.log.push(json!(["host", command]));
    }

    fn remove_session(&self, session_id: &str) {
        let command = json!({ "type": "removeSession", "sessionId": session_id });
        self.log.push(json!(["host", command]));
    }

    fn raw_scrollback(&self, session_id: &str) -> LocalBoxFuture<'static, Option<String>> {
        self.log.push(json!(["host.getRawScrollback", session_id]));
        let scrollback = self.scrollback.borrow().clone();
        Box::pin(async { scrollback })
    }

    fn live_remote_sessions(&self, host_id: &str) -> Vec<String> {
        self.log.push(json!(["host.liveRemotePtys", host_id]));
        self.held.borrow().clone()
    }
}

pub struct FakeSessions {
    log: StoryLog,
    pub shell: RefCell<Result<String, String>>,
    pub pending_resize: Cell<Option<Grid>>,
    pub inherited: Cell<Option<Grid>>,
    pub restored: Cell<Option<Grid>>,
    /// The first question whether the start was cancelled that is answered with yes, counted from 1.
    pub cancelled_from: Cell<Option<usize>>,
    cancel_questions: Cell<usize>,
    pub is_shutting_down: Rc<Cell<bool>>,
    /// Pauses the row when it hears that its terminal ended.
    pub pauses_at_end: Cell<bool>,
    /// The ends of cancelled terminals that somebody waits for.
    pub abandoned: RefCell<Vec<(String, LocalBoxFuture<'static, ()>)>>,
    /// Says that the shell reads what is typed.
    pub shell_reads: Rc<Notify>,
}

impl FakeSessions {
    pub fn new(log: &StoryLog) -> Self {
        Self {
            log: log.clone(),
            shell: RefCell::new(Ok("/bin/bash".to_owned())),
            pending_resize: Cell::default(),
            inherited: Cell::default(),
            restored: Cell::default(),
            cancelled_from: Cell::default(),
            cancel_questions: Cell::default(),
            is_shutting_down: Rc::default(),
            pauses_at_end: Cell::default(),
            abandoned: RefCell::default(),
            shell_reads: Rc::default(),
        }
    }
}

impl SpawnSessions for FakeSessions {
    fn session_changed(&self, row: &Rc<dyn SessionRow>) {
        self.log.push(json!(["session-changed", row.id(), null]));
    }

    fn exited(&self, session_id: &str, exit_code: i64, intentional: bool) {
        self.log
            .push(json!(["exit", session_id, exit_code, intentional]));
    }

    fn pty_sized_at_spawn(&self, session_id: &str, grid: Grid) {
        self.log.push(json!([
            "pty-resize",
            session_id,
            grid.cols,
            grid.rows,
            "spawn"
        ]));
    }

    fn branch_pushed(&self, session_id: &str, branch: &str) {
        self.log.push(json!(["branch-pushed", session_id, branch]));
    }

    fn pull_request_candidate(&self, session_id: &str, scrollback: &str) {
        self.log
            .push(json!(["pr-candidate", session_id, scrollback]));
    }

    fn notify_slot_freed(&self) {
        self.log.push(json!(["slotFreed"]));
    }

    fn set_buffer_cols(&self, session_id: &str, cols: u32) {
        self.log.push(json!(["cols", session_id, cols]));
    }

    fn shell(&self) -> LocalBoxFuture<'static, Result<String, String>> {
        self.log.push(json!(["shell"]));
        let shell = self.shell.borrow().clone();
        Box::pin(async { shell })
    }

    fn take_pending_resize(&self, session_id: &str) -> Option<Grid> {
        self.log.push(json!(["pendingResize", session_id]));
        self.pending_resize.get()
    }

    fn discard_pending_resize(&self, session_id: &str) {
        self.log.push(json!(["discardPendingResize", session_id]));
    }

    fn forget_session_grid(&self, session_id: &str) {
        self.log.push(json!(["forgetGrid", session_id]));
    }

    fn forget_transcript_anchors(&self, session_id: &str) {
        self.log.push(json!(["forgetAnchors", session_id]));
    }

    fn inherited_grid(&self, predecessor: &Rc<dyn SessionRow>) -> Option<Grid> {
        self.log.push(json!(["inheritedGrid", predecessor.id()]));
        self.inherited.get()
    }

    fn restored_grid(&self, cols: f64, rows: f64) -> Option<Grid> {
        self.log.push(json!([
            "restoredGrid",
            Number::new(cols),
            Number::new(rows)
        ]));
        self.restored.get()
    }

    fn load_earlier_runs(&self, session_id: &str) {
        self.log.push(json!(["earlierRuns", session_id]));
    }

    fn is_spawn_cancelled(&self, _session_id: &str) -> bool {
        let asked = self.cancel_questions.get() + 1;
        self.cancel_questions.set(asked);
        self.cancelled_from.get().is_some_and(|from| asked >= from)
    }

    fn on_spawn_abandoned(&self, session_id: &str, exited: LocalBoxFuture<'static, ()>) {
        self.log.push(json!(["abandoned", session_id]));
        self.abandoned
            .borrow_mut()
            .push((session_id.to_owned(), exited));
    }

    fn on_launch_ended(&self, row: &Rc<dyn SessionRow>, exit: PtyExit, intentional: bool) {
        let ending = json!({ "exitCode": exit.exit_code, "signal": exit.signal, "intentional": intentional });
        self.log
            .push(json!(["launchEnded", row.id(), row.status(), ending]));
        if self.pauses_at_end.get() {
            row.set_status(SessionStatus::Suspended);
        }
    }

    fn on_pty_exited(&self, session_id: &str) {
        self.log.push(json!(["ptyExited", session_id]));
    }

    fn shell_reads(&self, _session_id: &str) -> LocalBoxFuture<'static, ()> {
        let reads = self.shell_reads.clone();
        Box::pin(async move { reads.notified().await })
    }

    fn is_shutting_down(&self) -> bool {
        self.is_shutting_down.get()
    }

    fn trace_skipped_write(&self, session_id: &str, length: usize) {
        self.log
            .push(json!(["unrecorded", "write skipped", session_id, length]));
    }
}
