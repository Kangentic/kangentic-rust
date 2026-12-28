//! `src/main/agent/adapters/antigravity/`: Google's Antigravity CLI, `agy`.

mod adapter;
pub mod answer;
pub mod capabilities;
pub mod cleanup;
mod command;
pub mod data_paths;
pub mod hooks;
pub mod print;
pub mod session_text;
pub mod startup;
pub mod status;
mod store;
pub mod transcript;
pub mod trust;

pub use adapter::{AntigravityAdapter, OpenAnswerError};
pub use command::{AGY_SESSION_SETTINGS_FILE, CommandError};
pub use store::StoreQuestion;
