//! Files a phone sends in pieces, kept on this computer until they are pasted into a session or stored on a
//! task.
//!
//! Bytes come in and nothing is read back. The phone never names a path: a file goes into a folder of its
//! own in the project's `.kangentic/uploads/`, under a name made safe here.

pub mod files;
pub mod names;
pub mod paste;
pub mod resolve;
pub mod store;
pub mod sweep;
