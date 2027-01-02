//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod better;
mod color_code;
mod colors;
mod draw;
mod grid;
mod hostile;
mod parts;
mod uses;
mod view;
