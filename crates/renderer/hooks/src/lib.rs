//! The behavior screens share: files of `src/renderer/hooks/`, `lib/` and `audio/` in the original, one module
//! each under the same name.
//!
//! - **A component reads a store with [`reactive::use_store`]**, and is drawn again when the part it reads is
//!   another value. [`reactive::use_effect_with`] is `useEffect` with its list.
//! - **A hook is a plain type and a thin `use_...` around it.** The type has the behavior and is tested with no
//!   screen. What the original keeps once for a window is a struct the root makes and gives as a context, such as
//!   [`use_keybinding::Shortcuts`].
//! - **A time is shown through [`datetime::LocalTime`].** `LocalTime::now().format_time_ago(&task.updated_at)`.

pub mod account_toasts;
pub mod audio_capture;
pub mod auto_name_scheduler;
pub mod baked_release_notes;
pub mod commit_graph_layout;
pub mod conversation_expired;
pub mod conversation_expired_toast;
pub mod datetime;
pub mod format_bytes;
pub mod git_work_state_key;
pub mod input;
pub mod ipc_error;
pub mod knowledge_graph_support;
pub mod leftover_processes;
pub mod page_element;
pub mod panel_drag;
pub mod placeholder_title;
pub mod pr_pill_fit;
pub mod pr_state;
pub mod reactive;
pub mod read_as_data_url;
pub mod search_as_typed;
pub mod session_update_coalescer;
pub mod sidebar_app;
pub mod stop_script_toast;
pub mod task_split_ratio;
pub mod update_notices;
pub mod use_add_project;
pub mod use_agent_capability_resolution;
pub mod use_agent_drive_veil;
pub mod use_agent_driven_invalidation;
pub mod use_all_existing_labels;
pub mod use_backlog_drag_drop;
pub mod use_base_ref_kind;
pub mod use_board_drag_drop;
pub mod use_branch_settings;
pub mod use_browser_mouse_navigation;
pub mod use_command_bar;
pub mod use_cross_project_page;
pub mod use_cycle_shortcuts;
pub mod use_deferred_terminal_init;
pub mod use_description_mentions;
pub mod use_device_pixel_ratio;
pub mod use_dictation;
pub mod use_dictation_chip_position;
pub mod use_focused_sessions_sync;
pub mod use_git_work_state;
pub mod use_keybinding;
pub mod use_known_models;
pub mod use_label_usage;
pub mod use_leftover_recheck;
pub mod use_link_opener;
pub mod use_live_usage_aggregate;
pub mod use_mobile_terminal_streams_sync;
pub mod use_terminal_resize;
pub mod window;
