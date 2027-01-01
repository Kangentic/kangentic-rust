//! Whether the canvas may move by itself.

use kangentic_ui_common::page;
use kangentic_ui_utils_text::look::motion_reduced::{
    NO_MOTION_CLASS, motion_reduced as is_reduced,
};

/// `motionReduced`. With no page nobody asked for less motion, so a test draws what most people see.
pub(crate) fn motion_reduced() -> bool {
    let Some(window) = page::window() else {
        return false;
    };
    let root = window
        .document()
        .and_then(|document| document.document_element());
    let Some(root) = root else {
        return false;
    };
    is_reduced(root.class_list().contains(NO_MOTION_CLASS), || {
        let query = window.match_media("(prefers-reduced-motion: reduce)");
        query.ok().flatten().is_some_and(|query| query.matches())
    })
}
