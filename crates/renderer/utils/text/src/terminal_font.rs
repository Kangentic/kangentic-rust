//! The font a terminal runs at, and when a change of it is applied.

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use futures_util::FutureExt;
use kangentic_shared_domain::terminal::native_terminal_defaults;
use kangentic_ui_utils_board::page::Spawn;
use serde::{Deserialize, Serialize};

/// The font sizes the Settings field accepts. No terminal ever runs at a smaller one, whatever the config
/// says, because a cell that is no pixel wide cannot be drawn.
pub const TERMINAL_FONT_SIZE_MIN: f64 = 8.0;
pub const TERMINAL_FONT_SIZE_MAX: f64 = 32.0;

/// The size a terminal runs at. One above the field's largest is kept.
#[must_use]
pub fn resolve_terminal_font_size(configured: Option<f64>, platform: &str) -> f64 {
    match configured {
        Some(size) if size.is_finite() && size > 0.0 => size.max(TERMINAL_FONT_SIZE_MIN),
        _ => native_terminal_defaults(platform).font_size.get(),
    }
}

/// The line height of a terminal whose config names none.
pub const TERMINAL_LINE_HEIGHT_DEFAULT: f64 = 1.0;

/// The line height a terminal runs at. The rows of one below 1 would overlap.
#[must_use]
pub fn resolve_terminal_line_height(configured: Option<f64>) -> f64 {
    configured
        .filter(|height| height.is_finite() && *height >= 1.0)
        .unwrap_or(TERMINAL_LINE_HEIGHT_DEFAULT)
}

/// The font a terminal applied last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppliedTerminalFont {
    pub family: String,
    pub size: f64,
}

/// Whether a font differs from the one a terminal applied last. For one that applied none it does.
#[must_use]
pub fn terminal_font_moved(
    previous: Option<&AppliedTerminalFont>,
    family: &str,
    size: f64,
) -> bool {
    #[expect(clippy::float_cmp, reason = "a size is applied as it was chosen")]
    let is_same = previous.is_some_and(|font| font.family == family && font.size == size);
    !is_same
}

/// A font change that is not applied yet.
#[derive(Clone)]
pub struct PendingFontApply(Rc<Cell<bool>>);

impl PendingFontApply {
    /// Drops the change: a newer one came, or the terminal goes.
    pub fn cancel(&self) {
        self.0.set(true);
    }
}

/// Runs `apply` once: at once, or after `load` when the font has to be loaded first. A font that does not load
/// is applied as well, so the terminal never keeps the old one.
pub fn schedule_font_apply<Load: Future + 'static>(
    needs_load: bool,
    load: impl FnOnce() -> Load,
    apply: impl FnOnce() + 'static,
    spawn: &dyn Spawn,
) -> PendingFontApply {
    let cancelled = Rc::new(Cell::new(false));
    if needs_load {
        let (load, cancelled) = (load(), Rc::clone(&cancelled));
        let work = async move {
            load.await;
            if !cancelled.get() {
                apply();
            }
        };
        spawn.spawn(work.boxed_local());
    } else {
        apply();
    }
    PendingFontApply(cancelled)
}
