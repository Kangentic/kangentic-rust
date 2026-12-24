//! The app's side of dictation: the client and the service over it, with a worker that is a fake.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod client;
mod fake_worker;
mod hardware;
mod outside;
mod process;
mod service;
