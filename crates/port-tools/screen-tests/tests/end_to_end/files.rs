//! The files of tests, in the order of the alphabet. A new one gets two lines here.
use crate::runner::File;

mod activity_in_the_program;
mod agent_accounts;
mod agent_activity_special_modes;
mod agent_session_id_capture;
mod agent_session_resume;
mod agents_resume_whole;
mod board_prompt_runs_once;
mod board_prompts;
mod browser_ctrl_enter_pty;
mod claude_activity_detection;
mod claude_hook_path;
mod codex_activity_detection;
mod column_agent_limit;
mod config_changes;
mod conversation_memory_search;
mod copilot_activity_detection;
mod cursor_activity_detection;
mod gemini_activity_detection;
mod grok_activity_detection;
mod kimi_activity_detection;
mod nothing_leaves;
mod opencode_activity_detection;
mod phone_link;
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
mod task_prompt;
mod terminal_fit_invariant;
mod terminal_fullscreen_select_replay_focus;
mod terminal_input_second_renderer;
mod terminal_rendering;
mod terminal_width_drift_selfheal;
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
    ("board_prompt_runs_once", &board_prompt_runs_once::FILE),
    ("board_prompts", &board_prompts::FILE),
    ("browser_ctrl_enter_pty", &browser_ctrl_enter_pty::FILE),
    (
        "claude_activity_detection",
        &claude_activity_detection::FILE,
    ),
    ("claude_hook_path", &claude_hook_path::FILE),
    ("codex_activity_detection", &codex_activity_detection::FILE),
    ("column_agent_limit", &column_agent_limit::FILE),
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
    (
        "gemini_activity_detection",
        &gemini_activity_detection::FILE,
    ),
    ("grok_activity_detection", &grok_activity_detection::FILE),
    ("kimi_activity_detection", &kimi_activity_detection::FILE),
    ("nothing_leaves", &nothing_leaves::FILE),
    (
        "opencode_activity_detection",
        &opencode_activity_detection::FILE,
    ),
    ("phone_link", &phone_link::FILE),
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
