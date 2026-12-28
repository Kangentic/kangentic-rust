//! What each thing a phone may ask for does.

mod after_answer;
pub mod answer_permission_prompt;
pub mod board_tool;
pub mod board_tool_allowlist;
pub mod command_terminal;
pub mod interactive_terminal;
pub mod known_project;
pub mod move_task;
pub mod move_unsaved_work;
pub mod pause_session;
pub mod permission_prompt_id;
pub mod project_color;
pub mod pull_request_checks;
pub mod read_board;
pub mod read_diff;
pub mod read_stream;
pub mod register;
pub mod register_push;
pub mod send_event;
pub mod send_user_message;
pub mod session_refusals;
pub mod start_session;
pub mod terminal_size_guard;
pub mod transcript_sync;
pub mod upload_attachment;
pub mod wire_mappers;
pub mod workflow_wire;
