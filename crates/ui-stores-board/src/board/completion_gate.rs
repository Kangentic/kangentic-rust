//! When a card dropped on Done may be saved there.

use serde::Serialize;

use super::state::CompletingTask;
use crate::Shared;

/// What a completing task still waits for: the end of its flight, and a yes when work would be lost.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionGate {
    pub completing: Shared<CompletingTask>,
    pub animation_done: bool,
    pub approved: bool,
    pub persist_started: bool,
}

impl CompletionGate {
    /// `gated` says that the task needs a yes first.
    #[must_use]
    pub fn new(completing: Shared<CompletingTask>, gated: bool) -> Self {
        Self {
            completing,
            animation_done: false,
            approved: !gated,
            persist_started: false,
        }
    }

    #[must_use]
    pub fn can_persist(&self) -> bool {
        self.animation_done && self.approved && !self.persist_started
    }
}
