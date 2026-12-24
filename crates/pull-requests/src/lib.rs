//! Pull requests: their state, checks and creation on each platform, and commit and push.
//!
//! Each platform is a [`PrConnector`]. It turns the platform's own words into the shared ones, so nothing
//! outside its module reads a platform's text.
//!
//! [`PrConnector`]: shared::connector::PrConnector

pub mod adapters;
pub mod failed_checks;
pub mod git_actions;
pub mod identity;
mod js_text;
pub mod link_reset;
pub mod linking;
pub mod promoted;
pub mod readiness_note;
pub mod refresh;
pub mod refresh_scheduler;
pub mod registry;
pub mod report;
pub mod shared;
mod task_patch;
#[cfg(test)]
mod test_support;

pub use shared::errors::PrError;
