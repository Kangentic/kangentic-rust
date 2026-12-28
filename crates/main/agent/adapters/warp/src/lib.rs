//! `src/main/agent/adapters/warp/`

pub mod mcp_config;
pub mod startup_failure;
pub mod version_detector;
pub mod warp_adapter;

pub use kangentic_agent_adapters_shared::claude_droid_warp::{
    EventCommand, HomeDisk, Machine, MatchedCommand, adapter,
};

pub use warp_adapter::WarpAdapter;
