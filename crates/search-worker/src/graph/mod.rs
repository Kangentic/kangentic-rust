//! The map of the conversations.
//!
//! - [`math`] turns the vectors of a conversation into one place, and [`neighbors`] finds what is close to it.
//! - [`labels`] cuts the map into regions and names them. [`region_names`] keeps the names that were made with the
//!   summaries of the tasks.
//! - [`coverage`] counts what of the conversations the index holds.
//! - [`projection`] builds a whole map, and [`service`] keeps the map of each project.
//! - [`stepwise`] runs long work in short slices.

pub mod coverage;
pub mod labels;
pub mod math;
pub mod neighbors;
pub mod projection;
pub mod region_names;
pub mod service;
pub mod stepwise;
