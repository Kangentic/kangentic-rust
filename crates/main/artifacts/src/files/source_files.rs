//! The files an agent hands over to be saved: those of a path on this computer, or on the project's host.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::files::host_transfer::{
    HostCommandAccess, HostFileRead, read_host_bytes, read_host_range,
};
use kangentic_shared_content::artifacts::canvas_manifest::is_safe_relative_file;
use kangentic_shared_content::artifacts::local_artifacts::{
    MAX_ARTIFACT_FILE_BYTES, MAX_ARTIFACT_FILES, MAX_ARTIFACT_VERSION_BYTES,
};
use kangentic_shared_types::ValueLocation;

use crate::blocking;
use crate::design_kit::kit_folders::{KIT_ASSETS_FOLDER, KIT_FOLDER_FROM_BOARD, KIT_MARKUP_FOLDER};
use crate::error::{Result, disk_failed, host_failed, refused};
use crate::files::host::{run_host_script, transfer_failed};
use crate::files::local::sorted_names;
use crate::files::{ArtifactCopySource, map_in_batches};
use crate::originals::conversions::FileConversions;
use crate::originals::file::FileAtPath;
use crate::store::ArtifactFileInput;
use kangentic_app_access::PartError;

mod list_script;
pub use list_script::LIST_SOURCE_SCRIPT;

const SKIPPED_FOLDERS: [&str; 4] = [".git", "node_modules", ".kangentic", KIT_MARKUP_FOLDER];
const HOST_READ_CONCURRENCY: usize = 6;

/// A font or a picture of the design kit. It is copied, because a kit has too many bytes to hold.
fn is_kit_asset(relative: &str) -> bool {
    relative
        .to_lowercase()
        .starts_with(&format!("{KIT_FOLDER_FROM_BOARD}/{KIT_ASSETS_FOLDER}/"))
}

fn too_many() -> PartError {
    PartError::Refused(format!(
        "The folder holds more than {MAX_ARTIFACT_FILES} files. Save only the artifact's own files."
    ))
}

fn too_large() -> PartError {
    PartError::Refused(format!(
        "The folder holds more than {MAX_ARTIFACT_VERSION_BYTES} bytes. Save only the artifact's own files."
    ))
}

fn gone(host_path: &str) -> PartError {
    PartError::Refused(format!("{host_path} went away while it was being saved."))
}

/// The name after the last slash of either kind, for a path of any system.
fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// One file of this computer.
pub(crate) struct LocalFile {
    pub disk: Arc<dyn Disk>,
    /// The name it is shown under.
    pub name: String,
    pub source: ArtifactCopySource,
}

#[async_trait]
impl FileAtPath for LocalFile {
    fn file_name(&self) -> &str {
        &self.name
    }

    fn copy_from(&self) -> &ArtifactCopySource {
        &self.source
    }

    async fn read_bytes(&self, _max_bytes: u64) -> Result<Vec<u8>> {
        let (disk, path) = (self.disk.clone(), self.source.path.clone());
        blocking(move || {
            disk.read(&path)
                .map_err(|error| disk_failed(&error, "open", &path))
        })
        .await
    }
}

/// One file of a host.
struct HostFile<'host> {
    access: &'host dyn HostCommandAccess,
    source: ArtifactCopySource,
}

#[async_trait]
impl FileAtPath for HostFile<'_> {
    fn file_name(&self) -> &str {
        base_name(&self.source.path)
    }

    fn copy_from(&self) -> &ArtifactCopySource {
        &self.source
    }

    async fn read_bytes(&self, max_bytes: u64) -> Result<Vec<u8>> {
        let path = &self.source.path;
        let read = read_host_bytes(self.access, path, max_bytes, None).await;
        match read.map_err(|error| host_failed(&error))? {
            HostFileRead::Missing => Err(gone(path)),
            HostFileRead::Bytes(bytes) => Ok(bytes),
            HostFileRead::TooLarge(_) => refused(format!(
                "{path} grew past {max_bytes} bytes while it was being saved."
            )),
        }
    }
}

/// The size of a file on the host.
async fn host_size(access: &dyn HostCommandAccess, path: &str) -> Result<u64> {
    let probe = read_host_range(access, path, 0, 0, None).await;
    let probe = probe.map_err(|error| host_failed(&error))?;
    probe.map(|probe| probe.size).ok_or_else(|| gone(path))
}

/// The files of a local folder, as they are found.
struct Walk<'disk> {
    disk: &'disk dyn Disk,
    platform: Platform,
    files: Vec<ArtifactFileInput>,
    total: u64,
}

impl Walk<'_> {
    fn folder(&mut self, folder: &str, prefix: &str) -> Result<()> {
        let names = sorted_names(self.disk, self.platform, folder);
        for name in names.map_err(|error| disk_failed(&error, "scandir", folder))? {
            let relative = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let path = self.platform.join(&[folder, &name]);
            let stat = self.disk.link_stat(&path);
            let stat = stat.map_err(|error| disk_failed(&error, "lstat", &path))?;
            match stat.kind {
                EntryKind::Directory if SKIPPED_FOLDERS.contains(&name.as_str()) => {}
                EntryKind::Directory => self.folder(&path, &relative)?,
                EntryKind::File => self.file(path, relative, stat.size)?,
                EntryKind::Link | EntryKind::Other => {}
            }
        }
        Ok(())
    }

    fn file(&mut self, path: String, relative: String, size: u64) -> Result<()> {
        if self.files.len() >= MAX_ARTIFACT_FILES {
            return Err(too_many());
        }
        if size > MAX_ARTIFACT_FILE_BYTES || is_kit_asset(&relative) {
            let source = ArtifactCopySource::new(ValueLocation::Local, path, size);
            self.files
                .push(ArtifactFileInput::copy_from(relative, source));
            return Ok(());
        }
        if self.total + size > MAX_ARTIFACT_VERSION_BYTES {
            return Err(too_large());
        }
        let bytes = self.disk.read(&path);
        let bytes = bytes.map_err(|error| disk_failed(&error, "open", &path))?;
        self.total += bytes.len() as u64;
        if self.total > MAX_ARTIFACT_VERSION_BYTES {
            return Err(too_large());
        }
        self.files.push(ArtifactFileInput::bytes(relative, bytes));
        Ok(())
    }
}

