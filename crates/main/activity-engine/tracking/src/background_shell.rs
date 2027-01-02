//! The shells an agent leaves running in the background.

pub mod process_table;
pub mod process_tree;
mod watcher;

pub use watcher::{
    AGENT_ABSENCE_CONFIRM_CYCLES, AGENT_ABSENCE_REQUEST_CYCLES, BgShellHost, BgShellWatcher,
    BgShellWatcherOptions, NAMED_SHELL_QUIESCENT_RECLAIM_CYCLES, OutputFileSample, OutputFiles,
    POLL_BACKOFF_STAGE_ONE_TREE_CYCLES, POLL_BACKOFF_STAGE_TWO_TREE_CYCLES, ProcessProbe,
    RootProcess, SystemOutputFiles,
};

/// The holder id an agent's own background work takes, when it has no shell id.
pub const BACKGROUND_HOLD_ID: &str = "background-work";

/// Whether a text has the form of a background shell's id.
pub use kangentic_shared_domain::agent::is_shell_id as looks_like_shell_id;
pub use kangentic_shared_domain::agent::named_shell_id_of;
