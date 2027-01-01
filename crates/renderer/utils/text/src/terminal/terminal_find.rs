//! Search in one terminal's output.
//!
//! Output is read newest first, so a search starts at the newest match and "older" goes up through it. The
//! search counts matches from the top, so [`summarize_find_results`] turns its count around.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};

use crate::registration::Registration;

/// The most matches a search collects and highlights.
pub const TERMINAL_FIND_HIGHLIGHT_LIMIT: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindDirection {
    Older,
    Newer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindResults {
    /// The active match, counted from 0 at the top. -1 when none is active, as past the limit.
    pub result_index: i32,
    pub result_count: u32,
}

/// What the find bar says of a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FindSummary {
    None,
    PastLimit { limit: u32 },
    Position { position: u32, total: u32 },
    Total { total: u32 },
}

/// A search that reached the limit may have missed matches, the active one among them.
#[must_use]
pub fn summarize_find_results(results: FindResults, limit: u32) -> FindSummary {
    let total = results.result_count;
    if total == 0 {
        return FindSummary::None;
    }
    if total >= limit {
        return FindSummary::PastLimit { limit };
    }
    match u32::try_from(results.result_index) {
        Ok(index) => FindSummary::Position {
            position: total.saturating_sub(index),
            total,
        },
        Err(_) => FindSummary::Total { total },
    }
}

fn parse_hex_color(color: &str) -> Option<[u8; 3]> {
    let digits = js::trim(color).strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |start| u8::from_str_radix(digits.get(start..start + 2)?, 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// `amount` of `color` over `background`, as an opaque `#rrggbb`. `None` when either is no such color.
#[must_use]
pub fn blend_to_opaque_hex(color: &str, background: &str, amount: f64) -> Option<String> {
    let (foreground, base) = (parse_hex_color(color)?, parse_hex_color(background)?);
    let blend = |index: usize| {
        let mixed = f64::from(foreground[index]) * amount + f64::from(base[index]) * (1.0 - amount);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a mix of two bytes is a byte"
        )]
        let channel = js::round(mixed) as u8;
        channel
    };
    Some(format!("#{:02x}{:02x}{:02x}", blend(0), blend(1), blend(2)))
}

/// Text stays readable on these over a dark terminal.
const MATCH_FILL: f64 = 0.35;
const ACTIVE_MATCH_FILL: f64 = 0.55;
/// Used when the theme's color or the terminal's own background is not `#rrggbb`.
const FALLBACK_HIGHLIGHT: &str = "#d9b83f";
const FALLBACK_BACKGROUND: &str = "#0c0c0c";

/// The colors of the matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FindDecorations {
    pub match_background: String,
    pub match_overview_ruler: String,
    pub active_match_background: String,
    pub active_match_border: String,
    pub active_match_color_overview_ruler: String,
}

/// Goes to the next match. `warning_color` is the theme's `--kng-warning`. Read it and the terminal's
/// background at each search, so a changed theme shows at the next one.
pub fn run_terminal_find(
    search: &dyn TerminalSearch,
    query: &str,
    direction: FindDirection,
    warning_color: &str,
    terminal_background: Option<&str>,
) {
    let decorations = build_decorations(warning_color, terminal_background);
    search.find(query, direction, &decorations);
}

fn build_decorations(warning_color: &str, terminal_background: Option<&str>) -> FindDecorations {
    let known = |color: &str, fallback: &str| {
        let is_known = parse_hex_color(color).is_some();
        if is_known { color } else { fallback }.to_owned()
    };
    let highlight = known(js::trim(warning_color), FALLBACK_HIGHLIGHT);
    let background = known(terminal_background.unwrap_or_default(), FALLBACK_BACKGROUND);
    let fill = |amount| {
        blend_to_opaque_hex(&highlight, &background, amount).unwrap_or_else(|| highlight.clone())
    };
    let (match_fill, active_fill) = (fill(MATCH_FILL), fill(ACTIVE_MATCH_FILL));
    FindDecorations {
        match_background: match_fill.clone(),
        match_overview_ruler: match_fill,
        active_match_background: active_fill.clone(),
        active_match_border: highlight,
        active_match_color_overview_ruler: active_fill,
    }
}

/// What a search can reach.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct TerminalBufferReach {
    /// Whether a program has the whole screen. Then there is no more than that to search.
    pub alternate: bool,
    /// The lines from the oldest one held to the cursor's.
    pub lines: usize,
}

impl TerminalBufferReach {
    /// `base_y` is the first line of the screen and `cursor_y` the cursor's line on it.
    #[must_use]
    pub fn new(alternate: bool, base_y: usize, cursor_y: usize) -> Self {
        Self {
            alternate,
            lines: base_y + cursor_y + 1,
        }
    }
}

/// The search of one terminal.
pub trait TerminalSearch {
    /// Goes to the next match towards older or newer output and highlights the others.
    fn find(&self, query: &str, direction: FindDirection, decorations: &FindDecorations);
    /// Ends the search with its highlights. The terminal makes a new one for the next search, because a search
    /// looks again by itself a moment after new output, and would then clear what the user selects next.
    fn dispose(self: Box<Self>);
}

/// Ends a search and drops its selection: the interrupt key copies while something is selected.
pub fn clear_terminal_find(
    clear_selection: Option<impl FnOnce()>,
    search: Option<Box<dyn TerminalSearch>>,
) {
    if let Some(search) = search {
        search.dispose();
    }
    if let Some(clear_selection) = clear_selection {
        clear_selection();
    }
}

/// What the find bar asks of its terminal.
pub trait TerminalFind {
    fn find(&self, query: &str, direction: FindDirection);
    /// Drops the highlights and the selected match.
    fn clear(&self);
    fn focus_terminal(&self);
    fn read_reach(&self) -> TerminalBufferReach;
    /// While a program has the whole screen, asks the agent to write out its whole conversation, with room for
    /// it (`sessions.openHistoryView`). True once it has. False when the agent has no such keys, or did not
    /// answer them.
    fn open_history(&self) -> LocalBoxFuture<'static, bool>;
    /// Puts the agent back on its own screen, if `open_history` took it off.
    fn close_history(&self);
    /// `listener` hears each change of the results, the ones after new output included.
    fn on_results(&self, listener: Box<dyn Fn(FindResults)>) -> Registration;
    /// `listener` hears that a program took the whole screen or gave it back.
    fn on_buffer_change(&self, listener: Box<dyn Fn()>) -> Registration;
}
