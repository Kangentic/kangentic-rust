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
    /// Neither are the ids in the command, which is typed later: whoever gets the shell tells the host of them.
    fn is_same(&self, params: &SpawnParams) -> bool {
        self.params
            == SpawnParams {
                grid: self.params.grid,
                quoted_session_ids: self.params.quoted_session_ids.clone(),
                ..params.clone()
            }
    }

    fn end(&self) {
        if !self.is_unwanted.replace(true) {
            self.kill();
        }
    }

    fn kill(&self) {
        if let Some(pty) = self.pty() {
            safe_kill_pty(&*pty);
        }
    }

    fn is_of(&self, session_id: &str) -> bool {
        self.params.session_id == session_id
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

/// A shell, and the timer that ends it.
type Kept = (Rc<Shell>, TimerId);

/// The terminal host, with at most one shell that is ready.
pub struct ReadyShells {
    this: Weak<Self>,
    host: Rc<dyn SessionHost>,
    main: MainThread,
    ready: RefCell<Option<Kept>>,
    /// The shells of the starts that are on their way to them. The next hint leaves them alone. One that was ended stays
    /// here, so that its start waits for the end: the host knows both terminals by the one session.
    claimed: RefCell<Vec<Kept>>,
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
            claimed: RefCell::default(),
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
                shell.kill();
            }
        });
    }

    /// Whether the shell of this session is still there to be taken. One that was told to end is not.
    #[must_use]
    pub fn is_ready(&self, session_id: &str) -> bool {
        let ready = self.ready.borrow();
        let shell = ready.as_ref().map(|(shell, _)| shell);
        shell.is_some_and(|shell| {
            shell.is_of(session_id) && !shell.is_unwanted.get() && !shell.is_gone()
        })
    }

    /// Keeps the shell for the start of this session, which has work to do before it opens its terminal. Whether it was
    /// there. A start that fails before then calls [`Self::end_of_session`].
    pub fn claim(&self, session_id: &str) -> bool {
        if !self.is_ready(session_id) {
            return false;
        }
        let Some(shell) = self.take(session_id) else {
            return false;
        };
        let claimed = Rc::downgrade(&shell);
        let too_old = self.main.timers.after(READY_SHELL_KEPT, move || {
            if let Some(shell) = claimed.upgrade() {
                shell.end();
            }
        });
        self.claimed.borrow_mut().push((shell, too_old));
        true
    }

    /// Whether a start is on its way to this shell.
    #[must_use]
    pub fn is_claimed(&self, session_id: &str) -> bool {
        let claimed = self.claimed.borrow();
        claimed.iter().any(|(shell, _)| shell.is_of(session_id))
    }

    fn all(&self) -> Vec<Rc<Shell>> {
        let (ready, claimed) = (self.ready.borrow(), self.claimed.borrow());
        let kept = ready.iter().chain(claimed.iter());
        kept.map(|(shell, _)| Rc::clone(shell)).collect()
    }

    /// The shells without a session, for whoever ends all terminals of the app.
    #[must_use]
    pub fn pids(&self) -> Vec<u32> {
        let shells = self.all().into_iter();
        shells.filter_map(|shell| shell.pty()?.pid()).collect()
    }

    /// Ends every shell without a session: the app quits.
    pub fn end_all(&self) {
        for shell in self.all() {
            shell.end();
        }
    }

    /// Ends the shell of this session, which no start takes any longer.
    pub fn end_of_session(&self, session_id: &str) {
        if let Some(shell) = self.take(session_id) {
            shell.end();
        }
    }

    /// Ends the shell that waits, if there is one. One that a start is on its way to stays.
    fn end(&self) {
        if let Some((shell, too_old)) = self.ready.take() {
            self.main.timers.clear(too_old);
            shell.end();
        }
    }

    /// Ends the shells of this project now. What comes back waits until they are gone, two seconds at most.
    pub fn end_of_project(&self, project_id: &str) -> LocalBoxFuture<'static, ()> {
        let mut shells = self.all();
        shells.retain(|shell| shell.params.project_id == project_id);
        for shell in &shells {
            shell.end();
        }
        let ready = self.this.upgrade();
        Box::pin(async move {
            for shell in shells {
                if let Some(ready) = &ready {
                    ready.until_gone(&shell).await;
                }
            }
        })
    }

    /// Whether this session got the shell that was ready. It is answered once.
    pub fn was_taken_by(&self, session_id: &str) -> bool {
        let taken_by = &mut *self.taken_by.borrow_mut();
        taken_by
            .take_if(|taken_by| taken_by == session_id)
            .is_some()
    }

    fn take(&self, session_id: &str) -> Option<Rc<Shell>> {
        let is_its = |(shell, _): &mut Kept| shell.is_of(session_id);
        let ready = self.ready.borrow_mut().take_if(is_its);
        let (shell, too_old) = ready.or_else(|| {
            let mut claimed = self.claimed.borrow_mut();
            let place = claimed
                .iter()
                .position(|(shell, _)| shell.is_of(session_id))?;
            Some(claimed.remove(place))
        })?;
        self.main.timers.clear(too_old);
        Some(shell)
    }

    /// Waits for the end of a shell that was told to end, for as long as a start would.
    async fn until_gone(&self, shell: &Rc<Shell>) {
        let is_late = Rc::new(Cell::new(false));
        let (late, waiting) = (Rc::clone(&is_late), Rc::clone(shell));
        let limit = self.main.timers.after(END_WAIT, move || {
            tracing::warn!("[PTY] a shell that was ready did not end in time");
            late.set(true);
            waiting.changed.notify_waiters();
        });
        shell.until(|shell| shell.is_gone() || is_late.get()).await;
        self.main.timers.clear(limit);
    }

    /// Waits for a shell that has a session's id and is not the one it needs.
    async fn clear_away(&self, shell: &Rc<Shell>) {
        shell.end();
        self.until_gone(shell).await;
        // The session belongs to the start from here on, also when the shell still runs.
        shell.set(Opening::Gone);
    }
}

impl SessionHost for ReadyShells {
    fn spawn(
        &self,
        params: SpawnParams,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PtyHandle>, SpawnFailure>> {
        let found = self.take(&params.session_id).zip(self.this.upgrade());
        let Some((shell, ready)) = found else {
            return self.host.spawn(params);
        };
        Box::pin(async move {
            if shell.is_same(&params) && !shell.is_unwanted.get() {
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
