//! What the app asks of files on the host. None of it reaches outside the user's home folder.
//!
//! These calls block, so they run on a blocking thread.

use std::sync::atomic::{AtomicU64, Ordering};

use super::host_files::{FileKind, HostFiles};
use crate::error::RemoteError;
use crate::host_path::{folder_of, is_absolute, is_beneath, resolve};
use crate::protocol::messages::{
    HostFileWrite, HostWriteResult, PathPresence, ReadFileParams, ReadFileResult,
    RemoveEmptyDirectoriesResult, RemoveFilesParams, RemoveFilesResult, WriteFilesParams,
};

/// The most of a file that is read at once.
const MAX_READ_BYTES: usize = 1_000_000;
/// Owner read and write.
const DEFAULT_MODE: u32 = 0o600;
/// How a file system that has no hard links refuses one.
const HARD_LINK_UNSUPPORTED_CODES: [&str; 4] = ["EPERM", "ENOTSUP", "EOPNOTSUPP", "ENOSYS"];

/// The user's home folder on this host.
pub struct Home {
    folder: String,
    process_id: u32,
    staged: AtomicU64,
}

impl Home {
    /// `folder` is absolute.
    #[must_use]
    pub fn new(folder: &str, process_id: u32) -> Self {
        Self {
            folder: resolve("/", folder),
            process_id,
            staged: AtomicU64::new(0),
        }
    }

    #[must_use]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The path, resolved.
    ///
    /// # Errors
    /// When it is relative or leads outside the home folder.
    pub fn path(&self, requested: &str) -> Result<String, RemoteError> {
        let resolved = resolve("/", requested);
        if is_absolute(requested) && is_beneath(&self.folder, &resolved) {
            return Ok(resolved);
        }
        Err(RemoteError::new(format!(
            "{requested} is not inside the home folder of this host, so it was not touched"
        )))
    }

    /// # Errors
    /// When one of them is no path in the home folder.
    pub fn paths(&self, requested: &[String]) -> Result<Vec<String>, RemoteError> {
        requested.iter().map(|path| self.path(path)).collect()
    }

    /// Write files, each whole or not at all. Every path is checked before anything is written.
    ///
    /// # Errors
    /// When a path is refused or the disk refuses a write. The files before that one stay written.
    pub fn write_files(
        &self,
        files: &dyn HostFiles,
        request: &WriteFilesParams,
    ) -> Result<HostWriteResult, RemoteError> {
        let targets = request
            .files
            .iter()
            .map(|file| self.path(&file.path))
            .collect::<Result<Vec<_>, _>>()?;
        for folder in self.paths(request.directories.as_deref().unwrap_or_default())? {
            files.make_folders(&folder)?;
        }
        let mut conflicts = Vec::new();
        let mut written = 0;
        for (file, target) in request.files.iter().zip(targets) {
            if self.write_file(files, file, target)? {
                written += 1;
            } else {
                conflicts.push(file.path.clone());
            }
        }
        Ok(HostWriteResult {
            written,
            conflicts: Some(conflicts).filter(|conflicts| !conflicts.is_empty()),
        })
    }

    /// `false` when the file is not as the request expects it.
    fn write_file(
        &self,
        files: &dyn HostFiles,
        file: &HostFileWrite,
        requested: String,
    ) -> Result<bool, RemoteError> {
        let must_be_new = file.expect == Some(None);
        let target = if must_be_new {
            requested
        } else {
            self.follow_link(files, requested)
        };
        files.make_folders(folder_of(&target))?;
        let mode = mode_to_write(files, &target, file);
        let staged = self.staged.fetch_add(1, Ordering::Relaxed) + 1;
        let staging = format!("{target}.{}.{staged}.tmp", self.process_id);
        let written = files
            .write(&staging, file.content.as_bytes(), mode)
            .and_then(|()| files.set_mode(&staging, mode))
            .and_then(|()| match &file.expect {
                Some(None) => put_new(files, &staging, &target),
                Some(expected) if current_text(files, &target)? != *expected => Ok(false),
                _ => files.rename(&staging, &target).map(|()| true),
            });
        if must_be_new || !matches!(written, Ok(true)) {
            // A file left here is only clutter, and what happened to the write is the answer.
            let _ = files.remove_file(&staging);
        }
        written
    }

    /// Where a link in the home folder leads, when that is in the home folder too. So a file that is a link into
    /// the user's own dotfiles stays one.
    fn follow_link(&self, files: &dyn HostFiles, target: String) -> String {
        let leads_to = || {
            let facts = files.link_facts(&target).ok()?;
            if facts.kind != FileKind::Link {
                return None;
            }
            let real = files.real_path(&target).ok()?;
            let home = files.real_path(&self.folder).ok()?;
            is_beneath(&home, &real).then_some(real)
        };
        leads_to().unwrap_or(target)
    }

