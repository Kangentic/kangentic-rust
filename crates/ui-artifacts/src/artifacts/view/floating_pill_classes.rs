//! The look of what floats over the canvas.
//!
//! The edge is an opaque ring in a color of the theme and no shadow, because a shadow cannot be seen on a dark
//! mockup.

pub const FLOAT_EDGE_CLASS: &str = "shadow-[0_0_0_1px_var(--color-fg-faint)]";
/// The fill and the edge, for a control with a shape of its own.
pub const FLOAT_SURFACE_CLASS: &str = "bg-surface-raised shadow-[0_0_0_1px_var(--color-fg-faint)]";
/// A control over the canvas.
pub const PILL_CLASS: &str = "pointer-events-auto flex min-w-0 items-center gap-0.5 rounded-[9px] bg-surface-raised shadow-[0_0_0_1px_var(--color-fg-faint)] p-1";
/// The two pills at the top are as high as each other, whichever buttons they have.
pub const TOP_PILL_HEIGHT: &str = "min-h-[38px]";
