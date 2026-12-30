//! Settings files, `kangentic.json`, the open databases, and the power holds of Kangentic 0.74.0.
//!
//! - [`config`] is where the app keeps its data and its settings ([`AppPaths`](config::AppPaths)).
//! - [`databases`] keeps the connections of this process ([`Databases`](databases::Databases)), and says what
//!   happens when one does not open.
//! - [`platform`] is what it asks of the operating system while agents run.
//! - [`paused_tasks`] lists the paused cards of every project.
//! - [`outside`] and [`disk`] are the traits the rest of the app fills in.

pub mod config;
pub mod databases;
pub mod disk;
pub mod outside;
pub mod paused_tasks;
pub mod platform;

#[cfg(test)]
mod fakes;
#[cfg(test)]
#[path = "../../boards/shared/src/testing_log.rs"]
mod testing_log;
