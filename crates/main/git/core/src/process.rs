//! Starting git, its queue, its version and its errors.

pub mod fetch_throttle;
pub mod git_checks;
pub mod git_client;
pub mod git_command_error;
pub mod git_detector;
pub mod git_read_queue;
pub mod git_spawn;
pub mod git_version;
pub mod push_command;
pub mod remote_git;
pub mod spawn_with_abort;
pub mod zombie_reaper;
