//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod add_project;
mod branch;
mod compare;
mod drawn;
mod functions;
mod icons_failed;
mod markup;
mod menus;
mod new_task;
mod relocate;
mod send;
mod shared;
