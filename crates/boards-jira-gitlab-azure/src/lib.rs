//! Importing issues from Asana and Azure DevOps.
//!
//! Each module is one board: its adapter, its `URL_PARSER`, and the connection its dialog asks. What every
//! board shares, and what the app hands in, is `kangentic-boards-github-linear`.

mod answer;
pub mod asana;
pub mod azure_devops;
mod downloads;
mod js;
mod secret_file;
#[cfg(test)]
mod testing;
