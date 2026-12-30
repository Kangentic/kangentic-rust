//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod answer_runs;
mod answers;
mod branch;
mod client;
mod common;
mod outside;
mod pure;
mod queries;
mod search;
#[path = "service/main.rs"]
mod service;
mod shell_panes;
mod store;
mod store_failures;
mod vectors;
mod waiting;
mod worker_users;
