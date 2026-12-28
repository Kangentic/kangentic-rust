//! `src/main/agent/adapters/droid/`

pub mod browser_servers;
pub mod capability_discovery;
pub mod command_builder;
pub mod detector;
pub mod droid_adapter;
pub mod hook_manager;
pub mod idle_prompt;
pub mod project_relocation;
pub mod session_id_capture;
pub mod startup_failure;
pub mod transcript_cleanup;
pub mod transcript_parser;

pub use kangentic_agent_adapters_shared::claude_droid_warp::{
    EventCommand, HomeDisk, Machine, MatchedCommand, adapter,
};
use kangentic_agent_adapters_shared::claude_droid_warp::{hook_settings, json, mcp_servers, turns};

pub use droid_adapter::DroidAdapter;
