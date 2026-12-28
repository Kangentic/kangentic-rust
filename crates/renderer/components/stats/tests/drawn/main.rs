//! The components beside what the original drew.

#![expect(
    clippy::expect_used,
    reason = "a case that does not read as expected fails its test"
)]

#[path = "../../examples/pages/charts.rs"]
mod charts;
mod charts_drawn;
#[path = "../../examples/pages/dashboard.rs"]
mod dashboard;
#[path = "../../../settings/panel/tests/drawn/drawing.rs"]
mod drawing;
#[path = "../../../settings/panel/tests/drawn/pieces.rs"]
mod pieces;
#[path = "../../../settings/panel/examples/pages/quiet_window.rs"]
mod quiet_window;
mod screens;
