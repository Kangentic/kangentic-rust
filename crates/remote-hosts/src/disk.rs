//! This computer's files: [`Files`], and what this crate needs beyond it.

use std::fs::{DirBuilder, File, OpenOptions};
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
    /// `fs.appendFile(path, contents, { mode })`. The mode counts as it does in [`Disk::write_with_mode`].
    fn append_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()>;
    /// `fs.mkdir(path, { recursive: true, mode: 0o700 })`: every folder it makes is this user's only.
    fn create_private_directories(&self, path: &str) -> io::Result<()>;
    /// `fs.open(path, 'r')`
    fn open_to_read(&self, path: &str) -> io::Result<Box<dyn DiskFile>>;
    /// `fs.open(path, 'r+')`. With `create` a file that is not there is made.
    fn open_to_write(&self, path: &str, create: bool) -> io::Result<Box<dyn WritableFile>>;
}

/// A file open for writes at any place in it, which closes when it is dropped.
pub trait WritableFile: Send {
    fn size(&mut self) -> io::Result<u64>;
    /// `ftruncate(file, 0)`
    fn empty(&mut self) -> io::Result<()>;
    /// Past the end of the file, what lies between is zeros.
    fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()>;
}

impl WritableFile for File {
    fn size(&mut self) -> io::Result<u64> {
        self.metadata().map(|metadata| metadata.len())
    }

    fn empty(&mut self) -> io::Result<()> {
        self.set_len(0)
    }

    fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        self.seek(SeekFrom::Start(offset))?;
        self.write_all(bytes)
    }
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

    fn append_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        with_mode(&mut options, mode);
        options.open(path)?.write_all(contents)
    }

    fn create_private_directories(&self, path: &str) -> io::Result<()> {
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.recursive(true).create(path)
    }

    fn open_to_read(&self, path: &str) -> io::Result<Box<dyn DiskFile>> {
        Ok(Box::new(File::open(path)?))
    }

    fn open_to_write(&self, path: &str, create: bool) -> io::Result<Box<dyn WritableFile>> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(create).truncate(false);
        Ok(Box::new(options.open(path)?))
    }
}

#[cfg(unix)]
fn with_mode(options: &mut OpenOptions, mode: u32) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(mode);
}

#[cfg(not(unix))]
const fn with_mode(_options: &mut OpenOptions, _mode: u32) {}
