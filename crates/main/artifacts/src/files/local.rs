//! A project's folder on this computer. A link in it never leads a read or a write out of it.

use std::io;
use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat, is_not_a_directory, is_not_found};
use kangentic_remote_hosts::disk::{Disk, DiskFile};
use kangentic_shared_content::artifacts::local_artifacts::ARTIFACTS_FOLDER;
use kangentic_shared_types::ValueLocation;

use super::{
    ArtifactCopySource, ArtifactDirEntry, ArtifactFs, ArtifactReadHandle, is_inside_root,
    map_in_batches, outside_folder,
};
use crate::blocking;
use crate::error::{Result, copy_failed, disk_failed, failed, open_file_failed, rename_failed};
use crate::outside::Machine;

/// Moves and deletes that wait for a file another program holds open for a moment. `git-worktrees` ports
/// the file both are in, and shows neither.
#[async_trait]
pub trait PatientDisk: Send + Sync {
    /// `retryTransient(() => fs.rename(from, to))`
    async fn rename(&self, from: &str, to: &str) -> io::Result<()>;
    /// `deleteTreeWithoutFollowingLinks(path, …)`. One that is not there is fine.
    async fn delete_tree(&self, path: &str) -> io::Result<()>;
}

/// This computer's disk, as the artifact files use it.
#[derive(Clone)]
pub struct LocalDisk {
    pub disk: Arc<dyn Disk>,
    pub patient: Arc<dyn PatientDisk>,
    pub platform: Platform,
    pub machine: Machine,
}

/// One folder under a project's `.kangentic/`.
#[derive(Clone)]
pub struct LocalArtifactFs {
    local: LocalDisk,
    folder: String,
    root: String,
}

fn is_missing(error: &io::Error) -> bool {
    is_not_found(error) || is_not_a_directory(error)
}

/// The names in a folder, in the order Node has them: by their bytes on macOS and Linux, and as the disk has them on
/// Windows.
pub(crate) fn sorted_names(
    disk: &dyn Disk,
    platform: Platform,
    folder: &str,
) -> io::Result<Vec<String>> {
    let mut names = disk.names_in(folder)?;
    if !platform.is_windows() {
        names.sort_unstable();
    }
    Ok(names)
}

/// `None` for what is not there.
fn unless_missing<T>(answer: io::Result<T>, call: &str, path: &str) -> Result<Option<T>> {
    match answer {
        Ok(value) => Ok(Some(value)),
        Err(error) if is_missing(&error) => Ok(None),
        Err(error) => Err(disk_failed(&error, call, path)),
    }
}

impl LocalArtifactFs {
    /// The artifacts of a project, or another folder beside them.
    #[must_use]
    pub fn new(local: LocalDisk, project_path: &str, folder: Option<&str>) -> Self {
        let folder = folder.unwrap_or(ARTIFACTS_FOLDER).to_owned();
        let root = local.platform.join(&[project_path, ".kangentic", &folder]);
        Self {
            local,
            folder,
            root,
        }
    }

    fn disk(&self) -> &dyn Disk {
        self.local.disk.as_ref()
    }

    fn guard(&self, target: &str) -> Result<()> {
        if is_inside_root(self.local.platform, &self.root, target) {
            return Ok(());
        }
        Err(outside_folder(
            &self.folder,
            self.local.platform.basename(target),
        ))
    }

    /// Refuses a path whose nearest folder that exists is, with its links resolved, outside the real root.
    fn guard_real_parent(&self, target: &str) -> Result<()> {
        let platform = self.local.platform;
        let Some(real_root) =
            unless_missing(self.disk().real_path(&self.root), "realpath", &self.root)?
        else {
            return Ok(());
        };
        let mut nearest = platform.dirname(target);
        loop {
            if let Some(real) =
                unless_missing(self.disk().real_path(&nearest), "realpath", &nearest)?
            {
                if platform.relative(&real_root, &real).is_empty()
                    || is_inside_root(platform, &real_root, &real)
                {
                    return Ok(());
                }
                break;
            }
            let parent = platform.dirname(&nearest);
            if parent == nearest {
                break;
            }
            nearest = parent;
        }
        Err(failed(&format!(
            "Refused a path that leads out of the {} folder: {}",
            self.folder,
            platform.basename(target)
        )))
    }

    /// `readdir(folder)`. Node sorts the names by their bytes on macOS and Linux.
    fn names_in(&self, folder: &str) -> io::Result<Vec<String>> {
        sorted_names(self.disk(), self.local.platform, folder)
    }

