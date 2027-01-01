//! A task's saved artifacts: each has a folder with a record, an Original and its versions.
//!
//! A save is written beside the artifact first and then moved into place, so a version is whole or not there.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;

use kangentic_shared_content::artifacts::canvas_manifest::{
    CANVAS_MANIFEST_FILE, PAGE_ENTRY_FILE, is_safe_relative_file, parse_canvas_manifest,
};
use kangentic_shared_content::artifacts::local_artifacts::{
    ARTIFACT_RECORD_FILE, MAX_ARTIFACT_FILE_BYTES, MAX_ARTIFACT_FILES, MAX_ARTIFACT_VERSION_BYTES,
    MAX_TASK_LOCAL_ARTIFACTS, ORIGINAL_FOLDER, clean_artifact_name, is_artifact_task_id,
    is_local_artifact_id, version_folder, version_number, version_of_folder,
};
use kangentic_shared_content::artifacts::viewer_protocol::is_viewer_pdf_file;
use kangentic_shared_types::{
    ArtifactNoteSender, LocalArtifact, LocalArtifactKind, LocalArtifactOriginal,
    LocalArtifactOriginalKind, LocalArtifactPublished, LocalArtifactVersion, Number, ValueLocation,
    ViewerVersionRef,
};
use serde_json::json;

use crate::canvas::canvas_manifest_file::to_pretty_json;
use crate::error::{Result, refused};
use crate::files::{
    ArtifactCopySource, ArtifactFileHash, ArtifactFs, ArtifactReadHandle, is_abandoned_staging,
    map_in_batches, staging_name,
};
use crate::js::encode_uri;
use crate::outside::Machine;
use kangentic_app_access::PartError;

mod record;
mod turns;

pub use turns::WriteTurns;

const RECORD_MAX_BYTES: u64 = 1024 * 1024;
const IO_CONCURRENCY: usize = 8;
/// New artifacts of a task are made one after another, so two cannot both take the last place.
const CREATE_TURN: &str = "+create";
/// A larger save is not compared with the version before it.
const MAX_COMPARED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PENDING_PROMPTS: usize = 50;

/// What a saved file holds.
#[derive(Clone)]
pub enum FileContent {
    Bytes(Vec<u8>),
    CopyFrom(ArtifactCopySource),
}

/// One file of a save, by its path in the version.
#[derive(Clone)]
pub struct ArtifactFileInput {
    pub path: String,
    pub content: FileContent,
}

impl ArtifactFileInput {
    #[must_use]
    pub fn bytes(path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            content: FileContent::Bytes(bytes.into()),
        }
    }

    #[must_use]
    pub fn copy_from(path: impl Into<String>, source: ArtifactCopySource) -> Self {
        Self {
            path: path.into(),
            content: FileContent::CopyFrom(source),
        }
    }

    /// The bytes, or `None` for a file that is taken by its path.
    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match &self.content {
            FileContent::Bytes(bytes) => Some(bytes),
            FileContent::CopyFrom(_) => None,
        }
    }
}

/// Which of an artifact's folders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Content {
    Original,
    Version(Number),
}

impl From<&ViewerVersionRef> for Content {
    fn from(shown: &ViewerVersionRef) -> Self {
        match shown {
            ViewerVersionRef::Number(number) => Self::Version(*number),
            ViewerVersionRef::Original(_) => Self::Original,
        }
    }
}

/// `left.localeCompare(right)`, for the times this app writes, which are digits and marks in fixed places.
pub(crate) fn by_locale(left: &str, right: &str) -> Ordering {
    left.cmp(right)
}

/// Checks what every save holds, and gives the names in it.
fn check_file_inputs(files: &[ArtifactFileInput]) -> Result<HashSet<&str>> {
    if files.len() > MAX_ARTIFACT_FILES {
        return refused(format!(
            "The save holds {} files; one version holds at most {MAX_ARTIFACT_FILES}.",
            files.len()
        ));
    }
    let mut total = 0;
    let mut names = HashSet::new();
    let mut folded_names = HashSet::new();
    for file in files {
        let path = file.path.as_str();
        if !is_safe_relative_file(path) {
            return refused(format!(
                "\"{path}\" is not a plain relative path inside the artifact folder."
            ));
        }
        if !folded_names.insert(path.to_lowercase()) {
            return refused(format!(
                "\"{path}\" is in the save twice (names that differ only in case are one file on Windows and macOS)."
            ));
        }
        names.insert(path);
        let Some(bytes) = file.as_bytes() else {
            continue;
        };
        let size = bytes.len() as u64;
        if size > MAX_ARTIFACT_FILE_BYTES {
            return refused(format!(
                "\"{path}\" is {size} bytes; one file holds at most {MAX_ARTIFACT_FILE_BYTES}."
            ));
        }
        total += size;
    }
    if total > MAX_ARTIFACT_VERSION_BYTES {
        return refused(format!(
            "The save is {total} bytes; one version holds at most {MAX_ARTIFACT_VERSION_BYTES}."
        ));
    }
    Ok(names)
}

