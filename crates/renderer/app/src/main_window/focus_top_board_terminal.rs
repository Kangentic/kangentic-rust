//! Finds the terminal that gets the keyboard back when what covered the board closes.

use kangentic_ui_utils_board::page::{Element, Page};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::{
    focus_is_in_typing_surface, is_arriving_terminal_visible,
};

/// A window over the board.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardWindow<'a> {
    pub id: &'a str,
    pub z_index: f64,
    /// Mounted but hidden.
    pub is_dormant: bool,
}

/// What is over the board.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardCover<'a> {
    pub windows: &'a [BoardWindow<'a>],
    pub focused_window_id: Option<&'a str>,
    pub is_overlay_open: bool,
    /// Whether another page of the app covers the board.
    pub is_app_page_showing: bool,
    pub command_bar_visible: bool,
}

/// The focused window, or else the highest. The first of two that are as high.
fn top_board_window<'a>(cover: &BoardCover<'a>) -> Option<&'a BoardWindow<'a>> {
    let shown = || cover.windows.iter().filter(|window| !window.is_dormant);
    shown()
        .find(|window| Some(window.id) == cover.focused_window_id)
        .or_else(|| {
            shown().reduce(|highest, window| {
                if window.z_index > highest.z_index {
                    window
                } else {
                    highest
                }
            })
        })
}

/// The place to put the keyboard: the terminal of the board's top window, or the bottom panel's when there is
/// no window. `None` leaves the keyboard where it is, because the user is typing, something still covers the
/// board, or there is no such terminal in sight.
///
/// The original looks on the next frame, when what closed has left the page (`focusTopBoardTerminal`). The
/// caller waits for that frame, and puts the focus in what this gives.
#[must_use]
pub fn top_board_terminal<CurrentPage: Page>(
    page: &CurrentPage,
    cover: &BoardCover<'_>,
) -> Option<CurrentPage::Element> {
    if focus_is_in_typing_surface(page)
        || cover.is_overlay_open
        || cover.is_app_page_showing
        || cover.command_bar_visible
    {
        return None;
    }
    let host = top_board_window(cover).map_or_else(
        || "[data-testid=\"terminal-panel-container\"]".to_owned(),
        |window| format!("[data-testid=\"window-frame-{}\"]", window.id),
    );
    let textarea = page.query(&format!("{host} .xterm-helper-textarea"))?;
    let terminal = textarea.closest(".xterm")?;
    is_arriving_terminal_visible(page, &terminal).then_some(textarea)
}
