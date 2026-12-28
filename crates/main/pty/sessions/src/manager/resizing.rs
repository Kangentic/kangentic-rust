//! `resize`: which of the sizes that windows, phones and the app ask for a terminal gets.

use kangentic_pty_host::protocol::HostCommand;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_shared_types::{
    Number, PtyResizeOrigin, SessionResizeResult, SessionResizeResultHeld, SessionStatus,
};
use serde_json::json;

use super::SessionManager;
use super::grids::{DEFAULT_PTY_GRID, MOBILE_USABLE_MIN_ROWS};
use crate::events::ManagerEvent;

const fn answer(cols_changed: bool) -> SessionResizeResult {
    SessionResizeResult {
        cols_changed,
        refused: None,
        held: None,
    }
}

/// `Math.max(least, Math.floor(side))` of a finite number.
fn clamped(side: f64, least: u32) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cast of a float stops at the ends of the range, and the least side is above zero"
    )]
    let whole = side.floor() as u32;
    whole.max(least)
}

impl SessionManager {
    /// `resize(sessionId, cols, rows, origin)`
    pub fn resize(
        &self,
        session_id: &str,
        cols: f64,
        rows: f64,
        origin: PtyResizeOrigin,
    ) -> SessionResizeResult {
        let from = origin.as_str();
        if !cols.is_finite() || !rows.is_finite() {
            let detail = json!({ "origin": from, "cols": cols, "rows": rows });
            self.trace(session_id, "resize-invalid", detail);
            return answer(false);
        }
        let grid = Grid {
            cols: clamped(cols, 2),
            rows: clamped(rows, 1),
        };
        let is_desktop = origin == PtyResizeOrigin::Desktop;
        // A desktop pane too low for the phone that shows the same terminal.
        let is_too_low_for_phone = || {
            is_desktop
                && grid.rows < MOBILE_USABLE_MIN_ROWS
                && self.has_stream_subscriber(session_id)
        };
        let session = self.registry.get(session_id);
        let status = session.as_ref().map(|session| session.status.get());
        if matches!(
            status,
            Some(SessionStatus::Queued | SessionStatus::Suspended)
        ) {
            let stashed = origin != PtyResizeOrigin::Mobile && !is_too_low_for_phone();
            if stashed {
                self.pending_resizes
                    .borrow_mut()
                    .insert(session_id.to_owned(), grid);
            }
            if is_desktop {
                self.note_desktop_grid(session_id, grid);
            }
            let detail = json!({
                "origin": from, "cols": grid.cols, "rows": grid.rows, "status": status, "stashed": stashed,
            });
            self.trace(session_id, "resize-stash", detail);
            return answer(false);
        }
        let running = session.and_then(|session| {
            let pty = session.pty.borrow().clone()?;
            Some((session, pty))
        });
        let Some((session, pty)) = running else {
            let status = status.map_or("unknown", |status| status.as_str());
            let detail = json!({
                "origin": from, "cols": grid.cols, "rows": grid.rows, "status": status,
            });
            self.trace(session_id, "resize-ignored", detail);
            return answer(false);
        };
        self.cancel_resting_grid(session_id);
        let current = Grid {
            cols: pty.columns(),
            rows: pty.rows(),
        };
        if is_desktop {
            self.note_desktop_grid(session_id, grid);
        } else if !self.last_desktop_grids.borrow().contains_key(session_id) {
            self.note_desktop_grid(session_id, current);
        }
        if is_too_low_for_phone() {
            self.reconsider_resting_grid(session_id);
            let detail = json!({
                "origin": from, "cols": grid.cols, "rows": grid.rows,
                "ptyCols": current.cols, "ptyRows": current.rows, "reason": "sub-floor-mobile-hold",
            });
            self.trace(session_id, "resize-refused", detail);
            return SessionResizeResult {
                cols_changed: false,
                refused: Some(true),
                held: Some(SessionResizeResultHeld {
                    cols: Number::from(current.cols),
                    rows: Number::from(current.rows),
                }),
            };
        }
        let mut cols_changed = false;
        if let Some(buffer_cols) = self.buffer_cols.borrow_mut().get_mut(session_id) {
            cols_changed = *buffer_cols != grid.cols;
            *buffer_cols = grid.cols;
        }
        self.cancel_repaint_restore(session_id);
        self.post(HostCommand::ResizeBuffer {
            session_id: session_id.to_owned(),
            cols: grid.cols,
            rows: grid.rows,
        });
        if grid == current {
            let detail = json!({ "origin": from, "cols": grid.cols, "rows": grid.rows });
            self.trace(session_id, "resize-noop", detail);
            return answer(cols_changed);
        }
        if let Err(error) = pty.resize(grid.cols, grid.rows) {
            let detail = json!({
                "origin": from, "cols": grid.cols, "rows": grid.rows, "message": format!("Error: {error}"),
            });
            self.trace(session_id, "resize-failed", detail);
            return answer(cols_changed);
        }
        if origin != PtyResizeOrigin::Mobile {
            session.last_pty_grid.set(Some(grid));
        }
        let is_before_ready = !self.has_alt_screen(session_id);
        if is_before_ready {
            session.resize_applied_before_tui_ready.set(true);
        }
        let detail = json!({
            "origin": from, "cols": grid.cols, "rows": grid.rows, "preTuiReady": is_before_ready,
        });
        self.trace(session_id, "resize-applied", detail);
        self.post(HostCommand::MarkResized {
            session_id: session_id.to_owned(),
        });
        self.emit(&ManagerEvent::PtyResize {
            session_id: session_id.to_owned(),
            grid,
            origin,
        });
        answer(cols_changed)
    }

    fn note_desktop_grid(&self, session_id: &str, grid: Grid) {
        self.last_desktop_grids
            .borrow_mut()
            .insert(session_id.to_owned(), grid);
    }

    pub(super) fn forget_grid(&self, session_id: &str) {
        self.pending_resizes.borrow_mut().remove(session_id);
        self.last_desktop_grids.borrow_mut().remove(session_id);
        self.cancel_resting_grid(session_id);
    }

    /// `getDimensions(sessionId)`
    #[must_use]
    pub fn dimensions(&self, session_id: &str) -> Option<Grid> {
        let session = self.registry.get(session_id)?;
        if let Some(pty) = &*session.pty.borrow() {
            // Between the two resizes of a repaint, the size is the one it goes back to.
            let restores = self.repaint_restores.borrow();
            let rows = restores.get(session_id).map(|restore| restore.rows);
            return Some(Grid {
                cols: pty.columns(),
                rows: rows.unwrap_or_else(|| pty.rows()),
            });
        }
        let pending = self.pending_resizes.borrow().get(session_id).copied();
        Some(pending.unwrap_or(DEFAULT_PTY_GRID))
    }

    /// `getLastDesktopDimensions(sessionId)`
    #[must_use]
    pub fn last_desktop_grid(&self, session_id: &str) -> Option<Grid> {
        self.last_desktop_grids.borrow().get(session_id).copied()
    }
}
