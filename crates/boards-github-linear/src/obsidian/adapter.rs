//! `ObsidianNotesAdapter` and `ObsidianChecklistAdapter`, and the folders they are added by.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};
use kangentic_browser_driver::file_url;
use kangentic_shared_types::{
    ExternalIssue, ExternalIssueStateCategory, ExternalSource, FileAttachmentRef, ImportCheckCliResult,
    ImportFetchInput, ImportFetchResult, Number,
};
use url::Url;

use super::reader::{VaultItem, VaultItemKind, VaultRead, folder_problem, read_vault_items};
use super::vault::{SystemVaultFiles, VaultFiles, find_vault_root, from_vault_path, resolve};
use crate::error::BoardError;
use crate::outside::{Clock, Http};
use crate::shared::adapter::{
    BoardAdapter, DownloadedAttachment, Downloads, FindImported, PrerequisiteResult, SourceProject, Supported,
};
use crate::shared::download_file::{MAX_ATTACHMENT_SIZE, download_all, media_type_from_filename};
use crate::shared::in_order::{blocking, lock};
use crate::shared::mapping::extract_inline_image_urls;
use crate::shared::source_store::SourceUrlParser;

/// How long one read of a vault answers for. A look for new items asks twice in a row.
const READ_REUSE: Duration = Duration::from_secs(5);

/// Reads the folder a source is added by.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse: |folder| parse_folder(&SystemVaultFiles, folder),
    build_label: |folder| label_of(&SystemVaultFiles, folder),
};

/// `parseObsidianFolder`
pub(super) fn parse_folder(files: &dyn VaultFiles, folder: &str) -> Result<String, BoardError> {
    let resolved = resolve(folder);
    let shown = resolved.to_string_lossy();
    if files.is_folder(&resolved) && find_vault_root(files, &resolved).is_some() {
        Ok(shown.into_owned())
    } else {
        Err(BoardError::Refusal(format!("Not in a vault: {shown}")))
    }
}

/// `buildObsidianLabel`: the vault, then the folder when that is not the vault itself.
pub(super) fn label_of(files: &dyn VaultFiles, folder: &str) -> String {
    let name_of = |path: &Path| {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    };
    let folder_name = name_of(Path::new(folder));
    let resolved = resolve(folder);
    match find_vault_root(files, &resolved) {
        None => folder_name,
        Some(vault_root) if vault_root == resolved => name_of(&vault_root),
        Some(vault_root) => format!("{}: {folder_name}", name_of(&vault_root)),
    }
}

type Reading = Shared<BoxFuture<'static, Result<Arc<VaultRead>, BoardError>>>;

/// `ObsidianAdapter`
pub struct ObsidianAdapter {
    id: ExternalSource,
    kind: VaultItemKind,
    http: Arc<dyn Http>,
    clock: Arc<dyn Clock>,
    files: Arc<dyn VaultFiles>,
    recent: Arc<Mutex<HashMap<String, Reading>>>,
}

fn forget(recent: &Mutex<HashMap<String, Reading>>, repository: &str, reading: &Reading) {
    let mut recent = lock(recent);
    if recent
        .get(repository)
        .is_some_and(|current| current.ptr_eq(reading))
    {
        recent.remove(repository);
    }
}

impl ObsidianAdapter {
    /// `ObsidianNotesAdapter`: every note is an item.
    #[must_use]
    pub fn notes(http: Arc<dyn Http>, clock: Arc<dyn Clock>, files: Arc<dyn VaultFiles>) -> Self {
        Self {
            id: ExternalSource::ObsidianNotes,
            kind: VaultItemKind::Notes,
            http,
            clock,
            files,
            recent: Arc::default(),
        }
    }

    /// `ObsidianChecklistAdapter`: every checkbox is an item.
    #[must_use]
    pub fn checklist(http: Arc<dyn Http>, clock: Arc<dyn Clock>, files: Arc<dyn VaultFiles>) -> Self {
        Self {
            id: ExternalSource::ObsidianChecklist,
            kind: VaultItemKind::Checklist,
            ..Self::notes(http, clock, files)
        }
    }

