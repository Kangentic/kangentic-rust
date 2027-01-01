//! Which terminals are out of sight, so their output is not sent here, and which get one of the few fast
//! renderers.
//!
//! A window is covered when a maximized one is above it in the same layer. The board's layer is out of sight
//! as a whole while the Backlog shows. The fast renderers go to the bottom panel's terminal and then to the
//! windows used last, those of the Command Terminal's layer first.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

/// The later one is above.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalLayer {
    Board,
    Command,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalVisibilityWindow {
    pub window_id: String,
    /// `None` for one that is paused, closed or not started yet.
    pub session_id: Option<String>,
    /// False for a window without a terminal, such as a conversation. It covers others all the same.
    pub has_terminal: bool,
    pub is_maximized: bool,
    pub z_index: i32,
    /// The window's place in its layer's order of use, where the last one used is the highest.
    pub order_index: i32,
    pub layer: TerminalLayer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalVisibilityInput {
    /// Whether the board's windows are out of sight as a whole.
    pub board_layer_parked: bool,
    pub windows: Vec<TerminalVisibilityWindow>,
    /// The session of the terminal in the bottom panel, if it shows one.
    pub panel_session_id: Option<String>,
    /// The most fast renderers at a time ([`kangentic_ui_utils_text::terminal::terminal_webgl::WEBGL_ATTACH_BUDGET`]).
    pub webgl_budget: usize,
}

/// A session that is in neither of the last two lists stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalVisibilityPlan {
    pub parked_session_ids: Vec<String>,
    pub webgl_attach_session_ids: Vec<String>,
    pub webgl_suspend_session_ids: Vec<String>,
}

fn is_occluded(window: &TerminalVisibilityWindow, windows: &[TerminalVisibilityWindow]) -> bool {
    windows.iter().any(|other| {
        other.is_maximized && other.layer == window.layer && other.z_index > window.z_index
    })
}

/// The windows that a maximized one covers, those of the board's layer first.
#[must_use]
pub fn compute_occluded_window_ids(windows: &[TerminalVisibilityWindow]) -> Vec<&str> {
    let mut occluded: Vec<&TerminalVisibilityWindow> = windows
        .iter()
        .filter(|window| is_occluded(window, windows))
        .collect();
    occluded.sort_by_key(|window| window.layer);
    occluded
        .into_iter()
        .map(|window| window.window_id.as_str())
        .collect()
}

fn push_new(list: &mut Vec<String>, session_id: &str) {
    if !list.iter().any(|known| known == session_id) {
        list.push(session_id.to_owned());
    }
}

#[must_use]
pub fn plan_terminal_visibility(input: &TerminalVisibilityInput) -> TerminalVisibilityPlan {
    let occluded = compute_occluded_window_ids(&input.windows);
    let mut parked: Vec<String> = Vec::new();
    let mut visible: Vec<(&TerminalVisibilityWindow, &str)> = Vec::new();
    for window in input.windows.iter().filter(|window| window.has_terminal) {
        let Some(session_id) = window.session_id.as_deref() else {
            continue;
        };
        let is_layer_parked = window.layer == TerminalLayer::Board && input.board_layer_parked;
        if is_layer_parked || occluded.contains(&window.window_id.as_str()) {
            parked.push(session_id.to_owned());
        } else {
            visible.push((window, session_id));
        }
    }
    visible.sort_by_key(|(window, _)| Reverse((window.layer, window.order_index)));

    let mut attached: Vec<String> = Vec::new();
    // The panel's terminal comes first, past the budget too, unless its session is out of sight.
    attached.extend(
        input
            .panel_session_id
            .iter()
            .filter(|panel| !parked.contains(panel))
            .cloned(),
    );
    for (_, session_id) in &visible {
        if attached.len() >= input.webgl_budget {
            break;
        }
        push_new(&mut attached, session_id);
    }

    let mut suspended: Vec<String> = Vec::new();
    let known = parked
        .iter()
        .map(String::as_str)
        .chain(visible.iter().map(|(_, session_id)| *session_id));
    for session_id in known {
        if !attached.iter().any(|attached| attached == session_id) {
            push_new(&mut suspended, session_id);
        }
    }
    TerminalVisibilityPlan {
        parked_session_ids: parked,
        webgl_attach_session_ids: attached,
        webgl_suspend_session_ids: suspended,
    }
}