/// Whether the files are a page or a canvas.
///
/// # Errors
/// With what the agent has to change, when they are neither.
pub fn check_version_files(files: &[ArtifactFileInput]) -> Result<LocalArtifactKind> {
    if files.is_empty() {
        return refused("The save holds no files.");
    }
    let names = check_file_inputs(files)?;
    if let Some(manifest) = files.iter().find(|file| file.path == CANVAS_MANIFEST_FILE) {
        let Some(bytes) = manifest.as_bytes() else {
            return refused(format!(
                "{CANVAS_MANIFEST_FILE} is too large to be a canvas manifest."
            ));
        };
        let manifest = parse_canvas_manifest(&String::from_utf8_lossy(bytes))
            .map_err(|error| PartError::Refused(error.to_string()))?;
        let missing: Vec<&str> = manifest
            .boards
            .iter()
            .map(|board| board.file.as_str())
            .filter(|file| !names.contains(file))
            .collect();
        if !missing.is_empty() {
            return refused(format!(
                "{CANVAS_MANIFEST_FILE} lists boards the folder does not hold: {}.",
                missing.join(", ")
            ));
        }
        return Ok(LocalArtifactKind::Canvas);
    }
    if names.contains(PAGE_ENTRY_FILE) {
        return Ok(LocalArtifactKind::Page);
    }
    refused(format!(
        "The save needs an {PAGE_ENTRY_FILE} (a page) or a {CANVAS_MANIFEST_FILE} (a canvas) at its top."
    ))
}

/// The one PDF a save is: a page that only shows the file beside it.
fn saved_pdf(files: &[ArtifactFileInput]) -> Option<String> {
    let pdf = files.iter().find(|file| is_viewer_pdf_file(&file.path))?;
    let page = files.iter().find(|file| file.path == PAGE_ENTRY_FILE)?;
    let embed = pdf_embed(&pdf.path);
    let shows_it = files.len() == 2
        && page
            .as_bytes()?
            .windows(embed.len())
            .any(|part| part == embed.as_bytes());
    shows_it.then(|| pdf.path.clone())
}

/// The element that shows a PDF beside its page.
pub(crate) fn pdf_embed(file: &str) -> String {
    format!(
        r#"<embed src="{}" type="application/pdf">"#,
        encode_uri(file)
    )
}

fn check_ids(task_id: &str, artifact_id: Option<&str>) -> Result<()> {
    if !is_artifact_task_id(task_id) {
        return refused("That task id is not one Kangentic made.");
    }
    match artifact_id {
        Some(id) if !is_local_artifact_id(id) => refused(format!(
            "\"{id}\" is not an artifact id. kangentic_artifact_list names each artifact's id."
        )),
        _ => Ok(()),
    }
}

/// Asked, once it is the save's turn, which version the save may replace.
pub type ReplaceVersion = Arc<dyn Fn() -> Option<Number> + Send + Sync>;

/// A save by an agent.
#[derive(Clone, Default)]
pub struct SaveVersionInput {
    pub task_id: String,
    /// `None` makes a new artifact, which needs a name.
    pub artifact_id: Option<String>,
    pub name: Option<String>,
    pub files: Vec<ArtifactFileInput>,
    /// The version to replace, when it is still the newest. Otherwise the save is a new version.
    pub replace_version: Option<ReplaceVersion>,
    pub saved_in_lane: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SavedVersion {
    pub artifact: LocalArtifact,
    pub version: Number,
    pub created: bool,
    pub replaced: bool,
    /// The files are the same as the version before them.
    pub unchanged: bool,
}

/// What a person brought to start an artifact from.
#[derive(Clone)]
pub struct SaveOriginalInput {
    pub task_id: String,
    pub name: String,
    pub kind: LocalArtifactOriginalKind,
    pub url: Option<String>,
    pub files: Vec<ArtifactFileInput>,
    pub readable: Option<String>,
    pub captured: bool,
    pub provisional: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RetakenOriginal {
    pub artifact: LocalArtifact,
    pub retaken: bool,
    pub renamed: bool,
}

/// The files of a save, written beside where they go.
#[derive(Debug, Clone)]
struct StagedFolder {
    task_id: String,
    path: String,
    bytes: u64,
    deletes: u64,
}

/// An Original whose files are written, and which no list shows yet.
pub struct StagedOriginal {
    input: SaveOriginalInput,
    name: String,
    artifact_id: String,
    staged: Option<StagedFolder>,
}

struct PendingNote {
    text: String,
    from: ArtifactNoteSender,
}

/// A file of a version, and where it is.
#[derive(Clone)]
pub struct VersionFile {
    pub path: String,
    pub source: ArtifactCopySource,
}

/// A count of bytes, as the record holds it.
#[expect(
    clippy::cast_precision_loss,
    reason = "the original counts in the same numbers"
)]
fn count(bytes: u64) -> Number {
    Number::new(bytes as f64)
}

/// The artifacts of one project.
#[derive(Clone)]
pub struct LocalArtifactStore {
    files: Arc<dyn ArtifactFs>,
    turns: Arc<WriteTurns>,
    machine: Machine,
}

impl LocalArtifactStore {
    /// `turns` is the one of the app.
    #[must_use]
    pub fn new(files: Arc<dyn ArtifactFs>, turns: Arc<WriteTurns>, machine: Machine) -> Self {
        Self {
            files,
            turns,
            machine,
        }
    }

    #[must_use]
    pub fn location(&self) -> ValueLocation {
        self.files.location()
    }

    /// # Errors
    /// For an id that could not name a folder.
    pub fn task_folder(&self, task_id: &str) -> Result<String> {
        check_ids(task_id, None)?;
        Ok(self.files.join(&[self.files.root(), task_id]))
    }

    /// # Errors
    /// For an id that could not name a folder.
    pub fn artifact_folder(&self, task_id: &str, artifact_id: &str) -> Result<String> {
        check_ids(task_id, Some(artifact_id))?;
        Ok(self.files.join(&[self.files.root(), task_id, artifact_id]))
    }

    /// The folder of the Original or of a version.
    ///
    /// # Errors
    /// For an id that could not name a folder.
    pub fn content_folder(
        &self,
        task_id: &str,
        artifact_id: &str,
        content: Content,
    ) -> Result<String> {
        let folder = match content {
            Content::Original => ORIGINAL_FOLDER.to_owned(),
            Content::Version(number) => version_folder(number),
        };
        Ok(self
            .files
            .join(&[&self.artifact_folder(task_id, artifact_id)?, &folder]))
    }

