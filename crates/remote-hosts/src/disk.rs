//! This computer's files: [`Files`], and what this crate needs beyond it.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};

use kangentic_agent_common::files::{Files, SystemFiles};

#[cfg(test)]
mod memory;
#[cfg(test)]
pub use memory::MemoryDisk;

pub trait Disk: Files {
    /// `fs.writeFile(path, contents, { mode })`. The mode is for a file this makes, and counts on macOS and
    /// Linux only.
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()>;
    /// `fs.open(path, 'r')`
    fn open_to_read(&self, path: &str) -> io::Result<Box<dyn DiskFile>>;
}

/// An open file, which closes when it is dropped.
pub trait DiskFile: Send {
    fn size(&mut self) -> io::Result<u64>;
    /// The bytes from `offset` on. Fewer than `length` only at the end of the file.
    fn read_at(&mut self, offset: u64, length: u64) -> io::Result<Vec<u8>>;
}

impl DiskFile for File {
    fn size(&mut self) -> io::Result<u64> {
        self.metadata().map(|metadata| metadata.len())
    }

    fn read_at(&mut self, offset: u64, length: u64) -> io::Result<Vec<u8>> {
        self.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        self.take(length).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

impl Disk for SystemFiles {
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        with_mode(&mut options, mode);
        options.open(path)?.write_all(contents)
    }

    fn open_to_read(&self, path: &str) -> io::Result<Box<dyn DiskFile>> {
        Ok(Box::new(File::open(path)?))
    }
}

#[cfg(unix)]
fn with_mode(options: &mut OpenOptions, mode: u32) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(mode);
}

#[cfg(not(unix))]
const fn with_mode(_options: &mut OpenOptions, _mode: u32) {}
