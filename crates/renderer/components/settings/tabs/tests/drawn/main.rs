//! The tabs beside what the original drew.

#![expect(
    clippy::expect_used,
    reason = "a case that does not read as expected fails its test"
)]

#[allow(
    clippy::panic,
    clippy::unwrap_used,
    reason = "it is of the tests of that crate"
)]
#[path = "../../../../artifacts/tests/shared/mod.rs"]
mod artifacts;
#[path = "../../examples/pages/board_desk.rs"]
mod board_desk;
#[path = "../../examples/pages/desk.rs"]
mod desk;
#[allow(clippy::unwrap_used, reason = "it is of the tests of that crate")]
#[path = "../../../../dialogs/forms/tests/shared/mod.rs"]
mod dialogs;
mod first_drawing;
#[path = "../../../../board/examples/pages/app/keyboard.rs"]
mod keyboard;
#[path = "../../../../common/examples/pages/outside.rs"]
mod outside;
#[path = "../../../panel/tests/drawn/pieces.rs"]
mod pieces;
#[path = "../../examples/pages/shown_tabs.rs"]
mod shown_tabs;
