//! The host's disk, behind a trait: the helper's rules take it, and a test passes one in memory.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::RemoteError;
use crate::node_error::{file_error, two_file_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    File,
    Folder,
    Link,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileFacts {
    pub kind: FileKind,
    pub size: u64,
    /// Milliseconds since 1970, with the fraction the disk keeps.
    pub modified_ms: f64,
    /// The disk and the file's number on it: another file under the same name has another one.
    pub identity: (u64, u64),
    /// The permission bits.
    pub mode: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    pub name: String,
    pub kind: FileKind,
}

/// A file held open, so what is read is one file even when another takes its name.
pub trait OpenHostFile: Send {
    /// # Errors
    /// When the file's facts cannot be read.
    fn facts(&self) -> Result<FileFacts, RemoteError>;

    /// Up to `length` bytes from `offset`, and none at the end of the file.
    ///
    /// # Errors
    /// When the file cannot be read.
    fn read(&mut self, offset: u64, length: usize) -> Result<Vec<u8>, RemoteError>;
}

/// What the helper does on the host's disk, and its clock. Every error has Node's code and words.
///
/// The calls block, so they run on a blocking thread.
#[expect(
    clippy::missing_errors_doc,
    reason = "each one fails when the disk refuses the call it is named after"
)]
pub trait HostFiles: Send + Sync {
    /// Milliseconds since 1970.
    fn now_ms(&self) -> f64;
    /// Facts of the file a link leads to.
    fn facts(&self, path: &str) -> Result<FileFacts, RemoteError>;
    /// Facts of the link itself.
    fn link_facts(&self, path: &str) -> Result<FileFacts, RemoteError>;
    fn access(&self, path: &str) -> Result<(), RemoteError>;
    /// The path with every link in it followed.
    fn real_path(&self, path: &str) -> Result<String, RemoteError>;
    fn read(&self, path: &str) -> Result<Vec<u8>, RemoteError>;
    fn open(&self, path: &str) -> Result<Box<dyn OpenHostFile>, RemoteError>;
    fn read_folder(&self, path: &str) -> Result<Vec<FolderEntry>, RemoteError>;
    /// Write the whole file. `mode` is for a file this makes.
    fn write(&self, path: &str, bytes: &[u8], mode: u32) -> Result<(), RemoteError>;
    fn set_mode(&self, path: &str, mode: u32) -> Result<(), RemoteError>;
    fn rename(&self, from: &str, to: &str) -> Result<(), RemoteError>;
    /// Give the file a second name, which fails when that name is taken.
    fn hard_link(&self, from: &str, to: &str) -> Result<(), RemoteError>;
    fn make_folder(&self, path: &str) -> Result<(), RemoteError>;
    fn make_folders(&self, path: &str) -> Result<(), RemoteError>;
    fn remove_folder(&self, path: &str) -> Result<(), RemoteError>;
    fn remove_file(&self, path: &str) -> Result<(), RemoteError>;
    /// Remove a file or a folder with everything in it. One that is not there is no error.
    fn remove_all(&self, path: &str) -> Result<(), RemoteError>;
}

/// Do blocking work on the disk without holding up the runtime.
pub(crate) async fn on_disk<T: Send + 'static>(
    files: &Arc<dyn HostFiles>,
    work: impl FnOnce(&dyn HostFiles) -> T + Send + 'static,
) -> T {
    let files = Arc::clone(files);
    match tokio::task::spawn_blocking(move || work(&*files)).await {
        Ok(answer) => answer,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // The runtime is shutting down, so nothing waits for this any more.
            Err(_) => std::future::pending().await,
        },
    }
}

/// The real disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct Disk;

impl HostFiles for Disk {
    fn now_ms(&self) -> f64 {
        milliseconds(SystemTime::now())
    }

    fn facts(&self, path: &str) -> Result<FileFacts, RemoteError> {
        let facts = fs::metadata(path).map_err(|error| file_error(&error, "stat", Some(path)))?;
        Ok(facts_of(&facts))
    }

    fn link_facts(&self, path: &str) -> Result<FileFacts, RemoteError> {
        let facts =
            fs::symlink_metadata(path).map_err(|error| file_error(&error, "lstat", Some(path)))?;
        Ok(facts_of(&facts))
    }

    fn access(&self, path: &str) -> Result<(), RemoteError> {
        fs::metadata(path)
            .map(drop)
            .map_err(|error| file_error(&error, "access", Some(path)))
    }

