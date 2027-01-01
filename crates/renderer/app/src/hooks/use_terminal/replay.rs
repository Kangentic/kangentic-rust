//! What a session printed before: written into a new terminal, and again when the terminal lost it.
//!
//! Output that comes meanwhile waits. Every way a replay ends lets it through, tells the pane's host, and gives
//! the terminal the keyboard if it may have it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::hooks::use_terminal::incoming_write_queue::{
    DEFAULT_INCOMING_CHUNK, OutputTerminal, write_chunked_to_terminal,
};
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js;
use kangentic_shared_types::SessionResizeResult;
use kangentic_ui_stores_board::{Running, Subscription};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::ScrollRegion;
use kangentic_ui_utils_text::terminal::terminal_clipboard::strip_osc52_sequences;
use serde_json::{Value, json};

use super::TerminalPane;
use super::held_grid::Scrollback;
use super::page_terminal::PageTerminal;
use super::replay_width::{ReplayWidth, ReplayWidthDecision, resolve_replay_width_action};

/// How long a replay may take before the output goes on without it.
const SCROLLBACK_WATCHDOG_MS: f64 = 5000.0;
/// How often a replay that never came is asked for again, one after the other.
const MAX_STUCK_REPLAY_RECOVERIES: u32 = 1;

/// How a terminal is written anew.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReloadOptions {
    /// Leave the program at the size it has.
    pub skip_resize: bool,
    /// Leave the keyboard where it is.
    pub skip_focus: bool,
    /// It is the same replay once more, at another width.
    pub(super) is_reissue: bool,
}

impl ReloadOptions {
    /// For a program that has its new size already.
    pub const KEEP_SIZE: Self = Self {
        skip_resize: true,
        skip_focus: false,
        is_reissue: false,
    };
    /// For a terminal that has to stay without the keyboard.
    pub const KEEP_KEYBOARD: Self = Self {
        skip_resize: false,
        skip_focus: true,
        is_reissue: false,
    };
    /// Neither the size nor the keyboard: for one that the user did not ask for.
    pub(super) const QUIET: Self = Self {
        skip_resize: true,
        skip_focus: true,
        is_reissue: false,
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trigger {
    Mount,
    Reload,
}

impl Trigger {
    const fn name(self) -> &'static str {
        match self {
            Self::Mount => "mount",
            Self::Reload => "reload",
        }
    }
}

/// One replay.
#[derive(Clone, Copy)]
struct Replay {
    trigger: Trigger,
    /// A newer one has a higher number, and then this one changes nothing any more.
    generation: u32,
    skip_focus: bool,
}

pub(super) struct ReplayState {
    /// Whether one is under way.
    pub(super) is_pending: Cell<bool>,
    generation: Cell<u32>,
    /// Whether the terminal still has to ask for the keyboard.
    owes_focus: Cell<bool>,
    watchdog: RefCell<Option<Subscription>>,
    stuck_recoveries: Cell<u32>,
    width_attempts: Cell<u32>,
}

impl Default for ReplayState {
    fn default() -> Self {
        Self {
            is_pending: Cell::new(false),
            generation: Cell::new(0),
            owes_focus: Cell::new(false),
            watchdog: RefCell::default(),
            stuck_recoveries: Cell::new(0),
            width_attempts: Cell::new(0),
        }
    }
}

impl ReplayState {
    pub(super) fn clear_watchdog(&self) {
        drop(self.watchdog.take());
    }
}

impl TerminalPane {
    fn settle_replay(self: &Rc<Self>, should_resume_output: bool) {
        self.replay.is_pending.set(false);
        if should_resume_output {
            self.resume_output();
        }
        let settled = self.options.borrow().on_scrollback_settled.clone();
        if let Some(settled) = settled {
            settled();
        }
        self.recheck_pty_echo();
    }

