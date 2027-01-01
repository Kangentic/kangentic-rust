//! Starting, resuming and restarting the agent of a task, and what a move does to one that runs.

pub mod agent_spawn;
pub mod column_run_groups;
pub mod idle_pause_lift;
pub mod idle_restart;
pub mod live_session_fate;
pub mod mcp_connection_watch;
pub mod plan_exit_target;
pub mod program_update_sessions;
pub mod queue_snapshot;
pub mod resume_miss;
pub mod spawn_failure;
