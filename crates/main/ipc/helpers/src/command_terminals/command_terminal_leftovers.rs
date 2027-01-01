//! `command-terminal-leftovers.ts`: what a Command Terminal's agent left running is ended once the terminal is gone.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_i18n::Locale;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_shared_domain::command_terminal::command_terminal_display_name;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::Session;
use kangentic_workflows::agent::agent_app::Background;
use tokio::sync::oneshot;

use crate::app::{AppState, Failure, Listening, SessionEvents, Sessions};
use crate::command_terminals::command_terminal_background_session::EndedCommandTerminal;

/// `COMMAND_TERMINAL_REAP_DELAY_MS`
pub const COMMAND_TERMINAL_REAP_DELAY: Duration = Duration::from_secs(5);
/// `COMMAND_TERMINAL_REAP_RETRY_DELAY_MS`
pub const COMMAND_TERMINAL_REAP_RETRY_DELAY: Duration = Duration::from_secs(60);

/// `LaterReapOutcome`: what became of the later reap that reports of the first one waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaterReapOutcome {
    Failed,
    Done,
    /// It never ran.
    Skipped,
    /// The first one finished, so there is no later one.
    NoneDue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReapAttempt {
    First,
    Later,
}

/// `TaskReapReportHold`: keeps back what a failed reap reports until the later reap is over.
pub trait ReapReportHold: Any {
    /// Only the first call counts.
    fn settle(&self, outcome: LaterReapOutcome);
}

/// `CommandTerminalLeftoverTask` and the folder it ran in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTerminalLeftovers {
    pub project_path: String,
    /// The terminal's process tag.
    pub id: String,
    pub title: String,
    pub wsl_distros: Vec<String>,
}

/// Whether a terminal that ended to start again did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RespawnOutcome {
    Starting,
    Back,
    Gone,
}

/// What the reaper asks of the rest of the app (`CommandTerminalLeftoverDeps`).
pub trait LeftoverApp: AppState {
    /// `new TaskReapReportHold()`
    fn hold_reports(&self) -> Rc<dyn ReapReportHold>;

    /// `holdOutcomeAfterReap`. `None` is `reap_later`.
    fn hold_outcome_after_reap(
        &self,
        attempt: ReapAttempt,
        finished: bool,
    ) -> Option<LaterReapOutcome>;

    /// Whether the reap finished.
    fn reap(
        &self,
        leftovers: &CommandTerminalLeftovers,
        hold: Rc<dyn ReapReportHold>,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>>;

    /// Whether a terminal runs or starts under the tag of that session again.
    fn tag_is_live(&self, session: &Session) -> bool;

    /// `stopEndedCommandTerminalBackgroundSession`
    fn stop_background_session(
        &self,
        ended: EndedCommandTerminal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    fn will_restore(&self, session: &Session) -> bool;

    fn respawn_outcome(&self, session: &Session) -> RespawnOutcome;
}

#[derive(Clone)]
pub struct CommandTerminalLeftoverParts {
    pub sessions: Rc<dyn Sessions>,
    pub events: Rc<dyn SessionEvents>,
    pub app: Rc<dyn LeftoverApp>,
    pub background: Rc<dyn Background>,
    pub timers: Rc<Timers>,
    /// The language the user reads.
    pub locale: Rc<dyn Fn() -> Locale>,
}

pub struct CommandTerminalLeftoverReaper {
    parts: CommandTerminalLeftoverParts,
    timers: RefCell<HashSet<TimerId>>,
    open_holds: RefCell<Vec<Rc<dyn ReapReportHold>>>,
    listening: RefCell<Option<Listening>>,
    is_disposed: Cell<bool>,
}

/// Leftovers that are due, and whose they are.
struct DueReap {
    session: Session,
    leftovers: CommandTerminalLeftovers,
    hold: Rc<dyn ReapReportHold>,
}

/// Ends when the background session is stopped.
type BackgroundStop = oneshot::Receiver<()>;

impl CommandTerminalLeftoverReaper {
    #[must_use]
    pub fn new(parts: CommandTerminalLeftoverParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            timers: RefCell::default(),
            open_holds: RefCell::default(),
            listening: RefCell::default(),
            is_disposed: Cell::new(false),
        })
    }

    pub fn start(self: &Rc<Self>) {
        if self.listening.borrow().is_some() || self.is_disposed.get() {
            return;
        }
        let reaper = Rc::downgrade(self);
        let listening = self
            .parts
            .events
            .on_removed(Rc::new(move |session_id, session| {
                if let Some(reaper) = reaper.upgrade() {
                    reaper.removed(session_id, session);
                }
            }));
        *self.listening.borrow_mut() = Some(listening);
    }

    pub fn dispose(&self) {
        if self.is_disposed.replace(true) {
            return;
        }
        drop(self.listening.take());
        for timer in self.timers.take() {
            self.parts.timers.clear(timer);
        }
        for hold in self.open_holds.take() {
            hold.settle(LaterReapOutcome::Skipped);
        }
    }

    fn removed(self: &Rc<Self>, session_id: &str, session: Option<&Session>) {
        let Some(session) = session.filter(|session| is_command_terminal_session(*session)) else {
            return;
        };
        if session.cwd.is_empty() || self.is_disposed.get() {
            return;
        }
        let ended = self.ended_terminal(session_id, session);
        if session.command_terminal_respawn == Some(true) {
            self.await_respawn(session.clone(), ended);
        } else if !self.parts.app.will_restore(session) {
            let stop = self.start_background_stop(ended);
            self.schedule_reap(session.clone(), stop);
        }
    }

