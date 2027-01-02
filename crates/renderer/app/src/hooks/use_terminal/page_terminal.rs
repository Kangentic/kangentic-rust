//! What a pane asks of the terminal on the page. The real one is in [`super::web`].

use std::rc::Rc;

use crate::hooks::use_terminal::incoming_write_queue::OutputTerminal;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{TerminalColorOverrides, TerminalCursorStyle};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::page::Rect;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::ScrollRegion;
use kangentic_ui_utils_text::terminal::fit_addon::FitMeasurements;
use kangentic_ui_utils_text::terminal::terminal_clipboard::ClipboardTerminal;
use kangentic_ui_utils_text::terminal::terminal_find::TerminalSearch;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAddon;

use super::pty_echo::TerminalGrid;
use super::theme::{TerminalTheme, build_terminal_theme};

/// How a terminal looks, and how much it keeps.
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalLook {
    pub font_family: String,
    pub font_size: f64,
    pub line_height: f64,
    pub cursor_style: TerminalCursorStyle,
    /// In lines.
    pub scrollback: usize,
    pub colors: Option<TerminalColorOverrides>,
}

impl TerminalLook {
    #[must_use]
    pub fn theme(&self) -> TerminalTheme<&str> {
        build_terminal_theme(self.colors.as_ref())
    }
}

/// Where a terminal is in the buffer it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferPlace {
    /// Whether a program fills the screen.
    pub is_alternate: bool,
    /// The first line of the screen, counted from the oldest line kept.
    pub base_y: usize,
    /// The first line in view.
    pub viewport_y: usize,
    /// The cursor's line on the screen.
    pub cursor_y: usize,
}

/// So many lines before the oldest one the rest is asked for, so that it is there when the user gets to it.
const LINES_AHEAD: usize = 200;

impl BufferPlace {
    #[must_use]
    pub const fn lines_above_end(self) -> usize {
        self.base_y.saturating_sub(self.viewport_y)
    }

    /// Whether the user has scrolled up, and nearly to the oldest line.
    #[must_use]
    pub const fn is_near_oldest(self) -> bool {
        !self.is_at_bottom() && self.viewport_y < LINES_AHEAD
    }

    #[must_use]
    pub const fn is_at_bottom(self) -> bool {
        self.viewport_y >= self.base_y
    }
}

/// The terminal of a pane, as long as the pane is there. A call after [`Self::close`] does nothing.
pub trait PageTerminal: OutputTerminal + ClipboardTerminal {
    fn grid(&self) -> TerminalGrid;
    /// Tells the pane, when the size is another one, before it returns.
    fn resize(&self, grid: TerminalGrid);
    /// Empties it and puts it back to the start.
    fn reset(&self);
    fn font_size(&self) -> f64;
    fn set_font_size(&self, size: f64);
    /// Takes a whole look. The colors a program set go, also when they are the same as before.
    fn set_look(&self, look: &TerminalLook);
    /// Keeps this many lines, and drops the others at once.
    fn set_scrollback(&self, lines: usize);
    /// The terminal and its pane, measured now.
    fn measure(&self) -> FitMeasurements;
    fn place(&self) -> BufferPlace;
    fn scroll_to_bottom(&self);
    fn scroll_to_line(&self, line: usize);
    /// The lines in view.
    fn viewport_lines(&self) -> Vec<String>;
    /// The lines the program scrolls. Only the trace reads it.
    fn scroll_region(&self) -> ScrollRegion;
    fn focus(&self);
    fn select_all(&self);
    fn clear_selection(&self);
    /// `None` for a terminal that is in no page.
    fn element(&self) -> Option<web_sys::HtmlElement>;
    /// Whether what has the focus is in the terminal.
    fn has_focus(&self) -> bool;
    /// Whether the focus is in a field of the pane around it, which is that of its find bar.
    fn is_find_field_focused(&self) -> bool;
    /// Whether the pointer is over the pane.
    fn is_pointer_over(&self) -> bool;
    /// Where the pane is in the window.
    fn pane_rect(&self) -> Rect;
    /// Whether the user can see it: the page shows, it has a width, and nothing around it is hidden.
    fn is_shown(&self) -> bool;
    /// Whether a layout change is landing around it.
    fn is_landing(&self) -> bool;
    /// Tells such a change that the terminal was fitted.
    fn note_fit(&self);
    /// Loads a font, which CSS writes as `14px Consolas`. One that cannot be loaded is no failure.
    fn load_font(&self, font: &str) -> LocalBoxFuture<'static, ()>;
    /// Starts a new search in it.
    fn new_search(&self) -> Box<dyn TerminalSearch>;
    /// The `--kng-warning` of the page.
    fn warning_color(&self) -> String;
    /// Draws with the graphics card. `on_lost` runs when it is taken away. `None` when there is none.
    fn draw_with_webgl(&self, on_lost: Box<dyn Fn()>) -> Option<Rc<dyn WebglAddon>>;
    /// Puts it on the page's lists of terminals until what comes back is dropped.
    fn register(&self, session_id: Option<&str>) -> Registration;
    /// Takes it off the page.
    fn close(&self);

    /// Whether what reaches past the terminal's own element is cut off.
    fn set_clipped(&self, is_clipped: bool);
    /// Whether its cells are see-through, all of them.
    fn set_screen_hidden(&self, is_hidden: bool);
    fn is_screen_hidden(&self) -> bool;
    /// Moves its cells, as CSS writes it. Empty for no move.
    fn set_screen_transform(&self, transform: &str);
    /// Marks the pane while the terminal waits for a frame of a new size: `data-terminal-frame-hold`.
    fn mark_frame_hold(&self, is_held: bool);
    /// Lets its cells come up from nothing in this many milliseconds, unless the user wants no motion.
    fn fade_in(&self, milliseconds: f64);
}
