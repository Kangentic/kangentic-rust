//! Importing issues from Asana, Azure DevOps and Jira.
//!
//! Each module is one board: its adapter, its `URL_PARSER`, and the connection its dialog asks. What every
//! board shares, and what the app hands in, is `kangentic-boards-github-linear`.

mod answer;
pub mod asana;
pub mod azure_devops;
mod downloads;
pub mod jira;
mod js;
mod secret_file;
mod service;
#[cfg(test)]
mod testing;

pub use service::is_sign_in_refused;
