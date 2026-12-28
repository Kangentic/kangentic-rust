//! `src/main/utility-process/`: the processes heavy work runs in, and starting programs off the main thread.

pub mod commit_ceiling;
pub mod event_loop_watchdog;
pub mod late_timer;
pub mod off_main_cli;
pub mod off_main_exec;
pub mod off_main_pty;
pub mod paths;
pub mod restart_policy;
pub mod stderr_tail;
