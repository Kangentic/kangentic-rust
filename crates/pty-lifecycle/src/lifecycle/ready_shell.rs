//! A shell that is opened before its terminal is asked for, so that its profile has run by then.
//!
//! 0.74.0 has none. On Windows a shell needs half a second to several seconds before it runs the first line, and the
//! user waits for all of it. There is never more than one, it ends when nobody takes it, and a start takes it only when
//! it would have opened exactly the same one.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::TimerId;
use tokio::sync::Notify;

use super::pty_kill::safe_kill_pty;
use crate::main_thread::MainThread;
use crate::pty_handle::{PtyDisposable, PtyHandle, PtyId};
use crate::session_host::{PtyExit, SessionHost, SpawnParams};
use crate::session_row::Grid;
use crate::spawn::start_error::SpawnFailure;

/// How long a shell waits for a terminal. It holds the memory of a console and a shell for that long.
pub const READY_SHELL_KEPT: Duration = Duration::from_secs(60);
/// How long a start waits for a shell of its own id that it cannot use to be gone.
const END_WAIT: Duration = Duration::from_secs(2);

enum Opening {
    Pending,
    Open(Rc<dyn PtyHandle>),
    /// It did not open, or it has ended.
    Gone,
}

struct Shell {
    params: SpawnParams,
    opening: RefCell<Opening>,
    /// Nobody wants it. It ends as soon as it is open.
    is_unwanted: Cell<bool>,
    /// Told at each change of `opening`.
    changed: Notify,
}

impl Shell {
    fn set(&self, opening: Opening) {
        *self.opening.borrow_mut() = opening;
        self.changed.notify_waiters();
    }

    fn pty(&self) -> Option<Rc<dyn PtyHandle>> {
        match &*self.opening.borrow() {
            Opening::Open(pty) => Some(Rc::clone(pty)),
            Opening::Pending | Opening::Gone => None,
        }
    }

    fn is_pending(&self) -> bool {
        matches!(*self.opening.borrow(), Opening::Pending)
    }

    fn is_gone(&self) -> bool {
        matches!(*self.opening.borrow(), Opening::Gone)
    }

    /// Whether a start would open the same shell. Its size is not a difference, because a terminal can be resized.
    fn is_same(&self, params: &SpawnParams) -> bool {
        let grid = self.params.grid;
        self.params
            == SpawnParams {
                grid,
                ..params.clone()
            }
    }

    fn end(&self) {
        self.is_unwanted.set(true);
        if let Some(pty) = self.pty() {
            safe_kill_pty(&*pty);
        }
    }

    async fn until(&self, is_done: impl Fn(&Self) -> bool) {
        loop {
            let changed = self.changed.notified();
            if is_done(self) {
                return;
            }
            changed.await;
        }
    }
}

/// The terminal host, with at most one shell that is ready.
pub struct ReadyShells {
    this: Weak<Self>,
    host: Rc<dyn SessionHost>,
    main: MainThread,
    ready: RefCell<Option<(Rc<Shell>, TimerId)>>,
    /// The session that got the shell last.
    taken_by: RefCell<Option<String>>,
}

