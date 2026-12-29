//! Speech to text, as Kangentic 0.74.0 does it.
//!
//! The engines run in a worker process of their own, never in the app: a fault inside the speech
//! library then ends the worker and nothing else.

pub mod client;
pub mod engines;
pub mod hardware;
pub mod info;
pub mod library_file;
mod locks;
pub mod messages;
pub mod models;
pub mod node_error;
pub mod owners;
pub mod pcm;
pub mod selection;
pub mod service;
pub mod speech;
pub mod worker;