    /// Everything in the folder, from a read of the last seconds when there is one. A read that failed is
    /// not kept.
    async fn read(&self, repository: &str) -> Result<Arc<VaultRead>, BoardError> {
        let reading = self.reading(repository);
        let read = reading.clone().await;
        if read.is_err() {
            forget(&self.recent, repository, &reading);
        }
        read
    }

    fn reading(&self, repository: &str) -> Reading {
        let mut recent = lock(&self.recent);
        if let Some(reading) = recent.get(repository) {
            return reading.clone();
        }
        let (files, folder, kind) = (self.files.clone(), repository.to_owned(), self.kind);
        let read = async move {
            let read = blocking(move || read_vault_items(&*files, &folder, kind));
            read.await?.map(Arc::new)
        };
        let reading = read.boxed().shared();
        recent.insert(repository.to_owned(), reading.clone());
        drop(recent);
        let (recent, repository, ending) = (self.recent.clone(), repository.to_owned(), reading.clone());
        tokio::spawn(async move {
            tokio::time::sleep(READ_REUSE).await;
            forget(&recent, &repository, &ending);
        });
        reading
    }

    fn to_issue(
        &self,
        item: &VaultItem,
        vault_root: &Path,
        already_imported: bool,
        now: i64,
    ) -> ExternalIssue {
        let address = |vault_path: &str| file_url(&from_vault_path(vault_root, vault_path).to_string_lossy());
        let files: Vec<FileAttachmentRef> = item
            .embedded_files
            .iter()
            .map(|file| FileAttachmentRef {
                url: address(&file.vault_path),
                filename: file.vault_path.rsplit('/').next().unwrap_or_default().to_owned(),
                size_bytes: Number::new(file.size_bytes as f64),
                external_ref: Some(file.vault_path.clone()),
            })
            .collect();
        let image_count = extract_inline_image_urls(&item.body, now).len();
        ExternalIssue {
            external_id: item.external_id.clone(),
            external_source: self.id.into(),
            external_url: address(&item.note_vault_path),
            title: item.title.clone(),
            body: item.body.clone(),
            labels: item.labels.clone(),
            assignee: None,
            state: item.state.clone(),
            state_category: if item.closed {
                ExternalIssueStateCategory::Closed.into()
            } else {
                ExternalIssueStateCategory::Open.into()
            },
            work_item_type: None,
            display_id: Some(item.display_text.clone()).filter(|text| !text.is_empty()),
            priority: item.priority_name.clone(),
            due_date: None,
            state_order: item.state_order.map(|place| Number::new(place as f64)),
            created_at: item.created_at.clone(),
            updated_at: item.updated_at.clone(),
            already_imported,
            attachment_count: Number::new((files.len() + image_count) as f64),
            file_attachments: Some(files).filter(|files| !files.is_empty()),
        }
    }
}

/// `embeddedFilePath`: the file an address names, when it is in a vault. The address has been in the
/// app's window, so it is not trusted: no file outside a vault, and none in a hidden folder.
fn embedded_file_path(files: &dyn VaultFiles, address: &str) -> Option<PathBuf> {
    let url = Url::parse(address).ok()?;
    if url.scheme() != "file" || url.host().is_some() {
        return None;
    }
    // Node refuses an escaped separator.
    let path = url.path().to_ascii_lowercase();
    if path.contains("%2f") || (cfg!(windows) && path.contains("%5c")) {
        return None;
    }
    let path = url.to_file_path().ok()?;
    let vault_root = find_vault_root(files, path.parent()?)?;
    let real = files.real_path(&path).ok()?;
    let real_root = files.real_path(&vault_root).ok()?;
    let mut inside = real.strip_prefix(&real_root).ok()?.iter().peekable();
    inside.peek()?;
    if inside.any(|part| part.to_string_lossy().starts_with('.')) {
        return None;
    }
    files.is_file(&real).then_some(real)
}

