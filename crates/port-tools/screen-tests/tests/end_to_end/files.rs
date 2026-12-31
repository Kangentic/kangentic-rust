//! The files of tests, in the order of the alphabet. A new one gets two lines here.
use crate::runner::File;

mod activity_in_the_program;
mod agent_activity_special_modes;
mod agent_session_resume;
mod agents_resume_whole;
mod claude_activity_detection;
mod claude_hook_path;
mod codex_activity_detection;
mod copilot_activity_detection;
mod cursor_activity_detection;
mod gemini_activity_detection;
mod grok_activity_detection;
mod kimi_activity_detection;
mod opencode_activity_detection;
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
mod terminal_input_second_renderer;
mod warp_activity_detection;
mod webgl_atlas_font;

pub const FILES: &[(&str, &File)] = &[
    ("activity_in_the_program", &activity_in_the_program::FILE),
    (
        "agent_activity_special_modes",
        &agent_activity_special_modes::FILE,
    ),
    ("agent_session_resume", &agent_session_resume::FILE),
    ("agents_resume_whole", &agents_resume_whole::FILE),
    (
        "claude_activity_detection",
        &claude_activity_detection::FILE,
    ),
    ("claude_hook_path", &claude_hook_path::FILE),
    ("codex_activity_detection", &codex_activity_detection::FILE),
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
    (
        "opencode_activity_detection",
        &opencode_activity_detection::FILE,
    ),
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
    (
        "terminal_input_second_renderer",
        &terminal_input_second_renderer::FILE,
    ),
    ("warp_activity_detection", &warp_activity_detection::FILE),
    ("webgl_atlas_font", &webgl_atlas_font::FILE),
];
