//! This computer's files: [`Files`], and what this crate needs beyond it.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::files::{EntryKind, Files, SystemFiles};

use crate::blocking;
use crate::error::{HostError, Result};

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

/// Why `fs.readFile(path)` failed, in Node's words. Node opens a folder too, so there it is the read that fails.
pub(crate) fn read_error(disk: &dyn Disk, error: &io::Error, path: &str) -> HostError {
    match disk.stat(path) {
        Ok(stat) if stat.kind == EntryKind::Directory => {
            HostError::open_file(&io::ErrorKind::IsADirectory.into(), "read")
        }
        _ => HostError::file(error, "open", path),
    }
}

/// `fs.rm(path, { recursive: true, force: true, maxRetries: 3, retryDelay: 200 })`
pub(crate) async fn remove_tree_patiently(disk: &Arc<dyn Disk>, path: &str) -> Result<()> {
    const HELD: [&str; 5] = ["EBUSY", "EMFILE", "ENFILE", "ENOTEMPTY", "EPERM"];
    let mut retry = 0;
    loop {
        let (now, asked) = (disk.clone(), path.to_owned());
        let removed = blocking(move || now.remove_tree(&asked)).await;
        let Err(error) = removed.map_err(|error| HostError::file(&error, "rm", path)) else {
            return Ok(());
        };
        retry += 1;
        if retry > 3 || !error.code().is_some_and(|code| HELD.contains(&code)) {
            return Err(error);
        }
        tokio::time::sleep(Duration::from_millis(200 * retry)).await;
    }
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
        options
            .read(true)
            .write(true)
            .create(create)
            .truncate(false);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys of a host lie in these folders.
    #[test]
    fn a_private_folder_is_made_with_those_above_it_for_its_owner_alone() {
        let folder = tempfile::tempdir().unwrap();
        let above = folder.path().join("ssh");
        let deepest = above.join("host-1");
        let path = deepest.to_str().unwrap();
        SystemFiles.create_private_directories(path).unwrap();
        SystemFiles.create_private_directories(path).unwrap();
        assert!(deepest.is_dir());
        #[cfg(unix)]
        for made in [&above, &deepest] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(made).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", made.display());
        }
    }

    /// Node waits 200, 400 and 600 ms, and gives up at the fourth refusal.
    #[tokio::test(start_paused = true)]
    async fn a_folder_that_is_held_gets_three_more_tries() {
        for (held, waited, is_gone) in [(0, 0, true), (3, 1200, true), (4, 1200, false)] {
            let memory = Arc::new(MemoryDisk::default());
            memory.create_directories("/a/b").unwrap();
            memory.hold("/a", held);
            let (disk, began) = (memory.clone() as Arc<dyn Disk>, tokio::time::Instant::now());
            let removed = remove_tree_patiently(&disk, "/a").await;
            assert_eq!(removed.is_ok(), is_gone);
            assert_eq!(memory.exists("/a/b"), !is_gone);
            assert_eq!(began.elapsed(), Duration::from_millis(waited));
        }
    }
}
