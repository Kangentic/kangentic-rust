//! What an account's row and its placeholder share, so that both have the same height and columns.

/// The name, its tags and the one action.
pub const ACCOUNT_ROW_TOP_LINE_CLASS: &str = "flex min-h-6 items-center gap-2";

/// One grid for all the lines of usage, so every bar starts at the same place.
pub const ACCOUNT_USAGE_GRID_CLASS: &str = "mt-3 grid grid-cols-[auto_1fr_minmax(84px,auto)] items-center gap-x-2.5 gap-y-3 text-xs tabular-nums text-fg-muted";

pub const ACCOUNT_USAGE_PERCENT_CELL_CLASS: &str = "w-7 flex-shrink-0";

pub const ACCOUNT_USAGE_RESET_CELL_CLASS: &str = "flex items-center whitespace-nowrap pl-1.5";

/// The button in a header that adds an account.
pub const ADD_ACCOUNT_BUTTON_CLASS: &str = "flex items-center gap-1.5 px-2.5 text-xs text-fg hover:bg-surface-hover focus:outline-none focus-visible:ring-1 focus-visible:ring-accent h-7 rounded-md border border-edge-input bg-surface-control";

/// The same box, empty, in the header of a placeholder card. It is as wide as the button is in English.
pub const ADD_ACCOUNT_SKELETON_CLASS: &str =
    "block w-[108px] h-7 rounded-md border border-edge-input bg-surface-control";