    fn record_path(&self, task_id: &str, artifact_id: &str) -> Result<String> {
        Ok(self.files.join(&[
            &self.artifact_folder(task_id, artifact_id)?,
            ARTIFACT_RECORD_FILE,
        ]))
    }

    /// `None` when there is none, or its record cannot be read.
    ///
    /// # Errors
    /// When the disk or the host fails.
    pub async fn get(&self, task_id: &str, artifact_id: &str) -> Result<Option<LocalArtifact>> {
        let path = self.record_path(task_id, artifact_id)?;
        let bytes = self.files.read_file(&path, RECORD_MAX_BYTES).await?;
        Ok(bytes.and_then(|bytes| {
            record::parse_record(&bytes, task_id, artifact_id, &self.machine.now())
        }))
    }

    /// The task's artifacts, oldest first. It also clears away what a save that never ended left.
    ///
    /// # Errors
    /// When the disk or the host fails.
    pub async fn list(&self, task_id: &str) -> Result<Vec<LocalArtifact>> {
        let Some(entries) = self.files.list_dir(&self.task_folder(task_id)?).await? else {
            return Ok(Vec::new());
        };
        let ids: Vec<&str> = entries
            .iter()
            .filter(|entry| entry.is_directory && is_local_artifact_id(&entry.name))
            .map(|entry| entry.name.as_str())
            .collect();
        let paths = ids.iter().map(|id| self.record_path(task_id, id));
        let paths = paths.collect::<Result<Vec<_>>>()?;
        let read = self
            .files
            .read_files(&paths, RECORD_MAX_BYTES, IO_CONCURRENCY);
        let record = |(bytes, id): (Option<Vec<u8>>, &&str)| {
            record::parse_record(&bytes?, task_id, id, &self.machine.now())
        };
        let records: Vec<_> = read.await?.into_iter().zip(&ids).map(record).collect();
        for (id, record) in ids.iter().zip(&records) {
            if record.is_none() {
                self.remove_abandoned_artifact(task_id, id).await?;
            }
        }
        let mut artifacts: Vec<LocalArtifact> = records.into_iter().flatten().collect();
        artifacts.sort_by(|left, right| by_locale(&left.created_at, &right.created_at));
        Ok(artifacts)
    }

    async fn remove_abandoned_artifact(&self, task_id: &str, artifact_id: &str) -> Result<()> {
        let folder = self.artifact_folder(task_id, artifact_id)?;
        let Some(entries) = self.files.list_dir(&folder).await? else {
            return Ok(());
        };
        if self.turns.is_staged_into(&folder) {
            return Ok(());
        }
        let now = self.machine.now_ms();
        if entries
            .iter()
            .all(|entry| entry.is_directory && is_abandoned_staging(&entry.name, now))
        {
            self.files.remove_tree(&folder).await?;
        }
        Ok(())
    }

    fn file_path(
        &self,
        task_id: &str,
        artifact_id: &str,
        content: Content,
        relative_path: &str,
    ) -> Result<Option<String>> {
        if !is_safe_relative_file(relative_path) {
            return Ok(None);
        }
        let folder = self.content_folder(task_id, artifact_id, content)?;
        Ok(Some(self.beneath(&folder, relative_path)))
    }

    /// A path in a folder, from one with `/` between its parts.
    fn beneath(&self, folder: &str, relative_path: &str) -> String {
        let mut parts = vec![folder];
        parts.extend(relative_path.split('/'));
        self.files.join(&parts)
    }

    /// `None` for a file that is not there.
    ///
    /// # Errors
    /// When the disk or the host fails, or the file is larger than one may be.
    pub async fn read_file(
        &self,
        task_id: &str,
        artifact_id: &str,
        content: Content,
        relative_path: &str,
    ) -> Result<Option<Vec<u8>>> {
        match self.file_path(task_id, artifact_id, content, relative_path)? {
            Some(path) => self.files.read_file(&path, MAX_ARTIFACT_FILE_BYTES).await,
            None => Ok(None),
        }
    }

    /// `None` for a file that is not there.
    ///
    /// # Errors
    /// When the disk or the host fails.
    pub async fn open_file(
        &self,
        task_id: &str,
        artifact_id: &str,
        content: Content,
        relative_path: &str,
    ) -> Result<Option<Arc<dyn ArtifactReadHandle>>> {
        match self.file_path(task_id, artifact_id, content, relative_path)? {
            Some(path) => self.files.open_read(&path).await,
            None => Ok(None),
        }
    }

    /// Every file of a version.
    ///
    /// # Errors
    /// When the version is gone, or the disk or the host fails.
    pub async fn version_files(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
    ) -> Result<Vec<VersionFile>> {
        let folder = self.content_folder(task_id, artifact_id, Content::Version(version))?;
        self.files_under(folder).await
    }

    /// Every file of a version with its size, and on a host with its hash.
    ///
    /// # Errors
    /// When the version is gone, or the disk or the host fails.
    pub async fn version_listing(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
    ) -> Result<Vec<ArtifactFileHash>> {
        if !self.files.hashes_trees() {
            let files = self.version_files(task_id, artifact_id, version).await?;
            return Ok(files
                .into_iter()
                .map(|file| ArtifactFileHash {
                    path: file.path,
                    size: file.source.size,
                    hash: None,
                })
                .collect());
        }
        let folder = self.content_folder(task_id, artifact_id, Content::Version(version))?;
        match self.files.hash_tree(&folder).await? {
            Some(listed) => Ok(listed),
            None => refused("That version is gone."),
        }
    }