impl ReadyShells {
    #[must_use]
    pub fn new(host: Rc<dyn SessionHost>, main: MainThread) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            host,
            main,
            ready: RefCell::default(),
            taken_by: RefCell::default(),
        })
    }

    /// Opens this shell in place of the one that is ready.
    pub fn open(&self, params: SpawnParams) {
        self.end();
        let shell = Rc::new(Shell {
            params: params.clone(),
            opening: RefCell::new(Opening::Pending),
            is_unwanted: Cell::default(),
            changed: Notify::new(),
        });
        let this = self.this.clone();
        let too_old = self.main.timers.after(READY_SHELL_KEPT, move || {
            if let Some(ready) = this.upgrade() {
                ready.end();
            }
        });
        *self.ready.borrow_mut() = Some((Rc::clone(&shell), too_old));

        let host = Rc::clone(&self.host);
        let opening = host.spawn(params);
        self.main.spawn(async move {
            let Ok(pty) = opening.await else {
                shell.set(Opening::Gone);
                return;
            };
            let (ended, session_host) = (Rc::clone(&shell), Rc::clone(&host));
            let on_exit = Box::new(move |_: PtyExit| {
                // A start that did not wait any longer has the session by now.
                if !ended.is_gone() {
                    session_host.remove_session(&ended.params.session_id);
                    ended.set(Opening::Gone);
                }
            });
            // The listener stays on until the terminal ends, or until the session that takes it sets its own.
            drop(host.on_pty_exit(pty.pty_id(), on_exit));
            if shell.is_gone() {
                // A start gave up on it, and has its session in a terminal of its own by now.
                safe_kill_pty(&*pty);
                return;
            }
            shell.set(Opening::Open(pty));
            if shell.is_unwanted.get() {
                shell.end();
            }
        });
    }

    /// Whether the shell of this session is still there to be taken.
    #[must_use]
    pub fn is_ready(&self, session_id: &str) -> bool {
        let ready = self.ready.borrow();
        let shell = ready.as_ref().map(|(shell, _)| shell);
        shell.is_some_and(|shell| shell.params.session_id == session_id && !shell.is_gone())
    }

    /// The shell that waits, for whoever ends all terminals of the app.
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.ready.borrow().as_ref()?.0.pty()?.pid()
    }

    /// Ends the shell that waits, if there is one.
    pub fn end(&self) {
        if let Some((shell, too_old)) = self.ready.take() {
            self.main.timers.clear(too_old);
            shell.end();
        }
    }

    /// The same, when it is one of this project.
    pub fn end_of_project(&self, project_id: &str) {
        let is_its = |ready: &(Rc<Shell>, TimerId)| ready.0.params.project_id == project_id;
        if self.ready.borrow().as_ref().is_some_and(is_its) {
            self.end();
        }
    }

    /// Whether this session got the shell that was ready. It is answered once.
    pub fn was_taken_by(&self, session_id: &str) -> bool {
        let taken_by = &mut *self.taken_by.borrow_mut();
        taken_by.take_if(|taken_by| taken_by == session_id).is_some()
    }

    fn take(&self, session_id: &str) -> Option<Rc<Shell>> {
        let is_its = |ready: &mut (Rc<Shell>, TimerId)| ready.0.params.session_id == session_id;
        let (shell, too_old) = self.ready.borrow_mut().take_if(is_its)?;
        self.main.timers.clear(too_old);
        Some(shell)
    }

    /// Waits for a shell that has a session's id and is not the one it needs.
    async fn clear_away(&self, shell: &Rc<Shell>) {
        shell.end();
        let ended = Rc::clone(shell);
        let limit = self.main.timers.after(END_WAIT, move || {
            tracing::warn!("[PTY] a shell that was ready did not end in time");
            ended.set(Opening::Gone);
        });
        shell.until(Shell::is_gone).await;
        self.main.timers.clear(limit);
    }
}

impl SessionHost for ReadyShells {
    fn spawn(&self, params: SpawnParams) -> LocalBoxFuture<'static, Result<Rc<dyn PtyHandle>, SpawnFailure>> {
        let found = self.take(&params.session_id).zip(self.this.upgrade());
        let Some((shell, ready)) = found else {
            return self.host.spawn(params);
        };
        Box::pin(async move {
            if shell.is_same(&params) {
                shell.until(|shell| !shell.is_pending()).await;
            } else {
                tracing::info!("[PTY] the shell that was ready is not the one this start needs");
                ready.clear_away(&shell).await;
            }
            let Some(pty) = shell.pty() else {
                return ready.host.spawn(params).await;
            };
            if shell.params.grid != params.grid {
                ready.host.resize_session(&params.session_id, params.grid);
                if pty.resize(params.grid.cols, params.grid.rows).is_err() {
                    // Its exit is on its way, and the session hears of it.
                    tracing::warn!("[PTY] the shell that was ready ended as it was taken");
                }
            }
            *ready.taken_by.borrow_mut() = Some(params.session_id);
            Ok(pty)
        })
    }

    fn on_pty_exit(&self, pty_id: PtyId, listener: Box<dyn FnOnce(PtyExit)>) -> PtyDisposable {
        self.host.on_pty_exit(pty_id, listener)
    }

    fn init_session(&self, session_id: &str, scrollback: String, cols: u32) {
        self.host.init_session(session_id, scrollback, cols);
    }

    fn resize_session(&self, session_id: &str, grid: Grid) {
        self.host.resize_session(session_id, grid);
    }

    fn remove_session(&self, session_id: &str) {
        self.host.remove_session(session_id);
    }

    fn raw_scrollback(&self, session_id: &str) -> LocalBoxFuture<'static, Option<String>> {
        self.host.raw_scrollback(session_id)
    }

    fn live_remote_sessions(&self, host_id: &str) -> Vec<String> {
        self.host.live_remote_sessions(host_id)
    }
}

#[cfg(test)]
mod tests;
