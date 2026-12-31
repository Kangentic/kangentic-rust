//! The files of tests, in the order of the alphabet. A new one gets two lines here.
use crate::runner::File;

mod activity_in_the_program;
mod agent_accounts;
mod agent_activity_special_modes;
mod agent_session_id_capture;
mod agent_session_resume;
mod agents_resume_whole;
mod background_shell_idle;
mod board_prompt_runs_once;
mod board_prompts;
mod browser_ctrl_enter_pty;
mod bulk_delete_worktrees;
mod claude_activity_detection;
mod claude_hook_path;
mod codex_activity_detection;
mod column_agent_limit;
mod command_terminal_reload_recovery;
mod command_terminal_restart;
mod config_changes;
mod conversation_memory_search;
mod copilot_activity_detection;
mod cursor_activity_detection;
mod devtools_inspection;
mod devtools_page;
mod devtools_sessions;
mod done_worktree_lifecycle;
mod finished_task_record;
mod gemini_activity_detection;
mod grok_activity_detection;
mod kimi_activity_detection;
mod moves_by_tool_and_drag;
mod nothing_leaves;
mod opencode_activity_detection;
mod other_project;
mod outside_changes;
mod phone_link;
mod project_delete;
mod project_folder_ownership;
mod resume_miss_heal;
mod session_exit;
mod session_model_name;
mod session_move_lifecycle;
mod session_no_false_resume;
mod session_queue;
mod session_rapid_moves;
mod session_resume;
mod session_resume_expired;
mod session_resume_os_killed;
mod settings_after_restart;
mod shell_pane;
mod sign_in_terminal_rust_only;
mod task_delete;
mod task_process_reap;
mod task_prompt;
mod terminal_fit_invariant;
mod terminal_fullscreen_select_replay_focus;
mod terminal_input_second_renderer;
mod terminal_rendering;
mod terminal_width_drift_selfheal;
mod terminals_come_back;
mod turn_end_automation;
mod two_programs_rust_only;
mod usage_history_survives_delete;
mod warp_activity_detection;
mod webgl_atlas_font;
mod window_light_dismiss_pty_survival;
mod workflow_engine;

pub const FILES: &[(&str, &File)] = &[
    ("activity_in_the_program", &activity_in_the_program::FILE),
    ("agent_accounts", &agent_accounts::FILE),
    (
        "agent_activity_special_modes",
        &agent_activity_special_modes::FILE,
    ),
    ("agent_session_id_capture", &agent_session_id_capture::FILE),
    ("agent_session_resume", &agent_session_resume::FILE),
    ("agents_resume_whole", &agents_resume_whole::FILE),
    ("background_shell_idle", &background_shell_idle::FILE),
    ("board_prompt_runs_once", &board_prompt_runs_once::FILE),
    ("board_prompts", &board_prompts::FILE),
    ("browser_ctrl_enter_pty", &browser_ctrl_enter_pty::FILE),
    ("bulk_delete_worktrees", &bulk_delete_worktrees::FILE),
    (
        "claude_activity_detection",
        &claude_activity_detection::FILE,
    ),
    ("claude_hook_path", &claude_hook_path::FILE),
    ("codex_activity_detection", &codex_activity_detection::FILE),
    ("column_agent_limit", &column_agent_limit::FILE),
    (
        "command_terminal_reload_recovery",
        &command_terminal_reload_recovery::FILE,
    ),
    ("command_terminal_restart", &command_terminal_restart::FILE),
    ("config_changes", &config_changes::FILE),
    (
        "conversation_memory_search",
        &conversation_memory_search::FILE,
    ),
    (
        "copilot_activity_detection",
        &copilot_activity_detection::FILE,
    ),
    (
        "cursor_activity_detection",
        &cursor_activity_detection::FILE,
    ),
    ("devtools_inspection", &devtools_inspection::FILE),
    ("devtools_page", &devtools_page::FILE),
    ("devtools_sessions", &devtools_sessions::FILE),
    ("done_worktree_lifecycle", &done_worktree_lifecycle::FILE),
    ("finished_task_record", &finished_task_record::FILE),
    (
        "gemini_activity_detection",
        &gemini_activity_detection::FILE,
    ),
    ("grok_activity_detection", &grok_activity_detection::FILE),
    ("kimi_activity_detection", &kimi_activity_detection::FILE),
    ("moves_by_tool_and_drag", &moves_by_tool_and_drag::FILE),
    ("nothing_leaves", &nothing_leaves::FILE),
    (
        "opencode_activity_detection",
        &opencode_activity_detection::FILE,
    ),
    ("other_project", &other_project::FILE),
    ("outside_changes", &outside_changes::FILE),
    ("phone_link", &phone_link::FILE),
    ("project_delete", &project_delete::FILE),
    ("project_folder_ownership", &project_folder_ownership::FILE),
    ("resume_miss_heal", &resume_miss_heal::FILE),
    ("session_exit", &session_exit::FILE),
    ("session_model_name", &session_model_name::FILE),
    ("session_move_lifecycle", &session_move_lifecycle::FILE),
    ("session_no_false_resume", &session_no_false_resume::FILE),
    ("session_queue", &session_queue::FILE),
    ("session_rapid_moves", &session_rapid_moves::FILE),
    ("session_resume", &session_resume::FILE),
    ("session_resume_expired", &session_resume_expired::FILE),
    ("session_resume_os_killed", &session_resume_os_killed::FILE),
    ("settings_after_restart", &settings_after_restart::FILE),
    ("shell_pane", &shell_pane::FILE),
    (
        "sign_in_terminal_rust_only",
        &sign_in_terminal_rust_only::FILE,
    ),
    ("task_delete", &task_delete::FILE),
    ("task_process_reap", &task_process_reap::FILE),
    ("task_prompt", &task_prompt::FILE),
    ("terminal_fit_invariant", &terminal_fit_invariant::FILE),
    (
        "terminal_fullscreen_select_replay_focus",
        &terminal_fullscreen_select_replay_focus::FILE,
    ),
    (
        "terminal_input_second_renderer",
        &terminal_input_second_renderer::FILE,
    ),
    ("terminal_rendering", &terminal_rendering::FILE),
    (
        "terminal_width_drift_selfheal",
        &terminal_width_drift_selfheal::FILE,
    ),
    ("terminals_come_back", &terminals_come_back::FILE),
    ("turn_end_automation", &turn_end_automation::FILE),
    ("two_programs_rust_only", &two_programs_rust_only::FILE),
    (
        "usage_history_survives_delete",
        &usage_history_survives_delete::FILE,
    ),
    ("warp_activity_detection", &warp_activity_detection::FILE),
    ("webgl_atlas_font", &webgl_atlas_font::FILE),
    (
        "window_light_dismiss_pty_survival",
        &window_light_dismiss_pty_survival::FILE,
    ),
    ("workflow_engine", &workflow_engine::FILE),
];
