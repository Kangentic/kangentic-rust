//! Whether to leave animations out.

/// The class of the page's root element while the user's Animations setting is off.
pub const NO_MOTION_CLASS: &str = "no-motion";

/// Whether an animation the code itself runs is left out. `has_no_motion_class` is about [`NO_MOTION_CLASS`], and
/// `prefers_reduced_motion` asks the system (`(prefers-reduced-motion: reduce)`).
///
/// With no page, as in a test, there is nothing to animate: use true.
pub fn motion_reduced(
    has_no_motion_class: bool,
    prefers_reduced_motion: impl FnOnce() -> bool,
) -> bool {
    has_no_motion_class || prefers_reduced_motion()
}
