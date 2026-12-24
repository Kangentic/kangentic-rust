//! What the layer lets its windows do.

use dioxus::prelude::*;

/// What became of a start whose slot was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextSlotOutcome {
    /// Its window has another slot now, and starts there.
    Moved,
    /// Every slot has a terminal.
    NoSlot,
    /// The panel, or the window, is not there any more.
    PanelGone,
}

/// A start that the main process refused, because the slot has a terminal already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedCommandTerminalStart {
    pub window_id: String,
    pub slot: String,
    pub resume_agent_session_id: Option<String>,
    pub board_prompt_id: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct CommandTerminalLayerContext {
    pub hide_layer: Callback<()>,
    /// Continues an ended conversation in a window of its own.
    pub resume_beside: Callback<String>,
    pub start_in_next_slot: Callback<RefusedCommandTerminalStart, NextSlotOutcome>,
    /// Shows a start that ended after its window was gone. It hears the project and the slot.
    pub show_landed_start: Callback<(String, String)>,
}

/// The layer around this component.
#[must_use]
pub fn use_command_terminal_layer() -> CommandTerminalLayerContext {
    use_context::<CommandTerminalLayerContext>()
}
