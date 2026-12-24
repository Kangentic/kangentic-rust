//! The behavior screens share: files of `src/renderer/hooks/`, `lib/` and `audio/` in the original, one module
//! each under the same name.
//!
//! - **A time is shown through [`datetime::LocalTime`].** `LocalTime::now().format_time_ago(&task.updated_at)`.

pub mod account_toasts;
pub mod auto_name_scheduler;
pub mod baked_release_notes;
pub mod commit_graph_layout;
pub mod conversation_expired;
pub mod conversation_expired_toast;
pub mod datetime;
pub mod format_bytes;
pub mod ipc_error;
pub mod knowledge_graph_support;
pub mod leftover_processes;
pub mod placeholder_title;
pub mod pr_pill_fit;
pub mod pr_state;
pub mod read_as_data_url;
pub mod session_update_coalescer;
pub mod stop_script_toast;
pub mod update_notices;
pub mod window;
