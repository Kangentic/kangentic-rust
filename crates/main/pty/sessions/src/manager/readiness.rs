//! Whether an agent is there to be shown and typed to, and sessions nobody may see yet.

use std::cell::Cell;
use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_pty_lifecycle::lifecycle::agent_output_tracker::AGENT_READY_CEILING_MS;
use kangentic_shared_types::SessionStatus;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::SessionManager;
use crate::events::{EventKind, ManagerEvent};
use crate::registry::ManagedSession;
use crate::turns::{Answer, begin, settled};
use crate::typing::output_settle::{SettleOptions, wait_for_output_settle};

const ALT_SCREEN_POLL: Duration = Duration::from_millis(100);
/// How long after it told of its start an agent may still take the whole screen. Claude took 560 ms at most.
const LATE_ALT_SCREEN_MS: f64 = 5_000.0;
/// How often the screen is read of an agent that started without the whole screen.
const CLASSIC_SCREEN_READ_MS: f64 = 1_000.0;
const STARTUP_DRAWN_IDLE: Duration = Duration::from_millis(600);
const STARTUP_DRAWN_CAP: Duration = Duration::from_secs(5);

fn is_cancelled(signal: Option<&CancellationToken>) -> bool {
    signal.is_some_and(CancellationToken::is_cancelled)
}

impl SessionManager {
    /// `isHiddenUntilAdopted(sessionId)`
    #[must_use]
    pub fn is_hidden(&self, session_id: &str) -> bool {
        self.hidden.borrow().contains(session_id)
    }

    /// `adoptSession(sessionId)`: the windows hear of a hidden session from now on. `false` when there is none
    /// that runs.
    pub fn adopt_session(&self, session_id: &str) -> bool {
        let Some(session) = self.registry.get(session_id) else {
            return false;
        };
        let runs = session.pty.borrow().is_some() && session.status.get() == SessionStatus::Running;
        if !runs || !self.is_hidden(session_id) {
            return false;
        }
        self.hidden.borrow_mut().remove(session_id);
        self.session_changed(&session);
        if !self.telemetry.restart_idle_clock(session_id)
            && let Some(activity) = self.telemetry.session_activity(session_id)
        {
            self.emit(&ManagerEvent::Activity {
                session_id: session_id.to_owned(),
                activity,
                reason: self.activity_reason(session_id),
            });
        }
        let usage = self.telemetry.usage_of_session(session_id);
        if let Some(usage) = usage {
            self.emit(&ManagerEvent::Usage {
                session_id: session_id.to_owned(),
                usage: Box::new(usage),
            });
        }
        if self.first_output.has_emitted(session_id) {
            self.emit(&ManagerEvent::FirstOutput {
                session_id: session_id.to_owned(),
            });
        }
        true
    }

    pub(super) fn without_hidden<T>(
        &self,
        mut entries: IndexMap<String, T>,
    ) -> IndexMap<String, T> {
        let hidden = self.hidden.borrow();
        entries.retain(|session_id, _| !hidden.contains(session_id));
        entries
    }

    /// `awaitAgentReady(sessionId, timeoutMs)`: whether the agent could be shown in that time. It listens from
    /// this call on.
    pub fn await_agent_ready(self: &Rc<Self>, session_id: &str, timeout: Duration) -> Answer<bool> {
        if self.first_output.has_emitted(session_id) {
            return settled(true);
        }
        let (send, answered) = oneshot::channel();
        let answer = Rc::new(Cell::new(Some(send)));
        let finish = move |is_ready: bool| {
            if let Some(answer) = answer.take() {
                // Nobody waits any more when this fails.
                let _ = answer.send(is_ready);
            }
        };
        let (id, on_ready) = (session_id.to_owned(), finish.clone());
        let hears_ready = self.events.on(EventKind::FirstOutput, move |event| {
            if event.first_session_id() == Some(&id) {
                on_ready(true);
            }
        });
        let hears_exit = [EventKind::Exit, EventKind::HiddenSessionExit].map(|kind| {
            let (id, on_exit) = (session_id.to_owned(), finish.clone());
            self.events.on(kind, move |event| {
                if event.first_session_id() == Some(&id) {
                    on_exit(false);
                }
            })
        });
        let id = session_id.to_owned();
        let timer = self.after(timeout, move |manager| {
            finish(manager.first_output.has_emitted(&id));
        });
        let timers = self.parts.main.timers.clone();
        begin(&self.parts.main, async move {
            let is_ready = answered.await.unwrap_or(false);
            timers.clear(timer);
            drop((hears_ready, hears_exit));
            is_ready
        })
    }