    /// Gives a terminal that came the keyboard, once for each time it was owed.
    fn focus_on_arrival(self: &Rc<Self>, site: ArrivalFocusSite) {
        if !self.replay.owes_focus.replace(false) {
            return;
        }
        let pane = Rc::clone(self);
        self.frame.frames.request_frame(Box::new(move |_| {
            let Some(terminal) = pane.terminal() else {
                return;
            };
            if terminal.is_find_field_focused() {
                return;
            }
            let may_take = pane.options.borrow().may_take_arrival_focus.clone();
            if may_take.is_none_or(|may_take| may_take(site, terminal.element().as_ref())) {
                terminal.focus();
            }
        }));
    }

    fn arm_watchdog(self: &Rc<Self>, replay: Replay) {
        self.replay.clear_watchdog();
        let watchdog = self.later(SCROLLBACK_WATCHDOG_MS, move |pane| {
            pane.replay.watchdog.take();
            if pane.is_stale(replay) || !pane.replay.is_pending.get() {
                return;
            }
            // Whatever still comes of it is too late.
            pane.replay.generation.set(replay.generation + 1);
            pane.settle_replay(true);
            pane.focus_on_arrival(ArrivalFocusSite::ReplayWatchdog);
            let recoveries = pane.replay.stuck_recoveries.get();
            let can_recover = recoveries < MAX_STUCK_REPLAY_RECOVERIES;
            pane.trace_replay(
                "replay-watchdog",
                replay,
                || json!({ "recovering": can_recover }),
            );
            if can_recover {
                pane.replay.stuck_recoveries.set(recoveries + 1);
                pane.reload_scrollback(ReloadOptions::QUIET);
            }
        });
        self.replay.watchdog.replace(Some(watchdog));
    }

    fn is_stale(&self, replay: Replay) -> bool {
        self.replay.generation.get() != replay.generation
    }

    /// The same, and says so in the trace.
    fn is_overtaken(&self, replay: Replay, at: &str) -> bool {
        let is_stale = self.is_stale(replay);
        if is_stale {
            let current = self.replay.generation.get();
            self.trace_replay(
                "replay-abort",
                replay,
                || json!({ "current": current, "at": at }),
            );
        }
        is_stale
    }

    fn trace_replay(&self, event: &str, replay: Replay, detail: impl FnOnce() -> Value) {
        self.trace(event, || {
            let mut line =
                json!({ "trigger": replay.trigger.name(), "generation": replay.generation });
            if let (Value::Object(line), Value::Object(detail)) = (&mut line, detail()) {
                line.extend(detail);
            }
            line
        });
    }

    fn begin_replay(self: &Rc<Self>, trigger: Trigger, skip_focus: bool, detail: Value) -> Replay {
        self.replay.is_pending.set(true);
        if !skip_focus {
            self.replay.owes_focus.set(true);
        }
        let generation = self.replay.generation.get() + 1;
        self.replay.generation.set(generation);
        let replay = Replay {
            trigger,
            generation,
            skip_focus,
        };
        self.trace_replay("replay-start", replay, || detail);
        self.arm_watchdog(replay);
        replay
    }

    /// Writes what the session printed before into a terminal that was just made.
    /// Gives how long the fit took, in milliseconds.
    pub(super) fn replay_on_mount(
        self: &Rc<Self>,
        terminal: &dyn PageTerminal,
        session_id: &str,
    ) -> f64 {
        let is_suppressed = self.is_suppressed.get();
        let replay = self.begin_replay(
            Trigger::Mount,
            false,
            json!({ "suppressed": is_suppressed }),
        );
        let cols_before = terminal.grid().cols;
        let (outcome, took) = self.first_fit(terminal);
        self.trace("fit", || {
            self.describe_fit("initial", Some(cols_before), &outcome)
        });
        let grid = terminal.grid();
        let (asked, scrollback) = if is_suppressed {
            (self.request_grid(session_id, grid, "mount"), None)
        } else {
            self.request_grid_and_scrollback(session_id, grid, "mount")
        };
        self.run_replay(replay, session_id, Some(asked), scrollback, !is_suppressed);
        took
    }

