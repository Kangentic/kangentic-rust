//! The first half of the Claude adapter, and the whole of the Droid and Warp adapters.
//!
//! Each module is one file of the original, under the folder of its agent.
//!
//! What the original keeps in a variable of a file, such as the conversations it has parsed, is a struct here.
//! The app makes one of each and shares it. [`Machine`] is what such a struct reads the computer through.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work.

pub mod adapter;
pub mod claude;
pub mod droid;
mod hook_settings;
mod json;
mod machine;
mod mcp_servers;
mod turns;
pub mod warp;

pub use hook_settings::{EventCommand, MatchedCommand};
pub use machine::{HomeDisk, Machine};
