//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod board_drag;
mod card_questions;
mod card_redraws;
#[path = "../../../hooks/tests/recorded/drawing.rs"]
mod drawing;
#[allow(
    dead_code,
    clippy::unwrap_used,
    reason = "it is of the tests of the task window, and uses more of it"
)]
#[path = "../../dialogs/task-detail/window/tests/recorded/drawn.rs"]
mod drawn;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../utils/board/tests/recorded/fake_page.rs"]
mod fake_page;
#[path = "../../../hooks/tests/recorded/fakes.rs"]
mod fakes;
mod markup;
mod pieces;
mod plain;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../hooks/tests/recorded/play.rs"]
mod play;
mod run_order_slide;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../hooks/tests/recorded/samples.rs"]
mod samples;
mod task_filter;
#[path = "../../../hooks/tests/recorded/updates.rs"]
mod updates;
