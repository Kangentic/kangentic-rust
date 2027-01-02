//! The boards of a project, with real databases and real files.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod by_name;
mod failures;
mod hosts;
mod recorded;
mod tracker;
mod world;
