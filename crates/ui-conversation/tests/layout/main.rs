//! What is around the board beside recordings of the original: `fixtures/record/layout-markup.ts`.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a test fails by panicking"
)]

mod draw;
mod effects;
mod markup;
#[path = "../../../ui-common/tests/pieces/mod.rs"]
mod pieces;
#[path = "../../../ui-hooks/tests/recorded/play.rs"]
#[expect(dead_code, reason = "the layout needs only some of what the hooks do")]
mod play;
#[path = "../shared/mod.rs"]
mod shared;