    fn real_path(&self, path: &str) -> Result<String, RemoteError> {
        let real =
            fs::canonicalize(path).map_err(|error| file_error(&error, "realpath", Some(path)))?;
        Ok(real.to_string_lossy().into_owned())
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, RemoteError> {
        let mut file =
            fs::File::open(path).map_err(|error| file_error(&error, "open", Some(path)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|error| file_error(&error, "read", None))?;
        Ok(bytes)
    }

    fn open(&self, path: &str) -> Result<Box<dyn OpenHostFile>, RemoteError> {
        let file = fs::File::open(path).map_err(|error| file_error(&error, "open", Some(path)))?;
        Ok(Box::new(file))
    }

    fn read_folder(&self, path: &str) -> Result<Vec<FolderEntry>, RemoteError> {
        let failed = |error: io::Error| file_error(&error, "scandir", Some(path));
        let entries: Result<Vec<FolderEntry>, RemoteError> = fs::read_dir(path)
            .map_err(failed)?
            .map(|entry| {
                let entry = entry.map_err(failed)?;
                Ok(FolderEntry {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    kind: entry.file_type().map_or(FileKind::Other, kind_of),
                })
            })
            .collect();
        let mut entries = entries?;
        // Node's own order on Linux, by the bytes of the names.
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(entries)
    }

    fn write(&self, path: &str, bytes: &[u8], mode: u32) -> Result<(), RemoteError> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        with_mode(&mut options, mode);
        let mut file = options
            .open(path)
            .map_err(|error| file_error(&error, "open", Some(path)))?;
        file.write_all(bytes)
            .map_err(|error| file_error(&error, "write", None))
    }

    fn set_mode(&self, path: &str, mode: u32) -> Result<(), RemoteError> {
        set_mode(path, mode).map_err(|error| file_error(&error, "chmod", Some(path)))
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), RemoteError> {
        fs::rename(from, to).map_err(|error| two_file_error(&error, "rename", from, to))
    }

    fn hard_link(&self, from: &str, to: &str) -> Result<(), RemoteError> {
        fs::hard_link(from, to).map_err(|error| two_file_error(&error, "link", from, to))
    }

    fn make_folder(&self, path: &str) -> Result<(), RemoteError> {
        fs::create_dir(path).map_err(|error| file_error(&error, "mkdir", Some(path)))
    }

    fn make_folders(&self, path: &str) -> Result<(), RemoteError> {
        fs::create_dir_all(path).map_err(|error| file_error(&error, "mkdir", Some(path)))
    }

    fn remove_folder(&self, path: &str) -> Result<(), RemoteError> {
        fs::remove_dir(path).map_err(|error| file_error(&error, "rmdir", Some(path)))
    }

    fn remove_file(&self, path: &str) -> Result<(), RemoteError> {
        fs::remove_file(path).map_err(|error| file_error(&error, "unlink", Some(path)))
    }

    fn remove_all(&self, path: &str) -> Result<(), RemoteError> {
        let removed = match fs::symlink_metadata(path) {
            Ok(facts) if facts.is_dir() => fs::remove_dir_all(path),
            Ok(_) => fs::remove_file(path),
            Err(error) => Err(error),
        };
        match removed {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(file_error(&error, "rm", Some(path)))
            }
            _ => Ok(()),
        }
    }
}

impl OpenHostFile for fs::File {
    fn facts(&self) -> Result<FileFacts, RemoteError> {
        let facts = self
            .metadata()
            .map_err(|error| file_error(&error, "fstat", None))?;
        Ok(facts_of(&facts))
    }

    fn read(&mut self, offset: u64, length: usize) -> Result<Vec<u8>, RemoteError> {
        let mut bytes = vec![0; length];
        let read = self
            .seek(SeekFrom::Start(offset))
            .and_then(|_| Read::read(self, &mut bytes))
            .map_err(|error| file_error(&error, "read", None))?;
        bytes.truncate(read);
        Ok(bytes)
    }
}

fn facts_of(facts: &fs::Metadata) -> FileFacts {
    FileFacts {
        kind: kind_of(facts.file_type()),
        size: facts.len(),
        modified_ms: facts.modified().map_or(0.0, milliseconds),
        identity: identity_of(facts),
        mode: mode_of(facts),
    }
}

fn kind_of(kind: fs::FileType) -> FileKind {
    if kind.is_symlink() {
        FileKind::Link
    } else if kind.is_dir() {
        FileKind::Folder
    } else if kind.is_file() {
        FileKind::File
    } else {
        FileKind::Other
    }
}

fn milliseconds(time: SystemTime) -> f64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs_f64() * 1000.0,
        Err(before) => -before.duration().as_secs_f64() * 1000.0,
    }
}

#[cfg(unix)]
fn identity_of(facts: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (facts.dev(), facts.ino())
}

#[cfg(unix)]
fn mode_of(facts: &fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    facts.mode() & 0o777
}

#[cfg(unix)]
fn with_mode(options: &mut fs::OpenOptions, mode: u32) {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(mode);
}

#[cfg(unix)]
fn set_mode(path: &str, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

// The helper runs on Linux only. This half is here so the crate, and its tests, build on Windows.
#[cfg(not(unix))]
const fn identity_of(_facts: &fs::Metadata) -> (u64, u64) {
    (0, 0)
}

#[cfg(not(unix))]
const fn mode_of(_facts: &fs::Metadata) -> u32 {
    0o666
}

#[cfg(not(unix))]
const fn with_mode(_options: &mut fs::OpenOptions, _mode: u32) {}

#[cfg(not(unix))]
#[expect(clippy::unnecessary_wraps, reason = "the Unix half can fail")]
const fn set_mode(_path: &str, _mode: u32) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    #[tokio::test]
    #[should_panic(expected = "the disk work broke")]
    async fn a_panic_in_disk_work_reaches_whoever_asked() {
        let files: Arc<dyn HostFiles> = Arc::new(Disk);
        on_disk(&files, |_| panic!("the disk work broke")).await
    }

    #[test]
    fn disk_work_of_a_helper_that_ends_never_answers() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let ended = runtime.handle().clone();
        drop(runtime);
        let _inside = ended.enter();
        let files: Arc<dyn HostFiles> = Arc::new(Disk);
        let mut work = pin!(on_disk(&files, |files| files.now_ms()));
        let polled = work.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert_eq!(polled, Poll::Pending);
    }
}
