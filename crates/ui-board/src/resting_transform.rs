//! The transform of a card at rest.

/// Exactly as a drag spells its own zero. `translate3d(0, 0, 0)` is the same place and another value to the
/// browser, which then slides every card of the column for 200 ms from where it is to where it is.
pub const RESTING_TRANSFORM: &str = "translate3d(0px, 0px, 0) scaleX(1) scaleY(1)";
