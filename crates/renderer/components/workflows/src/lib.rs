//! The Workflows page with its canvas, the update notes and the search palette: `components/workflows/`,
//! `components/updates/` and `components/search/` of the original, one module for each file under its name.
//!
//! [`app::WorkflowsApp`] is what the screens need of the rest of the app, and [`open::WorkflowsOthers`] the part of
//! that which other crates own.

pub mod app;
pub mod canvas;
pub mod detail;
pub mod list;
mod motion;
pub mod open;
pub mod progress;
pub mod search_palette;
pub mod updates;
pub mod workflow_aria_labels;
pub mod workflow_origin;
pub mod workflow_text;