    fn await_respawn(self: &Rc<Self>, session: Session, ended: Option<EndedCommandTerminal>) {
        self.later(COMMAND_TERMINAL_REAP_DELAY, move |reaper| {
            if reaper.is_over() {
                return;
            }
            match reaper.parts.app.respawn_outcome(&session) {
                RespawnOutcome::Starting => reaper.await_respawn(session, ended),
                RespawnOutcome::Back => {}
                RespawnOutcome::Gone => {
                    let stop = reaper.start_background_stop(ended);
                    reaper.schedule_reap(session, stop);
                }
            }
        });
    }

    fn is_over(&self) -> bool {
        self.is_disposed.get() || self.parts.app.is_shutting_down()
    }

    fn schedule_reap(self: &Rc<Self>, session: Session, background_stop: Option<BackgroundStop>) {
        let label = session
            .command_terminal_label
            .as_ref()
            .and_then(Option::as_deref);
        let slot = session
            .command_terminal_slot
            .as_ref()
            .and_then(Option::as_deref);
        let distro = parse_wsl_shell_spec(&session.shell).and_then(|spec| spec.distro);
        let leftovers = CommandTerminalLeftovers {
            project_path: session.cwd.clone(),
            id: session.task_id.clone(),
            title: command_terminal_display_name(label, slot, (self.parts.locale)()),
            wsl_distros: distro
                .filter(|distro| !distro.is_empty())
                .into_iter()
                .collect(),
        };
        let hold = self.parts.app.hold_reports();
        self.open_holds.borrow_mut().push(hold.clone());
        let due = DueReap {
            session,
            leftovers,
            hold,
        };
        self.later(COMMAND_TERMINAL_REAP_DELAY, move |reaper| {
            let Some(background_stop) = background_stop else {
                reaper.reap(due, ReapAttempt::First);
                return;
            };
            let waiting = reaper.clone();
            reaper.parts.background.spawn(Box::pin(async move {
                // It is over too when nobody tells it any more.
                let _ = background_stop.await;
                waiting.reap(due, ReapAttempt::First);
            }));
        });
    }

    fn reap(self: &Rc<Self>, due: DueReap, attempt: ReapAttempt) {
        if self.is_over() {
            return;
        }
        if attempt == ReapAttempt::Later && self.parts.app.tag_is_live(&due.session) {
            self.settle(&due.hold, LaterReapOutcome::Skipped);
            return;
        }
        let reaping = self.parts.app.reap(&due.leftovers, due.hold.clone());
        let reaper = self.clone();
        self.parts.background.spawn(Box::pin(async move {
            let finished = reaping.await.unwrap_or_else(|error| {
                tracing::warn!("[COMMAND_TERMINAL] leftover reap failed (non-fatal): {error}");
                false
            });
            if let Some(outcome) = reaper.parts.app.hold_outcome_after_reap(attempt, finished) {
                reaper.settle(&due.hold, outcome);
                return;
            }
            tracing::info!(
                "[COMMAND_TERMINAL] leftover reap did not finish: reaping once more in {} s",
                COMMAND_TERMINAL_REAP_RETRY_DELAY.as_secs()
            );
            reaper.later(COMMAND_TERMINAL_REAP_RETRY_DELAY, move |reaper| {
                reaper.reap(due, ReapAttempt::Later);
            });
        }));
    }

    fn settle(&self, hold: &Rc<dyn ReapReportHold>, outcome: LaterReapOutcome) {
        self.open_holds
            .borrow_mut()
            .retain(|open| !Rc::ptr_eq(open, hold));
        hold.settle(outcome);
    }

    fn later(self: &Rc<Self>, delay: Duration, work: impl FnOnce(&Rc<Self>) + 'static) {
        if self.is_disposed.get() {
            return;
        }
        let reaper = Rc::downgrade(self);
        let timer = self.parts.timers.after_with_id(delay, move |timer| {
            if let Some(reaper) = reaper.upgrade() {
                reaper.timers.borrow_mut().remove(&timer);
                work(&reaper);
            }
        });
        self.timers.borrow_mut().insert(timer);
    }

    /// What the app only knows of the session until its row is gone.
    fn ended_terminal(&self, session_id: &str, session: &Session) -> Option<EndedCommandTerminal> {
        let agent_session_id = session
            .agent_session_id
            .clone()
            .filter(|id| !id.is_empty())?;
        let sessions = &self.parts.sessions;
        Some(EndedCommandTerminal {
            agent_name: sessions.agent_name(session_id),
            agent_session_id: Some(agent_session_id),
            cwd: session.cwd.clone(),
            cli_target: sessions.cli_target(session_id),
            account_id: sessions
                .home_account_id(session_id)
                .or_else(|| session.account_id.clone()),
        })
    }

    fn start_background_stop(&self, ended: Option<EndedCommandTerminal>) -> Option<BackgroundStop> {
        let ended = ended.filter(|_| !self.parts.app.is_shutting_down())?;
        let (stopped, stop) = oneshot::channel();
        let app = self.parts.app.clone();
        self.parts.background.spawn(Box::pin(async move {
            if let Err(error) = app.stop_background_session(ended).await {
                tracing::warn!(
                    "[COMMAND_TERMINAL] background session stop failed (non-fatal): {error}"
                );
            }
            // Nobody waits once the reaper is disposed.
            let _ = stopped.send(());
        }));
        Some(stop)
    }
}

impl fmt::Debug for CommandTerminalLeftoverParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalLeftoverParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for CommandTerminalLeftoverReaper {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalLeftoverReaper")
            .finish_non_exhaustive()
    }
}
