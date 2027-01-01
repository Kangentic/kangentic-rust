//! The size of a pane's terminal: the one that fits the pane, or one that the main process holds.
//!
//! The main process can keep a program at a size of its own, for a phone that looks at it. The pane then shows
//! that size with smaller letters, and asks at every change of its own for the size that would fit.

use std::cell::Cell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{Number, SessionResizeResult};
use kangentic_ui_stores_board::Running;
use kangentic_ui_utils_text::terminal::fit_addon::{
    CONFORM_FONT_STEP_PX, CONFORM_MIN_FONT_PX, CellSize, FitBailReason, TerminalDimensions,
};
use kangentic_window_api::messages::sessions::Resize;
use serde_json::{Value, json};

use super::TerminalPane;
use super::page_terminal::PageTerminal;
use super::pty_echo::TerminalGrid;

/// How many smaller sizes are tried for a held grid, and how many larger ones.
const CONFORM_MAX_STEPS: u32 = 12;
const CONFORM_MAX_STEP_UPS: u32 = 16;
/// The letters of a held grid are never larger than this times the user's own.
const CONFORM_MAX_SCALE: f64 = 1.0;

/// The size a fit gave, or why it gave none.
pub(super) type FitOutcome = Result<TerminalGrid, FitBailReason>;

/// What a session printed before, once it comes.
pub(super) type Scrollback = LocalBoxFuture<'static, Result<String, CaughtError>>;

/// What a pane knows of its terminal's size.
#[derive(Default)]
pub(super) struct GridState {
    /// The size the main process holds.
    held: Cell<Option<TerminalGrid>>,
    /// The size of the letters it is shown with, and their cell.
    pub(super) conformed_font: Cell<Option<f64>>,
    conformed_cell: Cell<Option<CellSize>>,
    /// The cell at the user's own size of letters.
    natural_cell: Cell<Option<CellSize>>,
    /// How many sizes were asked for. Only the answer to the last one changes the terminal.
    requests: Cell<u32>,
}

impl GridState {
    pub(super) fn forget(&self) {
        self.held.set(None);
        self.conformed_font.set(None);
        self.conformed_cell.set(None);
        self.natural_cell.set(None);
    }
}

impl From<TerminalDimensions> for TerminalGrid {
    fn from(size: TerminalDimensions) -> Self {
        Self {
            cols: size.cols,
            rows: size.rows,
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the size of a terminal is a small whole number"
)]
pub(super) fn grid_of(cols: Number, rows: Number) -> TerminalGrid {
    TerminalGrid {
        cols: cols.get() as u32,
        rows: rows.get() as u32,
    }
}

#[expect(clippy::float_cmp, reason = "a size of letters is kept as it was set")]
pub(super) fn is_same_size(first: f64, second: f64) -> bool {
    first == second
}

/// Fits the terminal to its pane.
pub(super) fn fit(terminal: &dyn PageTerminal) -> FitOutcome {
    let grid = terminal.measure().describe_proposed_dimensions()?.into();
    terminal.resize(grid);
    Ok(grid)
}

fn proposed(terminal: &dyn PageTerminal) -> Option<TerminalGrid> {
    let size = terminal.measure().describe_proposed_dimensions();
    size.ok().map(TerminalGrid::from)
}

fn set_font_size(terminal: &dyn PageTerminal, size: f64) {
    if !is_same_size(terminal.font_size(), size) {
        terminal.set_font_size(size);
    }
}

/// Finds the largest letters that show `grid` in the pane, and leaves the terminal at them. Fails with the
/// reason, at some size on the way.
fn find_font_for(
    terminal: &dyn PageTerminal,
    grid: TerminalGrid,
    first_try: f64,
    ceiling: f64,
) -> Result<f64, &'static str> {
    let fits = || {
        proposed(terminal).map(|proposed| proposed.cols >= grid.cols && proposed.rows >= grid.rows)
    };
    let mut size = first_try.min(ceiling);
    for attempt in 0..CONFORM_MAX_STEPS {
        set_font_size(terminal, size);
        match fits() {
            None => return Err("unmeasurable"),
            Some(true) if attempt > 0 => return Ok(size),
            // A measured cell is rounded, so larger letters than the first try may do as well.
            Some(true) => {
                for _ in 0..CONFORM_MAX_STEP_UPS {
                    let larger = size + CONFORM_FONT_STEP_PX;
                    if larger > ceiling {
                        break;
                    }
                    terminal.set_font_size(larger);
                    if fits() != Some(true) {
                        break;
                    }
                    size = larger;
                }
                set_font_size(terminal, size);
                return Ok(size);
            }
            Some(false) => {}
        }
        size -= CONFORM_FONT_STEP_PX;
        if size < CONFORM_MIN_FONT_PX {
            return Err("floor");
        }
    }
    Err("steps")
}