    /// Writes the terminal anew from what the session printed.
    pub fn reload_scrollback(self: &Rc<Self>, options: ReloadOptions) {
        let session_id = self.session_id();
        let (Some(session_id), Some(terminal)) = (session_id.clone(), self.terminal()) else {
            let reason = if session_id.is_none() {
                "no-session"
            } else {
                "no-terminal"
            };
            self.trace(
                "replay-skipped",
                || json!({ "trigger": "reload", "reason": reason }),
            );
            return;
        };
        if !options.is_reissue {
            self.replay.width_attempts.set(0);
        }
        let detail = json!({ "skipResize": options.skip_resize });
        let replay = self.begin_replay(Trigger::Reload, options.skip_focus, detail);
        let cols_before = terminal.grid().cols;
        let outcome = self.fit_terminal("reload-initial", false);
        self.trace("fit", || {
            self.describe_fit("reload-initial", Some(cols_before), &outcome)
        });
        let (asked, scrollback) = if options.skip_resize {
            (None, None)
        } else {
            let (asked, scrollback) =
                self.request_grid_and_scrollback(&session_id, terminal.grid(), "reload");
            (Some(asked), scrollback)
        };
        self.run_replay(replay, &session_id, asked, scrollback, true);
    }

    /// Writes the session's output from after the program got the size. It is asked for here unless it was asked with the
    /// size.
    fn run_replay(
        self: &Rc<Self>,
        replay: Replay,
        session_id: &str,
        asked: Option<Running<Result<SessionResizeResult, CaughtError>>>,
        scrollback: Option<Scrollback>,
        is_wanted: bool,
    ) {
        let (pane, session_id) = (Rc::clone(self), session_id.to_owned());
        drop(self.start(async move {
            let scrollback = async {
                if let Some(asked) = asked {
                    asked.await?;
                }
                if let Some(scrollback) = scrollback {
                    scrollback.await
                } else if is_wanted {
                    pane.page.line.get_scrollback(&session_id).await
                } else {
                    Ok(String::new())
                }
            };
            match scrollback.await {
                Ok(scrollback) => pane.write_replay(replay, &scrollback),
                Err(error) => pane.replay_failed(replay, &error),
            }
        }));
    }

    fn replay_failed(self: &Rc<Self>, replay: Replay, error: &CaughtError) {
        if self.is_stale(replay) {
            return;
        }
        self.trace_replay("replay-error", replay, || json!({}));
        let trigger = IndexMap::from([("trigger".to_owned(), replay.trigger.name().into())]);
        let contexts = IndexMap::from([("replay".to_owned(), trigger)]);
        let failures = &self.page.failures;
        failures.report_renderer_failure("terminal", "replay", error, contexts);
        self.replay.clear_watchdog();
        self.settle_replay(false);
        self.focus_on_arrival(ArrivalFocusSite::ReplayError);
    }

    fn write_replay(self: &Rc<Self>, replay: Replay, scrollback: &str) {
        if self.is_overtaken(replay, "resolve") {
            return;
        }
        if !scrollback.is_empty() {
            // What waited is part of it.
            let dropped = self.drop_waiting_output();
            if dropped > 0 {
                self.trace_replay("replay-drop-held", replay, || json!({ "bytes": dropped }));
            }
        }
        let Some(terminal) = self.terminal().filter(|_| !scrollback.is_empty()) else {
            self.replay_written(replay, None);
            return;
        };
        let cols_at_write = (replay.trigger == Trigger::Reload).then(|| {
            terminal.reset();
            terminal.grid().cols
        });
        self.trace_replay("replay-write", replay, || {
            let mut detail = json!({ "bytes": js::length(scrollback) });
            if let Some(cols) = cols_at_write {
                detail["cols"] = cols.into();
            }
            detail
        });
        let (written, aborts) = (Rc::clone(self), Rc::clone(self));
        write_chunked_to_terminal(
            terminal as Rc<dyn OutputTerminal>,
            strip_osc52_sequences(scrollback).into_owned(),
            move || written.replay_written(replay, cols_at_write),
            DEFAULT_INCOMING_CHUNK,
            move || aborts.is_overtaken(replay, "chunk"),
        );
    }