    pub(super) fn has_alt_screen(&self, session_id: &str) -> bool {
        self.in_alt_screen.borrow().get(session_id) == Some(&true)
    }

    /// Waits until the original would look again, or until news make `is_ready` true. Whether it is. News of another
    /// session moves no look.
    async fn news_before_next_look(&self, is_ready: impl Fn() -> bool) -> bool {
        let mut next_look = pin!(self.parts.main.sleep(ALT_SCREEN_POLL));
        loop {
            tokio::select! {
                biased;
                () = self.may_take_input.notified() => if is_ready() {
                    return true;
                },
                () = &mut next_look => return is_ready(),
            }
        }
    }

    /// `awaitAltScreen(sessionId, timeoutMs, signal)`. The original looks every 100 ms. Here the news itself ends the
    /// wait, and the look is for all else that ends it.
    pub fn await_alt_screen(
        self: &Rc<Self>,
        session_id: &str,
        timeout: Duration,
        signal: Option<CancellationToken>,
    ) -> Answer<bool> {
        if self.has_alt_screen(session_id) {
            return settled(true);
        }
        if timeout.is_zero() || is_cancelled(signal.as_ref()) || !self.has_terminal(session_id) {
            return settled(false);
        }
        let (manager, id) = (self.clone(), session_id.to_owned());
        let deadline = self.now() + timeout.as_secs_f64() * 1000.0;
        let signal = signal.unwrap_or_default();
        begin(&self.parts.main, async move {
            loop {
                let is_ready = || manager.has_alt_screen(&id);
                tokio::select! {
                    biased;
                    () = signal.cancelled() => return false,
                    came = manager.news_before_next_look(is_ready) => if came {
                        return true;
                    }
                }
                if manager.now() >= deadline || !manager.has_terminal(&id) {
                    return false;
                }
            }
        })
    }

    /// Whether the agent told of its start long enough ago to have the whole screen by now, never took it, and has not
    /// said that it ended. One that took it and is out of it again has likely ended, and its shell would run a text.
    fn started_outside_alt_screen(&self, session: &ManagedSession) -> bool {
        let started_at = session.agent_start_observed_at.get();
        started_at.is_some_and(|started_at| self.now() - started_at >= LATE_ALT_SCREEN_MS)
            && session.alt_screen_entered_at.get().is_none()
            && session.agent_announced_end_at.get().is_none()
    }

    /// Whether an agent that was expected to take the whole screen waits at its input box without it. No question is
    /// open on its screen, and its program is there.
    async fn is_at_classic_input_box(self: &Rc<Self>, session: &ManagedSession) -> bool {
        let is_free = self
            .automated_keys_screen_blocker(&session.id)
            .await
            .is_none()
            && !self.has_agent_left(&session.id).await;
        // It can have ended or taken the whole screen during those looks.
        let current = self.registry.get(&session.id);
        is_free
            && current.is_some_and(|current| {
                current.pty.borrow().is_some() && self.started_outside_alt_screen(&current)
            })
    }

    /// `awaitInputReady(sessionId, timeoutMs, signal)`: some agents take keys only once they have the whole
    /// screen. Until then any screen on show is a question that a text would answer. As in
    /// [`Self::await_alt_screen`], the news ends the wait.
    ///
    /// Such an agent can still draw without the whole screen, when a variable of the user's shell says so. That
    /// its start was told parts the two: no agent tells of it before its first questions are answered. An agent that
    /// has ended looks the same from here, so [`Self::is_at_classic_input_box`] looks for its program too.
    pub fn await_input_ready(
        self: &Rc<Self>,
        session_id: &str,
        timeout: Duration,
        signal: Option<CancellationToken>,
    ) -> Answer<bool> {
        if !self.input_in_alternate_screen.borrow().contains(session_id) {
            return settled(true);
        }
        let (manager, id) = (self.clone(), session_id.to_owned());
        let deadline = self.now() + timeout.as_secs_f64() * 1000.0;
        begin(&self.parts.main, async move {
            let is_ready =
                || manager.has_alt_screen(&id) || manager.took_prompt.borrow().contains(&id);
            let mut next_screen_read = 0.0;
            loop {
                if is_ready() {
                    return true;
                }
                let Some(session) = manager.registry.get(&id) else {
                    return false;
                };
                if session.status.get() != SessionStatus::Queued && session.pty.borrow().is_none() {
                    return false;
                }
                let now = manager.now();
                if now >= next_screen_read && manager.started_outside_alt_screen(&session) {
                    next_screen_read = now + CLASSIC_SCREEN_READ_MS;
                    if manager.is_at_classic_input_box(&session).await {
                        // So `await_startup_drawn` waits for its drawing from now on.
                        manager.input_in_alternate_screen.borrow_mut().remove(&id);
                        return true;
                    }
                }
                if is_cancelled(signal.as_ref()) || manager.now() >= deadline {
                    return false;
                }
                if manager.news_before_next_look(is_ready).await {
                    return true;
                }
            }
        })
    }

