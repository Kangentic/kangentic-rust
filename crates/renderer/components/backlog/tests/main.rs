//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod after_sign_in_saved;
mod drawn;
mod external_issue_link;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../utils/board/tests/recorded/fakes.rs"]
mod fakes;
mod functions;
mod keyed_rows;
mod markup;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../hooks/tests/recorded/play.rs"]
mod play;
mod row_drag;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../hooks/tests/recorded/samples.rs"]
mod samples;
mod sign_in;
mod walks;
