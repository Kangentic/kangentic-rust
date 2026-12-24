//! The shells an agent leaves running in the background.

pub mod process_table;
pub mod process_tree;
mod watcher;

pub use watcher::{
    AGENT_ABSENCE_CONFIRM_CYCLES, AGENT_ABSENCE_REQUEST_CYCLES, BgShellHost, BgShellWatcher,
    BgShellWatcherOptions, NAMED_SHELL_QUIESCENT_RECLAIM_CYCLES, OutputFileSample, OutputFiles,
    POLL_BACKOFF_STAGE_ONE_TREE_CYCLES, POLL_BACKOFF_STAGE_TWO_TREE_CYCLES, ProcessProbe, SystemOutputFiles,
};

/// The holder id an agent's own background work takes, when it has no shell id.
pub const BACKGROUND_HOLD_ID: &str = "background-work";