    /// `awaitStartupDrawn(sessionId, signal)`: the agent has drawn its first screen, or the wait was given up.
    pub fn await_startup_drawn(
        self: &Rc<Self>,
        session_id: &str,
        signal: &CancellationToken,
    ) -> impl Future<Output = ()> + 'static {
        let needs_wait = !self.input_in_alternate_screen.borrow().contains(session_id);
        let drawn = needs_wait.then(|| {
            let options = SettleOptions {
                idle: STARTUP_DRAWN_IDLE,
                cap: STARTUP_DRAWN_CAP,
                until: None,
                floor: Duration::ZERO,
            };
            wait_for_output_settle(
                &self.parts.main.timers,
                &**self,
                session_id,
                options,
                signal,
            )
        });
        async move {
            if let Some(drawn) = drawn {
                // Giving up is an end like any other here.
                let _ = drawn.await;
            }
        }
    }

    /// `isAgentLaunching(sessionId)`: its terminal is there, and it is still covered.
    #[must_use]
    pub fn is_agent_launching(&self, session_id: &str) -> bool {
        let Some(session) = self.registry.get(session_id) else {
            return false;
        };
        #[expect(clippy::cast_precision_loss, reason = "a small constant")]
        let ceiling = AGENT_READY_CEILING_MS as f64;
        session.status.get() == SessionStatus::Running
            && session.pty.borrow().is_some()
            // A start time that cannot be read is no reason to stop waiting.
            && !matches!(
                (self.now() - session.started_at_ms()).partial_cmp(&ceiling),
                Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
            )
            && !self.first_output.has_emitted(session_id)
    }

    /// `awaitAgentLaunched(sessionId, timeoutMs, signal)`
    pub fn await_agent_launched(
        self: &Rc<Self>,
        session_id: &str,
        timeout: Duration,
        signal: Option<CancellationToken>,
    ) -> Answer<bool> {
        let (manager, id) = (self.clone(), session_id.to_owned());
        let deadline = self.now() + timeout.as_secs_f64() * 1000.0;
        begin(&self.parts.main, async move {
            loop {
                let Some(session) = manager.registry.get(&id) else {
                    return false;
                };
                if session.status.get() != SessionStatus::Queued {
                    if session.status.get() != SessionStatus::Running
                        || session.pty.borrow().is_none()
                    {
                        return false;
                    }
                    if !manager.is_agent_launching(&id) {
                        return true;
                    }
                }
                drop(session);
                if is_cancelled(signal.as_ref()) || manager.now() >= deadline {
                    return false;
                }
                manager.parts.main.sleep(ALT_SCREEN_POLL).await;
            }
        })
    }

    pub(super) fn mark_agent_ready(&self, session_id: &str) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let has_ended = matches!(
            session.status.get(),
            SessionStatus::Exited | SessionStatus::Suspended
        );
        if session.intentional_exit.get()
            || has_ended
            || !self.first_output.mark_emitted(session_id)
        {
            return;
        }
        self.emit(&ManagerEvent::FirstOutput {
            session_id: session_id.to_owned(),
        });
    }

    /// An agent that never says it is ready is shown after a while all the same.
    pub(super) fn arm_agent_ready_ceiling(&self, session_id: &str) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        if session.agent.is_none() || session.status.get() != SessionStatus::Running {
            return;
        }
        let (this, id) = (self.this.clone(), session_id.to_owned());
        let ceiling = Duration::from_millis(AGENT_READY_CEILING_MS);
        self.first_output.arm_ceiling(session_id, ceiling, move || {
            if let Some(manager) = this.upgrade() {
                manager.set_once(&session.ready_ceiling_at);
                manager.mark_agent_ready(&id);
            }
        });
    }
}
