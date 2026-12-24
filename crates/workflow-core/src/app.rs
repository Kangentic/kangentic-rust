//! What workflows ask of the rest of the app: one trait for each part that owns the answers.

use kangentic_shared_domain::workflows::Route;
use kangentic_shared_types::{ColumnAutomation, HostMemorySample, Number, Swimlane};

/// The rules of a column's automations: `src/main/automations/`.
pub trait AutomationRules {
    /// `hasFinalLine`: whether the row runs at a turn end and has a Text match with text in it.
    fn has_final_line(&self, row: &ColumnAutomation) -> bool;

    /// `resolveMoveTarget`: the column a row moves the task to. `requested` is `None` for the next column.
    ///
    /// # Errors
    /// Why there is no such column, as the original words it.
    fn resolve_move_target(
        &self,
        columns: &[Swimlane],
        from_column_id: &str,
        requested: Option<&str>,
        route: Option<Route<'_>>,
    ) -> Result<Swimlane, String>;
}

/// How much memory the computer has left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MemoryHeadroom {
    Bytes {
        remaining_bytes: Number,
        limit_bytes: Number,
    },
    /// The system says only whether it is low.
    Level { low: bool },
}

/// `src/main/diagnostics/host-memory.ts`
pub trait HostMemory {
    /// `memoryHeadroom`. `None` when the sample does not say.
    fn headroom(&self, sample: &HostMemorySample) -> Option<MemoryHeadroom>;

    /// `updateLowMemoryLatch`: whether memory counts as low now, when it did (`was_low`) or did not before.
    fn is_low(&self, headroom: MemoryHeadroom, was_low: bool) -> bool;
}
