//! The scrollbar over the whole conversation, loaded or not: `ConversationScrollbar.tsx`.

/// How a drag into history that is not loaded ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FarSeekOutcome {
    Landed,
    Failed,
    /// A newer drag took its place.
    Dropped,
}