    /// The files of a folder, then those of each folder in it.
    async fn files_under(&self, root: String) -> Result<Vec<VersionFile>> {
        let mut files = Vec::new();
        let mut folders = vec![(root, String::new())];
        while let Some((folder, prefix)) = folders.pop() {
            let Some(entries) = self.files.list_dir(&folder).await? else {
                return refused("That version is gone.");
            };
            let (inner, plain): (Vec<_>, Vec<_>) =
                entries.into_iter().partition(|entry| entry.is_directory);
            let found = map_in_batches(plain, IO_CONCURRENCY, async |entry| {
                let path = self.files.join(&[&folder, &entry.name]);
                let handle = self.files.open_read(&path).await?;
                Ok::<_, PartError>(handle.map(|handle| VersionFile {
                    path: format!("{prefix}{}", entry.name),
                    source: ArtifactCopySource::new(self.files.location(), path, handle.size()),
                }))
            })
            .await?;
            files.extend(found.into_iter().flatten());
            // Backwards, so the first one is taken next.
            folders.extend(inner.iter().rev().map(|entry| {
                (
                    self.files.join(&[&folder, &entry.name]),
                    format!("{prefix}{}/", entry.name),
                )
            }));
        }
        Ok(files)
    }

    async fn write_record(&self, artifact: &LocalArtifact) -> Result<()> {
        let text = to_pretty_json(artifact)?;
        let path = self.record_path(&artifact.task_id, &artifact.id)?;
        self.files
            .write_file(&path, format!("{text}\n").as_bytes())
            .await
    }

    async fn write_input(&self, folder: &str, file: &ArtifactFileInput) -> Result<u64> {
        let target = self.beneath(folder, &file.path);
        match &file.content {
            FileContent::CopyFrom(source) => self.files.copy_in(&target, source).await,
            FileContent::Bytes(bytes) => {
                self.files.write_file(&target, bytes).await?;
                Ok(bytes.len() as u64)
            }
        }
    }

    async fn write_inputs(&self, folder: &str, files: &[ArtifactFileInput]) -> Result<u64> {
        let sizes =
            map_in_batches(files, IO_CONCURRENCY, |file| self.write_input(folder, file)).await?;
        Ok(sizes.iter().sum())
    }

    /// Moves a folder to `target`, and puts what was there back when that fails.
    async fn replace_folder(&self, source: &str, parent: &str, target: &str) -> Result<()> {
        let destination = self.files.join(&[parent, target]);
        if self.files.list_dir(&destination).await?.is_none() {
            return self.files.rename_folder(source, &destination).await;
        }
        let aside = self.files.join(&[
            parent,
            &staging_name(&self.machine, &format!("{target}.old"))?,
        ]);
        self.files.rename_folder(&destination, &aside).await?;
        if let Err(error) = self.files.rename_folder(source, &destination).await {
            // Kept from 0.74.0: when this fails too, the old files stay beside it under another
            // name, and a later sweep removes them.
            let _ = self.files.rename_folder(&aside, &destination).await;
            return Err(error);
        }
        // The new files are in place, and a later sweep takes what stays of the old ones.
        let _ = self.files.remove_tree(&aside).await;
        Ok(())
    }

    async fn write_folder(
        &self,
        parent: &str,
        target: &str,
        files: &[ArtifactFileInput],
    ) -> Result<u64> {
        let staging = self
            .files
            .join(&[parent, &staging_name(&self.machine, target)?]);
        let written = async {
            let bytes = self.write_inputs(&staging, files).await?;
            self.replace_folder(&staging, parent, target).await?;
            Ok(bytes)
        }
        .await;
        if written.is_err() {
            // The caller hears why the write failed, and a later sweep takes what stays.
            let _ = self.files.remove_tree(&staging).await;
        }
        written
    }

    /// Writes the files beside where they go. With `known`, only when that artifact is there.
    async fn stage_folder(
        &self,
        task_id: &str,
        parent: &str,
        files: &[ArtifactFileInput],
        known: Option<&str>,
    ) -> Result<StagedFolder> {
        let staging = self
            .files
            .join(&[parent, &staging_name(&self.machine, "save")?]);
        self.turns.begin_staging(&staging, parent);
        let mut staged = StagedFolder {
            task_id: task_id.to_owned(),
            path: staging.clone(),
            bytes: 0,
            deletes: 0,
        };
        let turn = self.turns.take(task_id, &format!("+stage:{staging}"));
        let written = async {
            turn.begun().await;
            if let Some(artifact_id) = known {
                self.known_artifact(task_id, artifact_id).await?;
            }
            staged.deletes = self.turns.deletes_of(task_id);
            self.write_inputs(&staging, files).await
        }
        .await;
        drop(turn);
        match written {
            Ok(bytes) => {
                staged.bytes = bytes;
                Ok(staged)
            }
            Err(error) => {
                self.discard_staged(&staged).await;
                Err(error)
            }
        }
    }

    async fn place_staged(&self, staged: &StagedFolder, parent: &str, target: &str) -> Result<()> {
        if self.turns.deletes_of(&staged.task_id) != staged.deletes {
            return refused("This task was deleted while the files were being saved.");
        }
        self.replace_folder(&staged.path, parent, target).await?;
        self.turns.end_staging(&staged.path);
        Ok(())
    }

