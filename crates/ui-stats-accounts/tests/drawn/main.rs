//! The components beside what the original drew.

#![expect(
    clippy::expect_used,
    reason = "a case that does not read as expected fails its test"
)]

#[path = "../../examples/pages/accounts.rs"]
mod accounts;
mod accounts_drawn;
#[path = "../../examples/pages/charts.rs"]
mod charts;
mod charts_drawn;
#[path = "../../examples/pages/dashboard.rs"]
mod dashboard;
mod panel;
mod pieces;
#[path = "../../examples/pages/quiet_window.rs"]
mod quiet_window;
mod saving;
mod screens;
#[path = "../../examples/pages/settings_panel.rs"]
mod settings_panel;
#[path = "../../examples/pages/settings_pieces.rs"]
mod settings_pieces;
