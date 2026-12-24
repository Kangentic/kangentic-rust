//! The crate against recordings of the original, and against the cases of the original's own tests.
#![expect(clippy::unwrap_used, reason = "a test stops at what it cannot read")]

mod app;
mod branch;
mod converted;
mod files;
mod host;
mod kit;
mod links;
mod local;
mod messages;
mod office;
mod pages;
mod pictures;
mod publish;
mod publisher;
mod pure;
mod serve;
mod service;
mod source;
mod store;
mod support;
