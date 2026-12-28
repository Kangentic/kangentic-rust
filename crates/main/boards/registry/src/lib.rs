//! Every board that issues are imported from, and the daily renewal of their sign-ins.

pub mod board_registry;
pub mod boards;
#[cfg(test)]
#[path = "../../adapters/import-script/src/fake_scripts.rs"]
mod fake_scripts;
pub mod sign_in_keep_alive;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../shared/src/testing.rs"]
mod testing;

// The modules name these as `crate::error`.
use kangentic_boards_github_issues as github;
use kangentic_boards_import_script as import_script;
use kangentic_boards_linear as linear;
use kangentic_boards_obsidian as obsidian;
use kangentic_boards_shared::{error, outside, shared};
use kangentic_boards_trello as trello;
