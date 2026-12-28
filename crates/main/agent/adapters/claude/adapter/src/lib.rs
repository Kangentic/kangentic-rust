//! The first half of the Claude adapter.
//!
//! Each module is one file of the original, under the folder of the agent.
//!
//! What the original keeps in a variable of a file, such as the conversations it has parsed, is a struct here.
//! The app makes one of each and shares it. [`Machine`] is what such a struct reads the computer through.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work.

pub mod claude;

pub use kangentic_agent_adapters_shared::claude_droid_warp::{
    EventCommand, HomeDisk, Machine, MatchedCommand,
};
use kangentic_agent_adapters_shared::claude_droid_warp::{hook_settings, json, mcp_servers, turns};
