//! Small files that are written whole, the reads that can stand in the way of it, and the disk of a part that may look
//! only in the core's own folder.

mod open_reads;
mod own_files;
mod safe_write;

pub use open_reads::{FileReads, LocalReads, OpenReads};
pub use own_files::{OwnAttachments, OwnFiles};
pub use safe_write::{JsonDisk, JsonFiles, LocalJsonDisk, WriteOptions};
