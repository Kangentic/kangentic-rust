//! The size of each terminal, and which windows show it.

use std::rc::Rc;
use std::time::Duration;

use indexmap::IndexSet;
use kangentic_activity_tracking::TimerId;
use kangentic_pty_host::protocol::HostCommand;
use kangentic_pty_lifecycle::pty_handle::PtyHandle;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_shared_types::{PtyResizeOrigin, SessionStatus};
use serde_json::json;

use super::SessionManager;
use super::host_events::ReassertTrigger;

/// Between the two resizes that make a program draw its screen again.
pub const TERMINAL_REPAINT_LEG_GAP: Duration = Duration::from_millis(60);
/// The size of a terminal only a phone shows.
const RESTING_COLS: u32 = 210;
const RESTING_ROWS: u32 = 48;
/// `DEFAULT_PTY_COLS` and `DEFAULT_PTY_ROWS`: the size a terminal starts with when nobody named one.
pub(super) const DEFAULT_PTY_GRID: Grid = Grid {
    cols: 120,
    rows: 30,
};
/// A phone shows nothing useful in fewer rows.
pub(super) const MOBILE_USABLE_MIN_ROWS: u32 = 20;

/// The second of the two resizes, which is still to come.
pub(super) struct RepaintRestore {
    pub(super) timer: TimerId,
    /// The size to go back to.
    pub(super) rows: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct ParkOptions {
    only_for_subscriber: bool,
    for_subscribing_phone: bool,
}

pub(super) fn is_same_pty(first: Option<&Rc<dyn PtyHandle>>, second: &Rc<dyn PtyHandle>) -> bool {
    first.is_some_and(|first| first.pty_id() == second.pty_id())
}

impl SessionManager {
    /// `reassertGeometryForBootingChild`: a program that starts misses a resize that comes before it listens,
    /// so its terminal is made one column narrower and back.
    pub(super) fn reassert_grid_of_booting_program(
        &self,
        session_id: &str,
        trigger: ReassertTrigger,
        disarm: bool,
    ) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let pty = session.pty.borrow().clone();
        let Some(pty) = pty.filter(|_| session.resize_applied_before_tui_ready.get()) else {
            return;
        };
        if disarm {
            session.resize_applied_before_tui_ready.set(false);
        }
        let (cols, rows) = (pty.columns(), pty.rows());
        let jiggle_cols = cols.saturating_sub(1).max(2);
        if jiggle_cols == cols {
            return;
        }
        let failed = "resize-reassert-failed";
        if pty.resize(jiggle_cols, rows).is_err() {
            self.trace_failed_resize(session_id, failed, "jiggle", Some(trigger));
            return;
        }
        if pty.resize(cols, rows).is_err() {
            self.trace_failed_resize(session_id, failed, "restore", Some(trigger));
            return;
        }
        let detail = json!({
            "trigger": trigger.as_str(), "cols": cols, "rows": rows, "jiggleCols": jiggle_cols,
        });
        self.trace(session_id, "resize-reassert", detail);
    }