    fn bytes_under(&self, folder_path: &str) -> Result<u64> {
        let names = unless_missing(self.names_in(folder_path), "scandir", folder_path)?;
        let mut total = 0;
        for name in names.unwrap_or_default() {
            let path = self.join(&[folder_path, &name]);
            let stat = self
                .disk()
                .link_stat(&path)
                .map_err(|error| disk_failed(&error, "lstat", &path))?;
            total += match stat.kind {
                EntryKind::Directory => self.bytes_under(&path)?,
                EntryKind::File => stat.size,
                EntryKind::Link | EntryKind::Other => 0,
            };
        }
        Ok(total)
    }

    /// `real_root` keeps where the root really is for the files that are read together. To resolve it takes
    /// as long as to read a small file.
    fn plain_file_inside(
        &self,
        file_path: &str,
        real_root: &OnceLock<String>,
    ) -> Result<Option<FileStat>> {
        self.guard(file_path)?;
        let Some(stat) = unless_missing(self.disk().link_stat(file_path), "lstat", file_path)?
        else {
            return Ok(None);
        };
        if stat.kind != EntryKind::File {
            return Ok(None);
        }
        let real_root = match real_root.get() {
            Some(known) => known,
            None => {
                match unless_missing(self.disk().real_path(&self.root), "realpath", &self.root)? {
                    Some(found) => real_root.get_or_init(|| found),
                    None => return Ok(None),
                }
            }
        };
        let Some(real_file) =
            unless_missing(self.disk().real_path(file_path), "realpath", file_path)?
        else {
            return Ok(None);
        };
        let is_inside =
            |real_root: &str| is_inside_root(self.local.platform, real_root, &real_file);
        if is_inside(real_root) {
            return Ok(Some(stat));
        }
        // The folder can be another one since the first of the files was read. The original asks for each file.
        let now = unless_missing(self.disk().real_path(&self.root), "realpath", &self.root)?;
        Ok(now.is_some_and(|now| is_inside(&now)).then_some(stat))
    }

    fn read_inside(
        &self,
        file_path: &str,
        max_bytes: u64,
        real_root: &OnceLock<String>,
    ) -> Result<Option<Vec<u8>>> {
        let Some(stat) = self.plain_file_inside(file_path, real_root)? else {
            return Ok(None);
        };
        if stat.size > max_bytes {
            let name = self.local.platform.basename(file_path);
            return Err(failed(&format!(
                "{name} is {} bytes, over the {max_bytes}-byte limit.",
                stat.size
            )));
        }
        unless_missing(self.disk().read(file_path), "open", file_path)
    }

    fn make_folder_of(&self, path: &str) -> Result<()> {
        let folder = self.local.platform.dirname(path);
        self.disk()
            .create_directories(&folder)
            .map_err(|error| disk_failed(&error, "mkdir", &folder))
    }

    /// Writes beside the file first, so nobody reads half of it.
    async fn write_through_staging<T: Send + 'static>(
        &self,
        file_path: &str,
        write: impl FnOnce(&dyn Disk, &str) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.guard(file_path)?;
        let staging = format!("{file_path}.{}.tmp", self.local.machine.random_hex::<4>()?);
        let (this, target) = (self.clone(), file_path.to_owned());
        blocking(move || {
            this.guard_real_parent(&target)?;
            this.make_folder_of(&target)
        })
        .await?;
        let (this, path) = (self.clone(), staging.clone());
        let mut written = blocking(move || write(this.disk(), &path)).await;
        if written.is_ok()
            && let Err(error) = self.local.patient.rename(&staging, file_path).await
        {
            written = Err(rename_failed(&error, &staging, file_path));
        }
        if written.is_err() {
            let disk = self.local.disk.clone();
            // The write failed already, and that is what the caller hears.
            let _ = blocking(move || {
                // A part that stays goes with its folder.
                let _ = disk.remove_file(&staging);
                Ok(())
            })
            .await;
        }
        written
    }
}

struct OpenFile {
    file: Arc<Mutex<Box<dyn DiskFile>>>,
    size: u64,
    modified_ms: f64,
}

#[async_trait]
impl ArtifactReadHandle for OpenFile {
    fn size(&self) -> u64 {
        self.size
    }

    fn modified_ms(&self) -> Option<f64> {
        Some(self.modified_ms)
    }

    async fn read(&self, start: u64, length: u64) -> Result<Vec<u8>> {
        let span = length.min(self.size.saturating_sub(start));
        let file = self.file.clone();
        blocking(move || {
            crate::lock(&file)
                .read_at(start, span)
                .map_err(|error| open_file_failed(&error, "read"))
        })
        .await
    }
}

#[async_trait]
impl ArtifactFs for LocalArtifactFs {
    fn location(&self) -> ValueLocation {
        ValueLocation::Local
    }

    fn root(&self) -> &str {
        &self.root
    }

    fn join(&self, parts: &[&str]) -> String {
        self.local.platform.join(parts)
    }

