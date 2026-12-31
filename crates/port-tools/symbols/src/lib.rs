//! The files that turn the addresses of a crash into names and lines, for whoever builds a release.
//!
//! A program that people install has no names in it. [`take::take`] puts what has them into a folder beside the build,
//! [`list::check`] fails when one is missing or belongs to another build, and [`report::name_all`] reads a report with them.

pub mod dump;
pub mod error;
pub mod first;
pub mod linker_map;
pub mod list;
pub mod number;
pub mod page;
pub mod report;
pub mod take;
pub mod whole;
