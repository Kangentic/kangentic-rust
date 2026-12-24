//! The behavior screens share: files of `src/renderer/hooks/`, `lib/` and `audio/` in the original, one module
//! each under the same name.
//!
//! - **A time is shown through [`datetime::LocalTime`].** `LocalTime::now().format_time_ago(&task.updated_at)`.

pub mod account_toasts;
pub mod commit_graph_layout;
pub mod conversation_expired;
pub mod datetime;
pub mod format_bytes;
pub mod ipc_error;
pub mod leftover_processes;
pub mod placeholder_title;
pub mod pr_pill_fit;
pub mod pr_state;
pub mod stop_script_toast;
pub mod update_notices;