impl TerminalPane {
    fn set_applied_font_size(&self, size: f64) {
        if let Some(font) = &mut *self.applied_font.borrow_mut() {
            font.size = size;
        }
    }

    /// Shows a size that the main process holds. False when the pane is too small for it.
    fn conform_to_held_grid(&self, grid: TerminalGrid, origin: &str) -> bool {
        let Some(terminal) = self.terminal() else {
            return false;
        };
        let TerminalGrid { cols, rows } = grid;
        let measured = terminal.measure();
        let Some(first_try) = measured.propose_font_size_for_grid(cols, rows, terminal.font_size())
        else {
            self.trace(
                "conform-declined",
                || json!({ "cols": cols, "rows": rows, "origin": origin }),
            );
            return false;
        };
        let configured = self.configured_font_size();
        let size = match find_font_for(&*terminal, grid, first_try, configured * CONFORM_MAX_SCALE)
        {
            Ok(size) => size,
            Err(reason) => {
                terminal.set_font_size(self.grid.conformed_font.get().unwrap_or(configured));
                self.trace(
                    "conform-declined",
                    || json!({ "cols": cols, "rows": rows, "origin": origin, "reason": reason }),
                );
                return false;
            }
        };
        self.grid.held.set(Some(grid));
        self.grid.conformed_font.set(Some(size));
        self.grid
            .conformed_cell
            .set(terminal.measure().measure_cell());
        terminal.resize(grid);
        self.set_applied_font_size(size);
        self.trace(
            "conform",
            || json!({ "cols": cols, "rows": rows, "fontSize": Number::new(size), "origin": origin }),
        );
        true
    }

    /// Goes back to the user's own letters. The size stays what it is until the next fit.
    pub(super) fn release_held_grid(&self, origin: &str) {
        if self.grid.held.take().is_none() {
            return;
        }
        self.grid.conformed_font.set(None);
        self.grid.conformed_cell.set(None);
        let configured = self.configured_font_size();
        if let Some(terminal) = self.terminal()
            && !is_same_size(terminal.font_size(), configured)
        {
            terminal.set_font_size(configured);
            self.set_applied_font_size(configured);
        }
        self.trace("unhold", || json!({ "origin": origin }));
    }

    /// Asks the main process to give the program this size. What it says to that is done here, whether or not
    /// anyone waits.
    pub(super) fn request_grid(
        self: &Rc<Self>,
        session_id: &str,
        grid: TerminalGrid,
        origin: &str,
    ) -> Running<Result<SessionResizeResult, CaughtError>> {
        self.ask_for_grid(session_id, grid, origin, |size| {
            Box::pin(self.frame.ask(size))
        })
    }

