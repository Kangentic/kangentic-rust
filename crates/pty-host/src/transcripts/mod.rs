//! Where the text of each session goes: into the database of its project.
//!
//! A lock or a slow disk can hold up a database for seconds, so [`worker`] writes on a thread of its own.
//! [`sink`] hands the text over, and [`store`] is what writes it.

pub mod sink;
pub mod store;
pub mod worker;