    /// `resetTerminal(sessionId)`: puts a garbled terminal right, and has a program that has the whole screen
    /// draw it again.
    pub fn reset_terminal(&self, session_id: &str) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let pty = session.pty.borrow().clone();
        let keep_input_modes = pty.is_some()
            && session.status.get() != SessionStatus::Exited
            && session.agent.is_some();
        self.post(HostCommand::ResetTerminalModes {
            session_id: session_id.to_owned(),
            keep_input_modes,
        });
        let is_in_alt_screen = self.in_alt_screen.borrow().get(session_id) == Some(&true);
        let Some(pty) =
            pty.filter(|_| session.status.get() == SessionStatus::Running && is_in_alt_screen)
        else {
            return;
        };
        if self.repaint_restores.borrow().contains_key(session_id) {
            return;
        }
        let rows = pty.rows();
        let jiggle_rows = rows.saturating_sub(1).max(2);
        if jiggle_rows == rows {
            return;
        }
        let failed = "terminal-repaint-failed";
        self.post(HostCommand::MarkResized {
            session_id: session_id.to_owned(),
        });
        if pty.resize(pty.columns(), jiggle_rows).is_err() {
            self.trace_failed_resize(session_id, failed, "jiggle", None);
            return;
        }
        let id = session_id.to_owned();
        let timer = self.after(TERMINAL_REPAINT_LEG_GAP, move |manager| {
            manager.repaint_restores.borrow_mut().shift_remove(&id);
            let current = manager.registry.get(&id);
            let is_there = current.is_some_and(|current| {
                current.status.get() == SessionStatus::Running
                    && is_same_pty(current.pty.borrow().as_ref(), &pty)
            });
            if !is_there {
                return;
            }
            manager.post(HostCommand::MarkResized {
                session_id: id.clone(),
            });
            if pty.resize(pty.columns(), rows).is_err() {
                manager.trace_failed_resize(&id, failed, "restore", None);
                return;
            }
            let detail = json!({ "cols": pty.columns(), "rows": rows, "jiggleRows": jiggle_rows });
            manager.trace(&id, "terminal-repaint", detail);
        });
        self.repaint_restores
            .borrow_mut()
            .insert(session_id.to_owned(), RepaintRestore { timer, rows });
    }

    pub(super) fn cancel_repaint_restore(&self, session_id: &str) {
        let restore = self.repaint_restores.borrow_mut().shift_remove(session_id);
        if let Some(restore) = restore {
            self.parts.main.timers.clear(restore.timer);
        }
    }

    /// `setFocusedSessions(sessionIds, rendererId)`: the terminals a window shows and reads.
    pub fn set_focused_sessions(&self, session_ids: &[String], renderer_id: u64) {
        let before = self.focused.union.borrow().clone();
        let mut affected = self.focused.set(renderer_id, session_ids);
        self.trace_focus_changes(&before);
        self.post(HostCommand::SetRendererFocus {
            renderer_id,
            session_ids: session_ids.to_vec(),
        });
        affected.extend(session_ids.iter().cloned());
        self.post(HostCommand::ReleaseBackpressure {
            session_ids: affected.iter().cloned().collect(),
        });
        for session_id in &affected {
            self.reconsider_resting_grid(session_id);
        }
    }

    /// `setMountedSessions(sessionIds, rendererId)`: the terminals a window has, shown or not.
    pub fn set_mounted_sessions(&self, session_ids: &[String], renderer_id: u64) {
        let mut affected = self.mounted.set(renderer_id, session_ids);
        affected.extend(session_ids.iter().cloned());
        for session_id in &affected {
            self.reconsider_resting_grid(session_id);
        }
    }

    #[must_use]
    pub fn mounted_sessions(&self) -> IndexSet<String> {
        self.mounted.union.borrow().clone()
    }

    #[must_use]
    pub fn focused_sessions(&self) -> IndexSet<String> {
        self.focused.union.borrow().clone()
    }

    /// `clearFocusedSessionsFor(rendererId)`: the window is gone.
    pub fn clear_focused_sessions_for(&self, renderer_id: u64) {
        let mounted = self.mounted.remove(renderer_id).unwrap_or_default();
        let before = self.focused.union.borrow().clone();
        let Some(focused) = self.focused.remove(renderer_id) else {
            for session_id in &mounted {
                self.reconsider_resting_grid(session_id);
            }
            return;
        };
        self.trace_focus_changes(&before);
        self.post(HostCommand::SetRendererFocus {
            renderer_id,
            session_ids: Vec::new(),
        });
        for session_id in focused.union(&mounted) {
            self.reconsider_resting_grid(session_id);
        }
        let mut orphaned: Vec<String> = focused.into_iter().collect();
        orphaned.retain(|session_id| !self.focused.has(session_id));
        if !orphaned.is_empty() {
            self.post(HostCommand::ReleaseBackpressure {
                session_ids: orphaned,
            });
        }
    }

    fn trace_focus_changes(&self, before: &IndexSet<String>) {
        let after = self.focused.union.borrow().clone();
        let detail = json!({ "renderers": self.focused.by_renderer.borrow().len() });
        for session_id in after.difference(before) {
            self.trace(session_id, "focus-union-gained", detail.clone());
        }
        for session_id in before.difference(&after) {
            self.trace(session_id, "focus-union-lost", detail.clone());
        }
    }

    /// The window has a connection of its own to the terminals. The window makes it with the host itself.
    pub fn note_renderer_connected(&self, renderer_id: u64) {
        self.connected_renderers.borrow_mut().insert(renderer_id);
    }

    /// `detachRendererPort(rendererId)`
    pub fn detach_renderer(&self, renderer_id: u64) {
        let was_connected = self
            .connected_renderers
            .borrow_mut()
            .shift_remove(&renderer_id);
        if was_connected {
            self.post(HostCommand::ForgetRenderer { renderer_id });
        }
    }

    pub(super) fn is_held(&self, session_id: &str) -> bool {
        self.focused.has(session_id) || self.mounted.has(session_id)
    }

    pub(super) fn reconsider_resting_grid(&self, session_id: &str) {
        if self.is_held(session_id) {
            self.cancel_resting_grid(session_id);
            return;
        }
        if self.resting_grid_timers.borrow().contains_key(session_id) {
            return;
        }
        let id = session_id.to_owned();
        let timer = self.after(self.parts.resting_grid_delay, move |manager| {
            manager.resting_grid_timers.borrow_mut().shift_remove(&id);
            let options = ParkOptions {
                only_for_subscriber: true,
                ..ParkOptions::default()
            };
            manager.park_resting_grid(&id, options);
        });
        self.resting_grid_timers
            .borrow_mut()
            .insert(session_id.to_owned(), timer);
    }

    pub(super) fn cancel_resting_grid(&self, session_id: &str) {
        let timer = self
            .resting_grid_timers
            .borrow_mut()
            .shift_remove(session_id);
        if let Some(timer) = timer {
            self.parts.main.timers.clear(timer);
        }
    }

    fn park_resting_grid(&self, session_id: &str, options: ParkOptions) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let pty = session.pty.borrow().clone();
        let wanted_status = if pty.is_some() {
            SessionStatus::Running
        } else {
            SessionStatus::Queued
        };
        if session.status.get() != wanted_status {
            return;
        }
        if self.is_held(session_id) {
            let is_too_low = pty
                .as_ref()
                .is_some_and(|pty| pty.rows() < MOBILE_USABLE_MIN_ROWS);
            let may_park =
                options.for_subscribing_phone && (is_too_low || !self.mounted.has(session_id));
            if !may_park {
                return;
            }
        }
        let mobile = self.mobile.borrow().clone();
        let Some(mobile) = mobile.filter(|mobile| !mobile.is_size_held(session_id)) else {
            return;
        };
        if options.only_for_subscriber && !mobile.has_stream_subscriber(session_id) {
            return;
        }
        if pty.is_some_and(|pty| pty.columns() == RESTING_COLS && pty.rows() == RESTING_ROWS) {
            return;
        }
        self.resize(
            session_id,
            f64::from(RESTING_COLS),
            f64::from(RESTING_ROWS),
            PtyResizeOrigin::Park,
        );
    }

    /// `parkRestingGridForMobileSubscriber(sessionId)`: a phone opened the terminal.
    pub fn park_resting_grid_for_phone(&self, session_id: &str) {
        self.cancel_resting_grid(session_id);
        let options = ParkOptions {
            for_subscribing_phone: true,
            ..ParkOptions::default()
        };
        self.park_resting_grid(session_id, options);
    }

    /// `reconsiderRestingGridAfterMobileRelease(sessionId)`
    pub fn reconsider_grid_after_phone(&self, session_id: &str) {
        self.reconsider_resting_grid(session_id);
    }
}