    async fn read_file(&self, file_path: &str, max_bytes: u64) -> Result<Option<Vec<u8>>> {
        let (this, path) = (self.clone(), file_path.to_owned());
        blocking(move || this.read_inside(&path, max_bytes, &OnceLock::new())).await
    }

    async fn read_files(
        &self,
        file_paths: &[String],
        max_bytes: u64,
        limit: usize,
    ) -> Result<Vec<Option<Vec<u8>>>> {
        let real_root = Arc::new(OnceLock::new());
        let read = |path: &String| {
            let (this, path, real_root) = (self.clone(), path.clone(), real_root.clone());
            blocking(move || this.read_inside(&path, max_bytes, &real_root))
        };
        map_in_batches(file_paths, limit, read).await
    }

    async fn open_read(&self, file_path: &str) -> Result<Option<Arc<dyn ArtifactReadHandle>>> {
        let (this, path) = (self.clone(), file_path.to_owned());
        blocking(move || {
            let Some(stat) = this.plain_file_inside(&path, &OnceLock::new())? else {
                return Ok(None);
            };
            let Some(mut file) = unless_missing(this.disk().open_to_read(&path), "open", &path)?
            else {
                return Ok(None);
            };
            let size = file
                .size()
                .map_err(|error| open_file_failed(&error, "fstat"))?;
            #[expect(
                clippy::cast_precision_loss,
                reason = "`mtimeMs` is a number with the same loss"
            )]
            let modified_ms = stat.modified_ns as f64 / 1e6;
            Ok(Some(Arc::new(OpenFile {
                file: Arc::new(Mutex::new(file)),
                size,
                modified_ms,
            }) as Arc<dyn ArtifactReadHandle>))
        })
        .await
    }

    async fn write_file(&self, file_path: &str, bytes: &[u8]) -> Result<()> {
        let bytes = bytes.to_vec();
        self.write_through_staging(file_path, move |disk, staging| {
            disk.write(staging, &bytes)
                .map_err(|error| match error.kind() {
                    // Only the write itself finds the disk full, and Node names no path for it.
                    io::ErrorKind::StorageFull => open_file_failed(&error, "write"),
                    _ => disk_failed(&error, "open", staging),
                })
        })
        .await
    }

    async fn copy_in(&self, file_path: &str, source: &ArtifactCopySource) -> Result<u64> {
        if source.place != ValueLocation::Local {
            return Err(failed(
                "A file on a host cannot be copied into a project on this computer.",
            ));
        }
        if let Some(reason) = source.stop.as_ref().and_then(super::CopyStop::reason) {
            return Err(reason);
        }
        let from = source.path.clone();
        self.write_through_staging(file_path, move |disk, staging| {
            disk.copy(&from, staging)
                .map_err(|error| copy_failed(&error, &from, staging))?;
            disk.link_stat(staging)
                .map(|stat| stat.size)
                .map_err(|error| disk_failed(&error, "lstat", staging))
        })
        .await
    }

    async fn list_dir(&self, folder_path: &str) -> Result<Option<Vec<ArtifactDirEntry>>> {
        self.guard(folder_path)?;
        let (this, folder) = (self.clone(), folder_path.to_owned());
        blocking(move || {
            let Some(mut found) =
                unless_missing(this.disk().kinds_in(&folder), "scandir", &folder)?
            else {
                return Ok(None);
            };
            if !this.local.platform.is_windows() {
                found.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
            }
            let entries = found.into_iter().map(|(name, kind)| ArtifactDirEntry {
                name,
                is_directory: kind == EntryKind::Directory,
            });
            Ok(Some(entries.collect()))
        })
        .await
    }

    async fn tree_bytes(&self, folder_path: &str) -> Result<u64> {
        self.guard(folder_path)?;
        let (this, folder) = (self.clone(), folder_path.to_owned());
        blocking(move || this.bytes_under(&folder)).await
    }

    async fn rename_folder(&self, from_path: &str, to_path: &str) -> Result<()> {
        self.guard(from_path)?;
        self.guard(to_path)?;
        let (this, from, to) = (self.clone(), from_path.to_owned(), to_path.to_owned());
        blocking(move || {
            this.guard_real_parent(&from)?;
            this.guard_real_parent(&to)?;
            this.make_folder_of(&to)
        })
        .await?;
        self.local
            .patient
            .rename(from_path, to_path)
            .await
            .map_err(|error| rename_failed(&error, from_path, to_path))
    }

    async fn remove_tree(&self, folder_path: &str) -> Result<()> {
        self.guard(folder_path)?;
        let (this, folder) = (self.clone(), folder_path.to_owned());
        blocking(move || this.guard_real_parent(&folder)).await?;
        self.local
            .patient
            .delete_tree(folder_path)
            .await
            .map_err(|error| disk_failed(&error, "rm", folder_path))
    }
}