/// `readLocalSource(sourcePath)`: a folder's files, or the page a single file becomes.
///
/// # Errors
/// When the path is not a file or a folder that can be saved, or cannot be read.
pub async fn read_local_source(
    disk: &Arc<dyn Disk>,
    conversions: &FileConversions,
    source_path: &str,
) -> Result<Vec<ArtifactFileInput>> {
    let platform = conversions.platform;
    if !platform.is_absolute(source_path) {
        return refused(format!("{source_path} is not an absolute path."));
    }
    let (reader, path) = (disk.clone(), source_path.to_owned());
    let Ok(stat) = blocking(move || Ok(reader.link_stat(&path))).await? else {
        return refused(format!("Nothing is at {source_path}."));
    };
    match stat.kind {
        EntryKind::Link => refused(format!(
            "{source_path} is a link. Pass the file or folder itself."
        )),
        EntryKind::Other => refused(format!("{source_path} is neither a file nor a folder.")),
        EntryKind::File => {
            let file = LocalFile {
                disk: disk.clone(),
                name: base_name(source_path).to_owned(),
                source: ArtifactCopySource::new(
                    ValueLocation::Local,
                    source_path.to_owned(),
                    stat.size,
                ),
            };
            Ok(conversions.convert_at(&file).await?.files)
        }
        EntryKind::Directory => {
            let (disk, folder) = (disk.clone(), source_path.to_owned());
            blocking(move || {
                let mut walk = Walk {
                    disk: disk.as_ref(),
                    platform,
                    files: Vec::new(),
                    total: 0,
                };
                walk.folder(&folder, "")?;
                Ok(walk.files)
            })
            .await
        }
    }
}

/// `readHostSource(access, sourcePath)`: as [`read_local_source`], for a path beneath the host's home folder.
///
/// # Errors
/// As there, and when the host cannot be asked.
pub async fn read_host_source(
    access: &dyn HostCommandAccess,
    conversions: &FileConversions,
    source_path: &str,
) -> Result<Vec<ArtifactFileInput>> {
    let max_files = MAX_ARTIFACT_FILES.to_string();
    let listing = run_host_script(
        access,
        LIST_SOURCE_SCRIPT,
        "kangentic-artifact-source",
        &[source_path, &max_files],
        &format!("read {source_path}"),
    )
    .await?;
    let says = |word: &str| listing.lines.iter().any(|line| line == word);
    let answered = ["ok", "single", "missing", "refused"].into_iter().any(says);
    let has_failed = listing.lines.iter().any(|line| line.starts_with("error:"));
    if has_failed || listing.code != Some(0) || !answered {
        return Err(transfer_failed(format!(
            "The host could not list {source_path}."
        )));
    }
    if says("refused") {
        return refused(format!(
            "{source_path} is not a plain file or folder beneath this host's home folder."
        ));
    }
    if says("missing") {
        return refused(format!("Nothing is at {source_path} on the host."));
    }
    if says("toomany") {
        return Err(too_many());
    }
    if says("single") {
        let size = host_size(access, source_path).await?;
        let file = HostFile {
            access,
            source: ArtifactCopySource::new(ValueLocation::Host, source_path.to_owned(), size),
        };
        return Ok(conversions.convert_at(&file).await?.files);
    }
    let relatives = listing
        .lines
        .iter()
        .filter_map(|line| line.strip_prefix("file:"));
    let relatives: Vec<&str> = relatives.collect();
    if let Some(unsafe_name) = relatives
        .iter()
        .find(|relative| !is_safe_relative_file(relative))
    {
        return refused(format!(
            "\"{unsafe_name}\" in {source_path} is not a name an artifact can hold. Rename it or leave it out."
        ));
    }
    let total = AtomicU64::new(0);
    let total = &total;
    map_in_batches(relatives, HOST_READ_CONCURRENCY, async |relative| {
        let host_path = Platform::Linux.join(&[source_path, relative]);
        let copied = |size: u64| {
            let source = ArtifactCopySource::new(ValueLocation::Host, host_path.clone(), size);
            ArtifactFileInput::copy_from(relative, source)
        };
        if is_kit_asset(relative) {
            return Ok(copied(host_size(access, &host_path).await?));
        }
        let read = read_host_bytes(access, &host_path, MAX_ARTIFACT_FILE_BYTES, None).await;
        match read.map_err(|error| host_failed(&error))? {
            HostFileRead::Missing => Err(gone(&host_path)),
            HostFileRead::TooLarge(_) => Ok(copied(host_size(access, &host_path).await?)),
            HostFileRead::Bytes(bytes) => {
                let size = bytes.len() as u64;
                if total.fetch_add(size, Ordering::Relaxed) + size > MAX_ARTIFACT_VERSION_BYTES {
                    return Err(too_large());
                }
                Ok(ArtifactFileInput::bytes(relative, bytes))
            }
        }
    })
    .await
}
