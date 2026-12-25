//! What the crate answers, against recordings of the original.

mod logic;
mod markup;
mod pictures;
#[expect(clippy::unwrap_used, reason = "data that does not read fails its test")]
#[path = "../../../ui-task-detail/tests/shared/mod.rs"]
mod shared;
