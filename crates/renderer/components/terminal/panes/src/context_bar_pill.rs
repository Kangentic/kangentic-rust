//! The look of the pills in the bar under a terminal.

/// The bar of a task with no running agent, which wraps and folds nothing.
pub const PLAIN_CONTEXT_BAR_CLASS: &str = "min-h-8 bg-surface/80 border-t border-edge flex flex-wrap items-center px-3 py-1.5 gap-x-2 gap-y-2 text-xs flex-shrink-0";

pub const PILL: &str =
    "px-2 py-0.5 rounded border border-transparent bg-surface-raised whitespace-nowrap select-none";
const PROVISIONAL_PILL: &str =
    "px-2 py-0.5 rounded border border-dashed border-edge bg-transparent whitespace-nowrap select-none";

/// A dashed pill is a value from the settings that the agent has not confirmed.
#[must_use]
pub const fn pill_for_provenance(is_live: bool) -> &'static str {
    if is_live { PILL } else { PROVISIONAL_PILL }
}
