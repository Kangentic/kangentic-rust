//! The looks that the pull request, issue and artifact pills of a card share.

pub const CARD_REST_CLASS: &str =
    "bg-surface-hover/50 text-fg-muted ring-1 ring-fg-muted/20 hover:brightness-125";
/// While its list is open.
pub const CARD_PRESSED_CLASS: &str = "bg-surface-hover text-fg ring-1 ring-fg-muted/35";
/// The place of a pill that shares its row.
pub const CARD_SLOT_CLASS: &str = "relative flex min-w-0 flex-1 basis-0";
pub const CARD_FULL_ROW_SLOT_CLASS: &str = "relative flex min-w-0 basis-full";
/// One in the row of numbers of a task.
pub const METRIC_CLASS: &str = "inline-flex items-center gap-[5px] rounded text-fg hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-accent";