    /// Read the start of a file.
    ///
    /// # Errors
    /// When the path is refused or the file cannot be read. One that is not there is an answer.
    pub fn read_file(
        &self,
        files: &dyn HostFiles,
        request: &ReadFileParams,
    ) -> Result<ReadFileResult, RemoteError> {
        let target = self.path(&request.path)?;
        let bytes = match files.read(&target) {
            Err(error) if error.has_code("ENOENT") => {
                return Ok(ReadFileResult {
                    exists: false,
                    content: None,
                });
            }
            bytes => bytes?,
        };
        let limit = request.max_bytes.map_or(MAX_READ_BYTES as f64, |limit| {
            limit.get().min(MAX_READ_BYTES as f64)
        });
        let limit = cut_at(limit, bytes.len()).min(bytes.len());
        Ok(ReadFileResult {
            exists: true,
            content: Some(String::from_utf8_lossy(&bytes[..limit]).into_owned()),
        })
    }

    /// Remove files, those with an expected text only while they hold it.
    ///
    /// # Errors
    /// When a path is refused or is a folder, before anything is removed, or when the disk refuses.
    pub fn remove_files(
        &self,
        files: &dyn HostFiles,
        request: &RemoveFilesParams,
    ) -> Result<RemoveFilesResult, RemoteError> {
        let targets = self.paths(&request.paths)?;
        for target in &targets {
            match files.link_facts(target) {
                Ok(facts) if facts.kind == FileKind::Folder => {
                    return Err(RemoteError::new(format!(
                        "{target} is a folder, and only files are removed here"
                    )));
                }
                Err(error) if !error.has_code("ENOENT") => return Err(error),
                _ => {}
            }
        }
        let mut conflicts = Vec::new();
        let mut removed = 0;
        for (path, target) in request.paths.iter().zip(&targets) {
            let expected = request.expect.as_ref().and_then(|expect| expect.get(path));
            if let Some(expected) = expected
                && current_text(files, target)?.as_ref() != Some(expected)
            {
                conflicts.push(path.clone());
                continue;
            }
            match files.remove_file(target) {
                Ok(()) => removed += 1,
                Err(error) if error.has_code("ENOENT") => {}
                Err(error) => return Err(error),
            }
        }
        Ok(RemoveFilesResult {
            removed,
            conflicts: Some(conflicts).filter(|conflicts| !conflicts.is_empty()),
        })
    }

    /// Remove folders that hold nothing, and leave the others.
    ///
    /// # Errors
    /// When a path is refused, before anything is removed, or when the disk refuses.
    pub fn remove_empty_folders(
        &self,
        files: &dyn HostFiles,
        paths: &[String],
    ) -> Result<RemoveEmptyDirectoriesResult, RemoteError> {
        let mut removed = 0;
        for target in self.paths(paths)? {
            match files.remove_folder(&target) {
                Ok(()) => removed += 1,
                Err(error)
                    if ["ENOENT", "ENOTEMPTY", "EEXIST", "ENOTDIR"]
                        .iter()
                        .any(|code| error.has_code(code)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(RemoveEmptyDirectoriesResult { removed })
    }

    /// Whether something is at each path.
    ///
    /// # Errors
    /// When a path is refused, or cannot be looked at. That is never called absent.
    pub fn presence(
        &self,
        files: &dyn HostFiles,
        paths: &[String],
    ) -> Result<Vec<PathPresence>, RemoteError> {
        self.paths(paths)?
            .iter()
            .map(|path| match files.access(path) {
                Ok(()) => Ok(PathPresence::Present),
                Err(error) if error.has_code("ENOENT") => Ok(PathPresence::Absent),
                Err(error) => Err(error),
            })
            .collect()
    }
}

/// Where `buffer.subarray(0, limit)` ends: a limit below zero counts from the end.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a cast to a whole number stops at its ends, which is what is meant"
)]
fn cut_at(limit: f64, length: usize) -> usize {
    if limit < 0.0 {
        length.saturating_sub(-limit as usize)
    } else {
        limit as usize
    }
}

fn mode_to_write(files: &dyn HostFiles, target: &str, file: &HostFileWrite) -> u32 {
    let requested = file.mode.unwrap_or(DEFAULT_MODE);
    if file.keep_existing_mode != Some(true) {
        return requested;
    }
    files
        .facts(target)
        .map_or(requested, |facts| facts.mode & 0o777)
}

/// The file's text, or `None` when there is no file.
fn current_text(files: &dyn HostFiles, target: &str) -> Result<Option<String>, RemoteError> {
    match files.read(target) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.has_code("ENOENT") => Ok(None),
        Err(error) => Err(error),
    }
}

/// Give the staged file a name nothing has yet. A hard link is refused when something does, so no other
/// program's file is replaced between a look and a write.
fn put_new(files: &dyn HostFiles, staging: &str, target: &str) -> Result<bool, RemoteError> {
    let Err(error) = files.hard_link(staging, target) else {
        return Ok(true);
    };
    if error.has_code("EEXIST") {
        return Ok(false);
    }
    if !HARD_LINK_UNSUPPORTED_CODES
        .iter()
        .any(|code| error.has_code(code))
    {
        return Err(error);
    }
    match files.link_facts(target) {
        Ok(_) => Ok(false),
        Err(error) if error.has_code("ENOENT") => files.rename(staging, target).map(|()| true),
        Err(error) => Err(error),
    }
}
