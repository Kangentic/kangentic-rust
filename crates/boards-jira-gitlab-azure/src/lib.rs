//! Importing issues from Asana.
//!
//! Each module is one board: its adapter, its `URL_PARSER`, and the connection its dialog asks. What every
//! board shares, and what the app hands in, is `kangentic-boards-github-linear`.

mod answer;
pub mod asana;
mod js;
mod secret_file;
#[cfg(test)]
mod testing;