    /// The same, and asks for what the session printed before at once. `None` when that has to be asked afterwards.
    pub(super) fn request_grid_and_scrollback(
        self: &Rc<Self>,
        session_id: &str,
        grid: TerminalGrid,
        origin: &str,
    ) -> (
        Running<Result<SessionResizeResult, CaughtError>>,
        Option<Scrollback>,
    ) {
        let mut scrollback = None;
        let asked = self.ask_for_grid(session_id, grid, origin, |size| {
            match self.page.line.resize_and_get_scrollback(&size) {
                Some(both) => {
                    scrollback = Some(both.scrollback);
                    both.resized
                }
                None => Box::pin(self.frame.ask(size)),
            }
        });
        (asked, scrollback)
    }

    fn ask_for_grid(
        self: &Rc<Self>,
        session_id: &str,
        grid: TerminalGrid,
        origin: &str,
        ask: impl FnOnce(Resize) -> LocalBoxFuture<'static, Result<SessionResizeResult, CaughtError>>,
    ) -> Running<Result<SessionResizeResult, CaughtError>> {
        let TerminalGrid { cols, rows } = grid;
        self.page.trace.trace_with(
            Some(session_id),
            "resize-request",
            || json!({ "cols": cols, "rows": rows, "origin": origin }),
        );
        let request = self.grid.requests.get() + 1;
        self.grid.requests.set(request);
        if let Some(wait) = self.repaint_wait() {
            wait.note_pty_resize();
        }
        let asked = ask(Resize {
            session_id: session_id.to_owned(),
            cols: cols.into(),
            rows: rows.into(),
        });
        let (pane, session_id, origin) =
            (Rc::clone(self), session_id.to_owned(), origin.to_owned());
        self.start(async move {
            let answer = asked.await?;
            pane.grid_answered(&session_id, grid, request, &origin, &answer);
            Ok(answer)
        })
    }

    /// The same when nobody waits for the answer. The original leaves a failure to the page, which reports it.
    pub(super) fn send_grid(self: &Rc<Self>, session_id: &str, grid: TerminalGrid, origin: &str) {
        let asked = self.request_grid(session_id, grid, origin);
        let host = Rc::clone(&self.frame.host);
        drop(self.start(async move {
            if let Err(error) = asked.await {
                host.leave_unhandled(&error);
            }
        }));
    }

    fn grid_answered(
        &self,
        session_id: &str,
        asked: TerminalGrid,
        request: u32,
        origin: &str,
        answer: &SessionResizeResult,
    ) {
        if self.session_id().as_deref() != Some(session_id) {
            return;
        }
        let Some(terminal) = self.terminal() else {
            return;
        };
        let is_refused = answer.refused == Some(true);
        if is_refused || answer.held.is_some() {
            // No frame of the size that was asked for comes.
            if let Some(wait) = self.repaint_wait() {
                wait.release();
            }
        }
        if request != self.grid.requests.get() {
            return;
        }
        let held = self.grid.held.get();
        if let Some(hold) = &answer.held {
            let hold = grid_of(hold.cols, hold.rows);
            if held != Some(hold) && !self.conform_to_held_grid(hold, origin) {
                self.release_held_grid(origin);
            }
            return;
        }
        if is_refused || held.is_none_or(|held| held == asked) {
            return;
        }
        self.release_held_grid(origin);
        let was_at_bottom = self.is_at_bottom.get();
        if fit(&*terminal).is_ok() {
            self.grid
                .natural_cell
                .set(terminal.measure().measure_cell());
            if was_at_bottom {
                terminal.scroll_to_bottom();
            }
        }
    }

