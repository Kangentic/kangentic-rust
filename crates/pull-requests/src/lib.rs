//! Pull requests: their state, checks and creation on each platform, and commit and push.
//!
//! Each platform is a [`PrConnector`]. It turns the platform's own words into the shared ones, so nothing
//! outside its module reads a platform's text.
//!
//! [`PrConnector`]: shared::connector::PrConnector

pub mod adapters;
pub mod git_actions;
pub mod identity;
mod js_text;
pub mod readiness_note;
pub mod shared;
#[cfg(test)]
mod test_support;

pub use shared::errors::PrError;
