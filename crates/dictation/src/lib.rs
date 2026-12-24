//! Speech to text, as Kangentic 0.74.0 does it.
//!
//! The engines run in a worker process of their own, never in the app: a fault inside the speech
//! library then ends the worker and nothing else.

pub mod engines;
pub mod hardware;
pub mod info;
pub mod models;
pub mod pcm;
pub mod selection;
pub mod speech;
