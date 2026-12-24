//! A task on the canvas.

/// What a card in To Do says about its wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowWaiting {
    pub label: String,
    pub paused: bool,
}
