//! What the crate answers, against recordings of the original.

mod comment_field;
mod diff_clipboard;
#[expect(
    clippy::unwrap_used,
    reason = "an element that is not there fails its test"
)]
#[allow(dead_code, reason = "one field is used")]
#[path = "../../../window/tests/recorded/drawn.rs"]
mod drawn;
mod logic;
mod markup;
mod pictures;
#[expect(clippy::unwrap_used, reason = "data that does not read fails its test")]
#[path = "../../../window/tests/shared/mod.rs"]
mod shared;
