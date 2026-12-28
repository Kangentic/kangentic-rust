//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod constants;
mod samples;
mod unknown_values;
