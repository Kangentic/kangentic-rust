//! Pull requests: their state, checks and creation on each platform, and commit and push.
//!
//! Each platform is a [`PrConnector`]. It turns the platform's own words into the shared ones, so nothing
//! outside its module reads a platform's text.
//!
//! Everything may be called from any thread, but for [`agent_delivery`] and
//! [`DraftWriter`](git_actions::draft_text::DraftWriter). They use the agents, which live on one thread.
//!
//! [`PrConnector`]: shared::connector::PrConnector

pub mod adapters;
pub mod agent_delivery;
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
