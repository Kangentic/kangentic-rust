//! What the layer lets its windows do.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::command_terminal_page::CommandTerminalPage;
use crate::layer::command_terminal_layer::LayerActions;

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

#[derive(Clone)]
pub struct CommandTerminalLayerContext {
    pub hide_layer: Callback<()>,
    /// What the layer does, as it was last drawn. A start can end when the layer is gone, so this is no callback.
    actions: Rc<RefCell<LayerActions>>,
}

impl CommandTerminalLayerContext {
    pub(crate) fn new(hide_layer: Callback<()>, actions: LayerActions) -> Self {
        Self {
            hide_layer,
            actions: Rc::new(RefCell::new(actions)),
        }
    }

    /// The layer of an app whose panel is not drawn. A start that is refused finds the panel gone.
    #[must_use]
    pub fn without_panel(page: &CommandTerminalPage, hide_layer: Callback<()>) -> Self {
        Self::new(hide_layer, LayerActions::without_panel(page))
    }

    pub(crate) fn actions(&self) -> LayerActions {
        self.actions.borrow().clone()
    }

    pub(crate) fn set_actions(&self, actions: LayerActions) {
        self.actions.replace(actions);
    }
}

/// The layer around this component.
#[must_use]
pub fn use_command_terminal_layer() -> CommandTerminalLayerContext {
    use_context::<CommandTerminalLayerContext>()
}