    /// Whether the save holds the same files as a version. One that cannot be read is not the same.
    async fn holds_same_files(
        &self,
        staged: &StagedFolder,
        parent: &str,
        version: &LocalArtifactVersion,
    ) -> bool {
        if count(staged.bytes) != version.bytes || staged.bytes > MAX_COMPARED_BYTES {
            return false;
        }
        let compared = async {
            let saved_folder = self.files.join(&[parent, &version_folder(version.number)]);
            let (incoming, saved) = futures_util::future::try_join(
                self.files_under(staged.path.clone()),
                self.files_under(saved_folder),
            )
            .await?;
            let (mut incoming, mut saved) = (incoming, saved);
            incoming.sort_by(|first, second| {
                kangentic_shared_domain::js::compare_units(&first.path, &second.path)
            });
            saved.sort_by(|first, second| {
                kangentic_shared_domain::js::compare_units(&first.path, &second.path)
            });
            let same_list = incoming.len() == saved.len()
                && incoming.iter().zip(&saved).all(|(next, before)| {
                    next.path == before.path && next.source.size == before.source.size
                });
            if !same_list {
                return Ok(false);
            }
            for (next, before) in incoming.iter().zip(&saved) {
                let (next, before) = futures_util::future::try_join(
                    self.files
                        .read_file(&next.source.path, MAX_ARTIFACT_FILE_BYTES),
                    self.files
                        .read_file(&before.source.path, MAX_ARTIFACT_FILE_BYTES),
                )
                .await?;
                if next.is_none() || next != before {
                    return Ok(false);
                }
            }
            Ok::<_, PartError>(true)
        };
        compared.await.unwrap_or(false)
    }

    async fn discard_staged(&self, staged: &StagedFolder) {
        // What stays behind counts as abandoned a day later, and is cleared then.
        let _ = self.files.remove_tree(&staged.path).await;
        self.turns.end_staging(&staged.path);
    }

    async fn discard_new_artifact(
        &self,
        task_id: &str,
        artifact_id: &str,
        staged: Option<&StagedFolder>,
    ) {
        if let Some(staged) = staged {
            self.discard_staged(staged).await;
        }
        if let Ok(folder) = self.artifact_folder(task_id, artifact_id) {
            // The caller hears why the save failed. A folder without its record is no artifact.
            let _ = self.files.remove_tree(&folder).await;
        }
    }

    /// Clears away the versions no record names and the copies a quit left.
    async fn remove_unrecorded_versions(&self, artifact: &LocalArtifact) -> Result<()> {
        let folder = self.artifact_folder(&artifact.task_id, &artifact.id)?;
        let Some(entries) = self.files.list_dir(&folder).await? else {
            return Ok(());
        };
        let now = self.machine.now_ms();
        for entry in entries.iter().filter(|entry| entry.is_directory) {
            let path = self.files.join(&[&folder, &entry.name]);
            let is_recorded = |number: u32| {
                let is_it = |version: &LocalArtifactVersion| version.number == f64::from(number);
                artifact.versions.iter().any(is_it)
            };
            let unfinished = version_of_folder(&entry.name)
                .is_some_and(|number| !is_recorded(number))
                || (is_abandoned_staging(&entry.name, now) && !self.turns.is_staging(&path));
            if unfinished {
                self.files.remove_tree(&path).await?;
            }
        }
        Ok(())
    }

    async fn refuse_when_full(&self, task_id: &str, advice: &str) -> Result<()> {
        let held = self.list(task_id).await?.len();
        if held >= MAX_TASK_LOCAL_ARTIFACTS {
            return refused(format!(
                "This task already has {held} artifacts, the most one task holds.{advice}"
            ));
        }
        Ok(())
    }

    async fn known_artifact(&self, task_id: &str, artifact_id: &str) -> Result<LocalArtifact> {
        match self.get(task_id, artifact_id).await? {
            Some(artifact) => Ok(artifact),
            None => refused(format!(
                "This task has no artifact {artifact_id}. kangentic_artifact_list names its artifacts; omit artifactId to make a new one."
            )),
        }
    }

    fn new_artifact_id(&self) -> Result<String> {
        const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let mut rest = u64::from_be_bytes(self.machine.random::<8>()?);
        let mut id = [b'0'; 12];
        for place in id.iter_mut().rev() {
            *place = DIGITS[usize::try_from(rest % 36).unwrap_or_default()];
            rest /= 36;
        }
        Ok(id.iter().copied().map(char::from).collect())
    }

    /// Saves a new artifact, a new version, or the newest version again.
    ///
    /// # Errors
    /// With what the agent has to change, or when the disk or the host fails. Nothing of the save stays then.
    pub async fn save_version(&self, input: &SaveVersionInput) -> Result<SavedVersion> {
        let task_id = input.task_id.as_str();
        check_ids(task_id, input.artifact_id.as_deref())?;
        let kind = check_version_files(&input.files)?;
        let pdf = saved_pdf(&input.files);
        let name = input.name.as_deref().map(clean_artifact_name);
        if name == Some(None) {
            return refused("The name is empty. Give the artifact a short name.");
        }
        let name = name.flatten();
        let Some(artifact_id) = input.artifact_id.as_deref() else {
            let Some(name) = name else {
                return refused("A new artifact needs a name.");
            };
            return self.save_first_version(input, name, kind, pdf).await;
        };
        let folder = self.artifact_folder(task_id, artifact_id)?;
        let staged = self
            .stage_folder(task_id, &folder, &input.files, Some(artifact_id))
            .await?;
        let turn = self.turns.take(task_id, artifact_id);
        let saved = async {
            turn.begun().await;
            self.save_next_version(input, artifact_id, &folder, &staged, name, kind, pdf)
                .await
        }
        .await;
        drop(turn);
        if saved.is_err() {
            self.discard_staged(&staged).await;
        }
        saved
    }