    /// Fits the terminal to its pane, or a held size to it. `should_probe` also asks the main process for the
    /// size that would fit, in case it holds the other one no longer.
    pub(super) fn fit_terminal(self: &Rc<Self>, origin: &str, should_probe: bool) -> FitOutcome {
        let Some(terminal) = self.terminal() else {
            return Err(FitBailReason::NoElement);
        };
        let Some(held) = self.grid.held.get() else {
            if origin == "fit" {
                terminal.note_fit();
                if (self.is_frame_held() || terminal.is_landing())
                    && self.can_hold_frame(&*terminal)
                {
                    let proposed = proposed(&*terminal);
                    let aimed = self.held_frame_target().unwrap_or_else(|| terminal.grid());
                    if let Some(proposed) = proposed.filter(|proposed| *proposed != aimed) {
                        self.hold_frame(&*terminal, proposed);
                    }
                    if self.is_frame_held() {
                        return Ok(terminal.grid());
                    }
                }
            }
            self.drop_frame_hold(origin);
            let outcome = fit(&*terminal);
            if outcome.is_ok() && is_same_size(terminal.font_size(), self.configured_font_size()) {
                self.grid
                    .natural_cell
                    .set(terminal.measure().measure_cell());
            }
            return outcome;
        };
        self.drop_frame_hold("held");
        if should_probe
            && let Some(session_id) = self.session_id()
            && let Some(cell) = self.grid.natural_cell.get()
            && let Some(natural) = terminal.measure().propose_dimensions_for_cell(cell)
        {
            self.send_grid(&session_id, natural.into(), &format!("{origin}-probe"));
        }
        if self.conform_to_held_grid(held, origin) {
            return Ok(held);
        }
        self.release_held_grid(origin);
        fit(&*terminal)
    }

    /// Keeps the cell of the user's own letters, unless the terminal cannot be measured now.
    pub(super) fn keep_natural_cell(&self, terminal: &dyn PageTerminal) {
        if !is_same_size(terminal.font_size(), self.configured_font_size()) {
            return;
        }
        if let Some(cell) = terminal.measure().measure_cell() {
            self.grid.natural_cell.set(Some(cell));
        }
    }

    /// The terminal's first size.
    pub(super) fn first_fit(&self, terminal: &dyn PageTerminal) -> (FitOutcome, f64) {
        let started_at = self.frame.timers.now();
        let outcome = fit(terminal);
        let took = self.frame.timers.now() - started_at;
        if outcome.is_ok() {
            self.grid
                .natural_cell
                .set(terminal.measure().measure_cell());
        }
        (outcome, took)
    }

    /// The terminal draws with or without the graphics card now, and its cells have another width.
    pub(super) fn renderer_changed(self: &Rc<Self>) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        if self.grid.held.get().is_none() {
            self.keep_natural_cell(&*terminal);
            return;
        }
        // The user's own letters are not on screen, so their cell can only be worked out.
        let before = self.grid.conformed_cell.get();
        let after = terminal.measure().measure_cell();
        let natural = self.grid.natural_cell.get();
        if let (Some(before), Some(after), Some(natural)) = (before, after, natural)
            && before.width > 0.0
            && before.height > 0.0
        {
            self.grid.natural_cell.set(Some(CellSize {
                width: natural.width * (after.width / before.width),
                height: natural.height * (after.height / before.height),
            }));
        }
        // Whether it fits is nothing to act on here, as in the original.
        let _ = self.fit_terminal("renderer-change", false);
    }

    /// What the trace says of a fit.
    pub(super) fn describe_fit(
        &self,
        phase: &str,
        cols_before: Option<u32>,
        outcome: &FitOutcome,
    ) -> Value {
        let terminal = self.terminal();
        let grid = terminal.as_ref().map(|terminal| terminal.grid());
        let cols = grid.map(|grid| grid.cols);
        let viewport = terminal
            .as_ref()
            .and_then(|terminal| terminal.measure().viewport);
        json!({
            "phase": phase,
            "colsBefore": cols_before,
            "cols": cols,
            "rows": grid.map(|grid| grid.rows),
            "changed": cols_before != cols,
            "applied": outcome.is_ok(),
            "bailReason": outcome.err(),
            "altScreen": terminal.as_ref().is_some_and(|terminal| terminal.place().is_alternate),
            "hostWidth": terminal.as_ref().map(|terminal| Number::new(terminal.pane_rect().width)),
            "viewportClientWidth": viewport.map(|viewport| Number::new(viewport.client_width)),
        })
    }
}
