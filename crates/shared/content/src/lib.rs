//! The shared rules for artifacts, automations, board prompts, error reports and shortcuts: the folders of
//! `src/shared/` with those names in the original.
//!
//! Each module is one file of the original. Where that file takes a translator, a function here takes the
//! [`Locale`](kangentic_i18n::Locale) to answer in.
//!
//! No files, no threads and no clock: the screens use this crate too.

mod js;
mod text_enum;

pub mod artifacts;
pub mod automations;
pub mod board;
pub mod error_reporting;
pub mod keybindings;
pub mod retrieval;
pub mod usage_stats;

#[cfg(test)]
mod samples;
