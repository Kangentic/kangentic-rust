//! The prompts saved on a board.

mod icons;
mod send;
mod store;
mod template;

pub use icons::{ICON_NAME_MAX_CHARS, closest_icon_names, is_known_icon_name};
pub use send::{
    BOARD_PROMPT_SUBMIT_SOURCE, HeldPrompt, PasteFailure, ProjectContext, PromptSendError,
    PromptSendHost, TaskSendTarget, resolve_saved_prompt_message,
    send_board_prompt_to_command_terminal, send_board_prompt_to_task,
};
pub use store::{
    PromptFilesHost, RawPromptEntries, apply_project_board_prompt_change, read_project_prompt_files,
};
pub use template::{
    PromptProject, PromptVarsHost, VarsFailure, interpolate_prompt_for_task,
    interpolate_prompt_without_task, prompt_template_vars_for_task,
};
