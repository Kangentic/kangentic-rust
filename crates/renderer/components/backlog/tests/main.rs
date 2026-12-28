//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod drawn;
mod functions;
mod keyed_rows;
mod markup;
mod sign_in;
mod walks;
