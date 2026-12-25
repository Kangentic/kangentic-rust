//! The artifact views, the language prompts and the first steps of a new user.
//!
//! A component has its original's name and stands in a module named after the original's file. The window hands
//! [`app::ArtifactsApp`] over once: the stores these screens read, and what other crates own.

pub mod app;
pub mod artifacts;
pub mod guest;
pub mod language;
pub mod messages;
pub mod onboarding;
mod page_state;
