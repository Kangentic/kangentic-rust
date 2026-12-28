//! The process readers, one for each system.
//!
//! Each decides from a trait near the system's own calls, so all three compile and are tested on every
//! computer. [`system`] holds the calls themselves. What can end a process is a separate value from what
//! reads one, so code that only looks can be given nothing that ends.

pub mod darwin;
pub mod libproc;
pub mod linux;
pub mod system;
pub mod tool;
pub mod windows;

use super::scan::{KillStrength, ScannedProcess};

/// Tells a process to end, on macOS and Linux.
pub trait Signals {
    /// Sends `SIGTERM`, or `SIGKILL` to force it. Says whether it was sent. `is_it` says whether the process is still the one
    /// that is meant, and is asked while its number cannot go to another one.
    fn send(&self, pid: u32, strength: KillStrength, is_it: &dyn Fn() -> bool) -> bool;
}

/// It carries a tag that nobody cleared.
fn has_task_tag(scanned: &ScannedProcess) -> bool {
    scanned.tag.as_ref().is_some_and(|tag| !tag.is_empty())
}

/// The numbers of a record a system call filled in. `None` past its end.
fn bytes_at<const LENGTH: usize>(record: &[u8], offset: usize) -> Option<[u8; LENGTH]> {
    record.get(offset..)?.first_chunk().copied()
}

fn u32_at(record: &[u8], offset: usize) -> Option<u32> {
    bytes_at(record, offset).map(u32::from_le_bytes)
}

fn u64_at(record: &[u8], offset: usize) -> Option<u64> {
    bytes_at(record, offset).map(u64::from_le_bytes)
}

/// A port, which a socket keeps in network order.
fn port_at(record: &[u8], offset: usize) -> Option<u16> {
    bytes_at(record, offset).map(u16::from_be_bytes)
}