    async fn save_first_version(
        &self,
        input: &SaveVersionInput,
        name: String,
        kind: LocalArtifactKind,
        pdf: Option<String>,
    ) -> Result<SavedVersion> {
        let task_id = input.task_id.as_str();
        let artifact_id = self.new_artifact_id()?;
        let folder = self.artifact_folder(task_id, &artifact_id)?;
        let staged = self
            .stage_folder(task_id, &folder, &input.files, None)
            .await?;
        let turn = self.turns.take(task_id, CREATE_TURN);
        let saved = async {
            turn.begun().await;
            self.refuse_when_full(
                task_id,
                " Save a new version of one of them, or ask the owner to delete one.",
            )
            .await?;
            let number = Number::new(1.0);
            self.place_staged(&staged, &folder, &version_folder(number))
                .await?;
            let saved_at = self.machine.now();
            let artifact = LocalArtifact {
                id: artifact_id.clone(),
                task_id: task_id.to_owned(),
                name,
                name_chosen: None,
                kind: kind.into(),
                original: None,
                versions: vec![LocalArtifactVersion {
                    number,
                    saved_at: saved_at.clone(),
                    bytes: count(staged.bytes),
                    pdf,
                    prompt: None,
                    prompt_from: None,
                    prompt_from_unknown: None,
                    saved_in_lane: lane_of(input),
                }],
                next_version: Number::new(2.0),
                pending_prompt: None,
                pending_prompt_from: None,
                pending_prompt_from_unknown: None,
                published: None,
                created_at: saved_at.clone(),
                updated_at: saved_at,
            };
            self.write_record(&artifact).await?;
            Ok(SavedVersion {
                artifact,
                version: number,
                created: true,
                replaced: false,
                unchanged: false,
            })
        }
        .await;
        drop(turn);
        if saved.is_err() {
            self.discard_new_artifact(task_id, &artifact_id, Some(&staged))
                .await;
        }
        saved
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one step of `save_version`, with what that worked out"
    )]
    async fn save_next_version(
        &self,
        input: &SaveVersionInput,
        artifact_id: &str,
        folder: &str,
        staged: &StagedFolder,
        name: Option<String>,
        kind: LocalArtifactKind,
        pdf: Option<String>,
    ) -> Result<SavedVersion> {
        let mut artifact = self.known_artifact(&input.task_id, artifact_id).await?;
        self.remove_unrecorded_versions(&artifact).await?;
        let unchanged = match artifact.versions.last() {
            Some(latest) => self.holds_same_files(staged, folder, latest).await,
            None => false,
        };
        let replace_version = input.replace_version.as_ref().and_then(|replace| replace());
        if let Some(name) = name {
            artifact.name = name;
            artifact.name_chosen = Some(true);
        }
        artifact.kind = kind.into();
        let bytes = count(staged.bytes);
        let replaced = artifact
            .versions
            .last_mut()
            .filter(|latest| replace_version == Some(latest.number));
        if let Some(latest) = replaced {
            let number = latest.number;
            self.place_staged(staged, folder, &version_folder(number))
                .await?;
            let saved_at = self.machine.now();
            latest.saved_at.clone_from(&saved_at);
            latest.bytes = bytes;
            latest.pdf = pdf;
            artifact.updated_at = saved_at;
            self.write_record(&artifact).await?;
            return Ok(SavedVersion {
                artifact,
                version: number,
                created: false,
                replaced: true,
                unchanged,
            });
        }
        let number = artifact.next_version;
        if version_number(&json!(number)).is_none() {
            return refused(
                "This artifact has had as many versions as one may. Save a new artifact instead.",
            );
        }
        self.place_staged(staged, folder, &version_folder(number))
            .await?;
        let saved_at = self.machine.now();
        artifact.versions.push(LocalArtifactVersion {
            number,
            saved_at: saved_at.clone(),
            bytes,
            pdf,
            prompt: artifact.pending_prompt.take(),
            prompt_from: artifact.pending_prompt_from.take(),
            prompt_from_unknown: artifact.pending_prompt_from_unknown.take(),
            saved_in_lane: lane_of(input),
        });
        artifact.next_version = Number::new(number.get() + 1.0);
        artifact.updated_at = saved_at;
        self.write_record(&artifact).await?;
        Ok(SavedVersion {
            artifact,
            version: number,
            created: false,
            replaced: false,
            unchanged,
        })
    }

    /// # Errors
    /// As [`LocalArtifactStore::commit_original`].
    pub async fn save_original(&self, input: SaveOriginalInput) -> Result<LocalArtifact> {
        let staged = self.stage_original(input).await?;
        self.commit_original(staged).await
    }

    /// Writes an Original's files, and shows it to nobody yet.
    ///
    /// # Errors
    /// For files or a name it cannot take, or when the disk or the host fails.
    pub async fn stage_original(&self, input: SaveOriginalInput) -> Result<StagedOriginal> {
        check_ids(&input.task_id, None)?;
        let Some(name) = clean_artifact_name(&input.name) else {
            return refused("The name is empty.");
        };
        check_file_inputs(&input.files)?;
        let artifact_id = self.new_artifact_id()?;
        let staged = if input.files.is_empty() {
            None
        } else {
            let folder = self.artifact_folder(&input.task_id, &artifact_id)?;
            Some(
                self.stage_folder(&input.task_id, &folder, &input.files, None)
                    .await?,
            )
        };
        Ok(StagedOriginal {
            input,
            name,
            artifact_id,
            staged,
        })
    }

    pub async fn discard_original(&self, original: StagedOriginal) {
        self.discard_new_artifact(
            &original.input.task_id,
            &original.artifact_id,
            original.staged.as_ref(),
        )
        .await;
    }

    /// Makes the artifact of an Original whose files are written.
    ///
    /// # Errors
    /// When the task is full or was deleted, or the disk or the host fails. Nothing of it stays then.
    pub async fn commit_original(&self, original: StagedOriginal) -> Result<LocalArtifact> {
        let StagedOriginal {
            input,
            name,
            artifact_id,
            staged,
        } = original;
        let task_id = input.task_id.as_str();
        let turn = self.turns.take(task_id, CREATE_TURN);
        let saved = async {
            turn.begun().await;
            self.refuse_when_full(task_id, "").await?;
            if let Some(staged) = &staged {
                let folder = self.artifact_folder(task_id, &artifact_id)?;
                self.place_staged(staged, &folder, ORIGINAL_FOLDER).await?;
            }
            let saved_at = self.machine.now();
            let is_saved =
                |readable: &String| input.files.iter().any(|file| file.path == *readable);
            let artifact = LocalArtifact {
                id: artifact_id.clone(),
                task_id: task_id.to_owned(),
                name,
                name_chosen: None,
                kind: LocalArtifactKind::Page.into(),
                original: Some(LocalArtifactOriginal {
                    kind: input.kind.into(),
                    url: input.url.clone().filter(|url| !url.is_empty()),
                    file: input.files.first().map(|file| file.path.clone()),
                    readable: input.readable.clone().filter(is_saved),
                    captured: input.captured.then_some(true),
                    provisional: input.provisional.then_some(true),
                    stand_in: None,
                    bytes: count(staged.as_ref().map_or(0, |staged| staged.bytes)),
                    saved_at: saved_at.clone(),
                }),
                versions: Vec::new(),
                next_version: Number::new(1.0),
                pending_prompt: None,
                pending_prompt_from: None,
                pending_prompt_from_unknown: None,
                published: None,
                created_at: saved_at.clone(),
                updated_at: saved_at,
            };
            self.write_record(&artifact).await?;
            Ok(artifact)
        }
        .await;
        drop(turn);
        if saved.is_err() {
            self.discard_new_artifact(task_id, &artifact_id, staged.as_ref())
                .await;
        }
        saved
    }

    /// Copies a link's page again, while nobody has worked on it. With `provisional` the new copy may not be
    /// the page the link means, and it only replaces one that is no better.
    ///
    /// # Errors
    /// When the artifact is gone, or the disk or the host fails.
    pub async fn retake_original(
        &self,
        task_id: &str,
        artifact_id: &str,
        files: &[ArtifactFileInput],
        given_name: Option<&str>,
        provisional: bool,
    ) -> Result<RetakenOriginal> {
        check_ids(task_id, Some(artifact_id))?;
        check_file_inputs(files)?;
        let name = given_name.and_then(clean_artifact_name);
        self.in_turn(task_id, artifact_id, async {
            let Some(mut artifact) = self.get(task_id, artifact_id).await? else {
                return refused("That artifact is already gone.");
            };
            let kept = |artifact| {
                Ok(RetakenOriginal {
                    artifact,
                    retaken: false,
                    renamed: false,
                })
            };
            let is_link = |original: &&mut LocalArtifactOriginal| {
                original.url.as_ref().is_some_and(|url| !url.is_empty())
                    && original.captured.is_none()
            };
            let (Some(original), true, Some(first)) = (
                artifact.original.as_mut().filter(is_link),
                artifact.versions.is_empty(),
                files.first(),
            ) else {
                return kept(artifact);
            };
            if provisional && original.stand_in.is_none() && original.provisional.is_none() {
                return kept(artifact);
            }
            let folder = self.artifact_folder(task_id, artifact_id)?;
            let bytes = self.write_folder(&folder, ORIGINAL_FOLDER, files).await?;
            original.stand_in = None;
            original.provisional = provisional.then_some(true);
            original.file = Some(first.path.clone());
            original.bytes = count(bytes);
            original.saved_at = self.machine.now();
            let new_name =
                name.filter(|name| artifact.name_chosen.is_none() && *name != artifact.name);
            let renamed = new_name.is_some();
            if let Some(name) = new_name {
                artifact.name = name;
            }
            self.write_record(&artifact).await?;
            Ok(RetakenOriginal {
                artifact,
                retaken: true,
                renamed,
            })
        })
        .await
    }

    /// Runs work once it is its turn among the changes with this key.
    async fn in_turn<T>(
        &self,
        task_id: &str,
        key: &str,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let turn = self.turns.take(task_id, key);
        turn.begun().await;
        work.await
    }

    /// Keeps notes that were sent, for the version that answers them.
    ///
    /// # Errors
    /// When the disk or the host fails.
    pub async fn add_pending_prompt(
        &self,
        task_id: &str,
        artifact_id: &str,
        notes: &[String],
        from: ArtifactNoteSender,
    ) -> Result<()> {
        self.change_pending_prompt(task_id, artifact_id, |pending| {
            pending.extend(notes.iter().map(|text| PendingNote {
                text: text.clone(),
                from,
            }));
            let too_many = pending.len().saturating_sub(MAX_PENDING_PROMPTS);
            pending.drain(..too_many);
        })
        .await
    }

    /// Takes back the notes of a send that failed: the last place where they stand together.
    ///
    /// # Errors
    /// When the disk or the host fails.
    pub async fn drop_pending_prompt(
        &self,
        task_id: &str,
        artifact_id: &str,
        notes: &[String],
        from: ArtifactNoteSender,
    ) -> Result<()> {
        self.change_pending_prompt(task_id, artifact_id, |pending| {
            let is_send = |start: &usize| {
                let sent = &pending[*start..*start + notes.len()];
                sent.iter()
                    .zip(notes)
                    .all(|(kept, note)| kept.text == *note && kept.from == from)
            };
            let last = pending.len().checked_sub(notes.len());
            if let Some(start) = last.and_then(|last| (0..=last).rev().find(is_send)) {
                pending.drain(start..start + notes.len());
            }
        })
        .await
    }

    async fn change_pending_prompt(
        &self,
        task_id: &str,
        artifact_id: &str,
        change: impl FnOnce(&mut Vec<PendingNote>),
    ) -> Result<()> {
        check_ids(task_id, Some(artifact_id))?;
        self.in_turn(task_id, artifact_id, async {
            let Some(mut artifact) = self.get(task_id, artifact_id).await? else {
                return Ok(());
            };
            let from = artifact.pending_prompt_from.take().unwrap_or_default();
            let texts = artifact.pending_prompt.take().unwrap_or_default();
            let mut pending: Vec<PendingNote> = texts
                .into_iter()
                .enumerate()
                .map(|(index, text)| PendingNote {
                    text,
                    from: from
                        .get(index)
                        .and_then(kangentic_shared_types::OrUnknown::known)
                        .unwrap_or(ArtifactNoteSender::Owner),
                })
                .collect();
            change(&mut pending);
            if pending.is_empty() {
                artifact.pending_prompt_from_unknown = None;
            } else {
                artifact.pending_prompt_from =
                    record::compact_senders(pending.iter().map(|note| note.from).collect());
                artifact.pending_prompt = Some(pending.into_iter().map(|note| note.text).collect());
            }
            self.write_record(&artifact).await
        })
        .await
    }

    /// Changes the record of an artifact. `None` when there is none.
    async fn change_record(
        &self,
        task_id: &str,
        artifact_id: &str,
        change: impl FnOnce(&mut LocalArtifact),
    ) -> Result<Option<LocalArtifact>> {
        self.in_turn(task_id, artifact_id, async {
            let Some(mut artifact) = self.get(task_id, artifact_id).await? else {
                return Ok(None);
            };
            change(&mut artifact);
            self.write_record(&artifact).await?;
            Ok(Some(artifact))
        })
        .await
    }

    /// Keeps where an artifact was published. `None` when it is gone.
    ///
    /// # Errors
    /// When the disk or the host fails.
    pub async fn set_published(
        &self,
        task_id: &str,
        artifact_id: &str,
        published: LocalArtifactPublished,
    ) -> Result<Option<LocalArtifact>> {
        check_ids(task_id, Some(artifact_id))?;
        self.change_record(task_id, artifact_id, |artifact| {
            artifact.published = Some(published);
        })
        .await
    }

    /// `None` when the artifact is gone.
    ///
    /// # Errors
    /// For an empty name, or when the disk or the host fails.
    pub async fn rename(
        &self,
        task_id: &str,
        artifact_id: &str,
        given_name: &str,
    ) -> Result<Option<LocalArtifact>> {
        check_ids(task_id, Some(artifact_id))?;
        let Some(name) = clean_artifact_name(given_name) else {
            return refused("The name is empty. Give the artifact a short name.");
        };
        self.change_record(task_id, artifact_id, |artifact| {
            artifact.name = name;
            artifact.name_chosen = Some(true);
        })
        .await
    }

    /// # Errors
    /// For a number no version has, when the artifact is gone, or when the disk or the host fails.
    pub async fn delete_versions(
        &self,
        task_id: &str,
        artifact_id: &str,
        numbers: &[Number],
    ) -> Result<LocalArtifact> {
        check_ids(task_id, Some(artifact_id))?;
        if numbers
            .iter()
            .any(|number| version_number(&json!(number)).is_none())
        {
            return refused("That version is gone.");
        }
        self.in_turn(task_id, artifact_id, async {
            let Some(mut artifact) = self.get(task_id, artifact_id).await? else {
                return refused("That artifact is already gone.");
            };
            artifact
                .versions
                .retain(|version| !numbers.contains(&version.number));
            artifact.updated_at = self.machine.now();
            self.write_record(&artifact).await?;
            let folder = self.artifact_folder(task_id, artifact_id)?;
            for number in numbers {
                let version = self.files.join(&[&folder, &version_folder(*number)]);
                self.files.remove_tree(&version).await?;
            }
            Ok(artifact)
        })
        .await
    }

    /// # Errors
    /// When the disk or the host fails.
    pub async fn delete_artifact(&self, task_id: &str, artifact_id: &str) -> Result<()> {
        check_ids(task_id, Some(artifact_id))?;
        self.in_turn(task_id, artifact_id, async {
            let folder = self.artifact_folder(task_id, artifact_id)?;
            self.files.remove_tree(&folder).await
        })
        .await
    }

    /// Deletes all of a task, once what is being saved has ended. A save that comes later does not bring the
    /// folder back.
    ///
    /// # Errors
    /// When the disk or the host fails.
    pub async fn delete_task(&self, task_id: &str) -> Result<()> {
        check_ids(task_id, None)?;
        let turn = self.turns.take_all(task_id);
        turn.begun().await;
        self.turns.count_delete(task_id);
        self.files.remove_tree(&self.task_folder(task_id)?).await
    }

    /// # Errors
    /// When the disk or the host fails.
    pub async fn content_bytes(
        &self,
        task_id: &str,
        artifact_id: &str,
        content: Content,
    ) -> Result<u64> {
        let folder = self.content_folder(task_id, artifact_id, content)?;
        self.files.tree_bytes(&folder).await
    }
}

fn lane_of(input: &SaveVersionInput) -> Option<String> {
    input.saved_in_lane.clone().filter(|lane| !lane.is_empty())
}