/// `readEmbeddedFile`
fn read_embedded_file(files: &dyn VaultFiles, reference: &FileAttachmentRef) -> Option<DownloadedAttachment> {
    let path = embedded_file_path(files, &reference.url)?;
    if files.stats(&path).ok()?.size > MAX_ATTACHMENT_SIZE as u64 {
        return None;
    }
    let bytes = files.read(&path).ok()?;
    Some(DownloadedAttachment {
        filename: reference.filename.clone(),
        data: STANDARD.encode(&bytes),
        media_type: media_type_from_filename(&reference.filename).to_owned(),
        size_bytes: bytes.len(),
        source_url: reference.url.clone(),
    })
}

#[async_trait]
impl BoardAdapter for ObsidianAdapter {
    fn id(&self) -> ExternalSource {
        self.id
    }

    fn display_name(&self) -> &'static str {
        "Obsidian"
    }

    fn icon(&self) -> &'static str {
        "obsidian"
    }

    async fn check_prerequisites(&self, _repository: Option<&str>) -> Result<PrerequisiteResult, BoardError> {
        Ok(PrerequisiteResult {
            cli_ok: true,
            auth_ok: true,
            message: None,
        })
    }

    async fn check_cli(
        &self,
        repository: Option<&str>,
        _project: Option<&SourceProject>,
    ) -> Result<ImportCheckCliResult, BoardError> {
        let folder = repository.unwrap_or_default().to_owned();
        let files = self.files.clone();
        let problem = blocking(move || {
            Some(folder)
                .filter(|folder| !folder.is_empty())
                .and_then(|folder| folder_problem(&*files, &folder))
        });
        let message = problem.await?;
        let is_ok = message.is_none();
        Ok(PrerequisiteResult {
            cli_ok: is_ok,
            auth_ok: is_ok,
            message,
        }
        .into())
    }

    /// Everything is on the first page.
    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported<'_>,
        _project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        if input.page > 1.0 {
            return Ok(ImportFetchResult {
                issues: Vec::new(),
                total_count: Number::ZERO,
                has_next_page: false,
            });
        }
        let read = self.read(&input.repository).await?;
        let ids: Vec<String> = read.items.iter().map(|item| item.external_id.clone()).collect();
        let already_imported = find_already_imported(self.id, &ids)?;
        let now = self.clock.now_ms();
        let issues: Vec<ExternalIssue> = read
            .items
            .iter()
            .map(|item| {
                let is_imported = already_imported.contains(&item.external_id);
                self.to_issue(item, &read.vault_root, is_imported, now)
            })
            .collect();
        Ok(ImportFetchResult {
            total_count: Number::new(issues.len() as f64),
            issues,
            has_next_page: false,
        })
    }

    fn list_external_ids<'call>(
        &'call self,
        _source: ExternalSource,
        repository: &'call str,
        _project: Option<&'call SourceProject>,
    ) -> Supported<'call, Vec<String>> {
        Some(Box::pin(async move {
            let read = self.read(repository).await?;
            Ok(read.items.iter().map(|item| item.external_id.clone()).collect())
        }))
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        let images: Vec<(String, String)> = extract_inline_image_urls(markdown_body, self.clock.now_ms())
            .into_iter()
            .map(|image| (image.url, image.filename))
            .collect();
        Ok(download_all(&*self.http, &images, &[]).await)
    }

    fn download_file_attachments<'call>(
        &'call self,
        attachments: &'call [FileAttachmentRef],
    ) -> Supported<'call, Downloads> {
        let (files, references) = (self.files.clone(), attachments.to_vec());
        Some(Box::pin(blocking(move || {
            let read = references
                .iter()
                .filter_map(|reference| read_embedded_file(&*files, reference));
            let attachments: Vec<DownloadedAttachment> = read.collect();
            Downloads {
                skipped_count: references.len() - attachments.len(),
                attachments,
            }
        })))
    }
}
