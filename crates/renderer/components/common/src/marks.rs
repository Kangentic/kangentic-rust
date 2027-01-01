//! The marks that are no lucide icon: the activity marks, the brandmark and the vendors' own.

pub mod activity_mark;
pub mod brand_mark;
pub mod swimlane_icons;
pub mod vendor_mark;
#[rustfmt::skip]
mod data;

pub use data::{ACTIVITY_MARK_NAMES, AGENT_MARKS, ARTIFACT_PLATFORM_MARKS, ActivityMarkName};
pub(crate) use data::{BRAND_MARK, BRAND_MARK_MONO};

/// One vendor's mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VendorMark {
    pub view_box: &'static str,
    /// What the `svg` itself has: its fill, its stroke and the like, by name.
    pub root: &'static [(&'static str, &'static str)],
    /// The SVG inside.
    pub shapes: &'static str,
}

/// The mark of an id in one of the two tables.
#[must_use]
pub fn mark_of(marks: &[(&str, VendorMark)], id: &str) -> Option<VendorMark> {
    marks
        .iter()
        .find(|(known, _)| *known == id)
        .map(|(_, mark)| *mark)
}
