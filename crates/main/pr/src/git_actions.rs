//! Commit, push, stage and create a pull request, for a task or a terminal.

pub mod action_target;
pub mod actions;
pub mod commit_and_push;
pub mod draft_prompt;
pub mod draft_text;
pub mod failure;
pub mod failure_message;
pub mod prompt_text;
pub mod run_git_captured;
pub mod stage_files;
#[cfg(test)]
mod tests;
