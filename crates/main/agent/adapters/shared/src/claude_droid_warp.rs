//! What Claude, Droid and Warp share.

pub mod adapter;
pub mod hook_settings;
pub mod json;
pub mod machine;
pub mod mcp_servers;
pub mod turns;

pub use hook_settings::{EventCommand, MatchedCommand};
pub use machine::{HomeDisk, Machine};