    /// The terminal has taken the whole of it in.
    fn replay_written(self: &Rc<Self>, replay: Replay, cols_at_write: Option<u32>) {
        if self.is_overtaken(replay, "after-write") {
            return;
        }
        self.replay.clear_watchdog();
        let terminal = self.terminal();
        let cols_now = || terminal.as_ref().map(|terminal| terminal.grid().cols);
        if terminal.is_some() {
            let phase = match replay.trigger {
                Trigger::Mount => "after-replay",
                Trigger::Reload => "reload-after-replay",
            };
            let cols_before = cols_now();
            let outcome = self.fit_terminal(phase, false);
            self.trace("fit", || self.describe_fit(phase, cols_before, &outcome));
        }
        // Only a reload has a width to compare, since the first screen was printed before the terminal was.
        let width = (replay.trigger == Trigger::Reload).then(|| {
            resolve_replay_width_action(ReplayWidth {
                cols_at_write,
                cols_now: cols_now(),
                alt_screen: terminal
                    .as_ref()
                    .is_some_and(|terminal| terminal.place().is_alternate),
                attempts: self.replay.width_attempts.get(),
            })
        });
        let is_repeated = matches!(width, Some(ReplayWidthDecision::Replay { .. }));
        if let Some(terminal) = &terminal
            && !is_repeated
        {
            self.is_at_bottom.set(self.restore_place(&**terminal));
        }
        self.replay.stuck_recoveries.set(0);
        self.trace_replay("replay-done", replay, || {
            let mut detail = json!({ "cols": cols_now() });
            if let Some(width) = width {
                let (action, reason) = match width {
                    ReplayWidthDecision::Accept { reason, .. } => ("accept", Some(reason)),
                    ReplayWidthDecision::Replay { .. } => ("replay", None),
                };
                detail["colsAtWrite"] = json!(cols_at_write);
                detail["widthAction"] = action.into();
                detail["widthReason"] = json!(reason);
            }
            // A session whose terminal is gone has a region of nothing.
            let gone = ScrollRegion {
                top: None,
                bottom: None,
                rows: None,
            };
            let region = self.session_id().map(|_| {
                let terminal = terminal.as_ref();
                terminal.map_or(gone, |terminal| terminal.scroll_region())
            });
            if let (Some(ScrollRegion { top, bottom, rows }), Value::Object(detail)) =
                (region, &mut detail)
            {
                let is_full = match (top, bottom, rows) {
                    (Some(top), Some(bottom), Some(rows)) => Some(top == 0 && bottom + 1 >= rows),
                    _ => None,
                };
                detail.insert("scrollRegionTop".to_owned(), json!(top));
                detail.insert("scrollRegionBottom".to_owned(), json!(bottom));
                detail.insert("scrollRegionFull".to_owned(), json!(is_full));
            }
            detail
        });
        self.settle_replay(true);
        match width {
            Some(ReplayWidthDecision::Replay { next_attempts }) => {
                self.replay.width_attempts.set(next_attempts);
                self.reload_scrollback(ReloadOptions {
                    skip_resize: false,
                    skip_focus: replay.skip_focus,
                    is_reissue: true,
                });
            }
            Some(ReplayWidthDecision::Accept { refund_budget, .. }) => {
                if refund_budget {
                    self.replay.width_attempts.set(0);
                }
                // One that leaves the keyboard alone also leaves what an earlier one owes.
                if !replay.skip_focus {
                    self.focus_on_arrival(ArrivalFocusSite::Reload);
                }
            }
            None => self.focus_on_arrival(ArrivalFocusSite::MountReplay),
        }
    }

    /// Scrolls to where the user was when the session's last terminal went, or down. Whether it is down now.
    fn restore_place(&self, terminal: &dyn PageTerminal) -> bool {
        let saved = self
            .session_id()
            .and_then(|session_id| self.page.saved_places.take(&session_id));
        match saved {
            Some(line) => terminal.scroll_to_line(line),
            None => terminal.scroll_to_bottom(),
        }
        saved.is_none()
    }
}
