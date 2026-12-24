//! What the state holds that a part of the app not ported yet owns. `open` in `Cargo.toml` lists them.
//!
//! Only the shapes are here. The crate that owns the rules for one works on this type.

use kangentic_shared_types::LeftoverStopOutcome;
use serde::{Deserialize, Serialize};

pub use kangentic_ui_stores_board::open::*;

/// What the person's Stop, or a check that found the process gone, changed a row to
/// (`src/renderer/lib/leftover-processes.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LeftoverStopState {
    Stopping,
    Stopped,
    Ended,
    Failed,
}

impl From<LeftoverStopOutcome> for LeftoverStopState {
    fn from(outcome: LeftoverStopOutcome) -> Self {
        match outcome {
            LeftoverStopOutcome::Stopped => Self::Stopped,
            LeftoverStopOutcome::Ended => Self::Ended,
            LeftoverStopOutcome::Failed => Self::Failed,
        }
    }
}
