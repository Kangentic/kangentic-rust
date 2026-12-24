//! This computer's files: [`Files`], and what this crate needs beyond it.

use std::fs::OpenOptions;
use std::io::{self, Write};

use kangentic_agent_common::files::{Files, SystemFiles};

#[cfg(test)]
mod memory;
#[cfg(test)]
pub use memory::MemoryDisk;

pub trait Disk: Files {
    /// `fs.writeFile(path, contents, { mode })`. The mode is for a file this makes, and counts on macOS and
    /// Linux only.
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()>;
}

impl Disk for SystemFiles {
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        with_mode(&mut options, mode);
        options.open(path)?.write_all(contents)
    }
}

#[cfg(unix)]
fn with_mode(options: &mut OpenOptions, mode: u32) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(mode);
}

#[cfg(not(unix))]
const fn with_mode(_options: &mut OpenOptions, _mode: u32) {}
