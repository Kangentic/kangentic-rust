//! Small files that are written whole, and the reads that can stand in the way of it.

mod open_reads;
mod safe_write;

pub use open_reads::{FileReads, LocalReads, OpenReads};
pub use safe_write::{JsonDisk, JsonFiles, LocalJsonDisk, WriteOptions};
