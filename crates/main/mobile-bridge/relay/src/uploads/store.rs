//! The uploads this run of the app holds.
//!
//! Nothing is kept across a restart. A phone that asks about an upload after one is told it is gone, and
//! begins again. An upload belongs to the device that began it and the project it named, and a lookup asks
//! for both, so another device's id reads exactly as a missing one.
//!
//! An upload nobody used is deleted a day after its last piece. A pasted one stays a week, because the agent
//! reads the file whenever it opens it. The timers here delete only folders this store made. What a restart
//! leaves is [`super::sweep`]'s.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared};
use kangentic_db_repositories::media_type_for_filename;
use kangentic_protocol::crypto::random::{RandomError, RandomSource, random_array};
use kangentic_protocol::wire::base64url::base64_url_encode;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::JoinError;

use super::files::{UploadFiles, on_disk};
use super::names::{
    display_name, parse_upload_folder_name, stored_upload_name, upload_folder_name, uploads_root,
};
use crate::report::{BridgeReport, BridgeReports, Failure, system_code};
use crate::timers::Timers;
use kangentic_analytics::js;
use kangentic_analytics::outside::{BoxError, Clock};

/// How long an upload nobody pasted or stored is kept after its last piece.
pub const UNUSED_UPLOAD_RETENTION_MS: i64 = 24 * 60 * 60 * 1000;
/// How long a pasted upload is kept after its paste.
pub const PASTED_UPLOAD_RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// The file that says an upload was pasted, for the sweep after a restart. It holds the time.
pub const PASTED_MARKER: &str = ".pasted";
/// What one device may hold at once, pasted uploads left out.
pub const MAX_UPLOADS_PER_DEVICE: usize = 8;
pub const MAX_UPLOAD_BYTES_PER_DEVICE: u64 = 40 * 1024 * 1024;
/// What one device may keep in all. Without this, one that pastes in a loop would fill the disk.
pub const MAX_KEPT_BYTES_PER_DEVICE: u64 = 1024 * 1024 * 1024;
/// How long a paste waits for a file's copy to the project's SSH host.
pub const HOST_COPY_WAIT: Duration = Duration::from_secs(3);

const REMOVE_RETRIES: u32 = 10;
const REMOVE_RETRY_DELAY: Duration = Duration::from_millis(200);

/// What a phone asks to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewUpload {
    pub device_id: String,
    pub project_id: String,
    pub project_path: PathBuf,
    pub filename: String,
    pub size_bytes: u64,
}

/// What stays the same about an upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadFacts {
    pub upload_id: String,
    pub device_id: String,
    pub project_id: String,
    pub project_path: PathBuf,
    /// The name the phone gave, for a task's attachment to show.
    pub display_name: String,
    pub media_type: String,
    pub size_bytes: u64,
    pub folder_path: PathBuf,
    pub local_path: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Progress {
    received_bytes: u64,
    /// Where the last piece began and how long it was, to know it when it comes again.
    last_piece: Option<(u64, u64)>,
    finished: bool,
    pasted_at: Option<i64>,
}

/// One file a phone sends. It can still be read once the store has let go of it.
#[derive(Debug)]
pub struct StagedUpload {
    pub facts: UploadFacts,
    progress: Mutex<Progress>,
}

impl StagedUpload {
    /// An upload with no bytes yet, which only an empty file has all of.
    #[must_use]
    pub fn new(facts: UploadFacts) -> Self {
        let progress = Progress {
            finished: facts.size_bytes == 0,
            ..Progress::default()
        };
        Self {
            facts,
            progress: Mutex::new(progress),
        }
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn received_bytes(&self) -> u64 {
        self.progress().received_bytes
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.progress().finished
    }

    #[must_use]
    pub fn pasted_at(&self) -> Option<i64> {
        self.progress().pasted_at
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error(transparent)]
    Random(#[from] RandomError),
    #[error(transparent)]
    Disk(#[from] io::Error),
    /// The app is closing.
    #[error(transparent)]
    Stopped(#[from] JoinError),
}

#[derive(Debug, Clone)]
pub enum BeginOutcome {
    Begun(Arc<StagedUpload>),
    /// The device holds as much as it may.
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceOutcome {
    Appended {
        received_bytes: u64,
    },
    /// The last piece again, which is not written twice.
    Repeat {
        received_bytes: u64,
    },
    OutOfOrder,
    TooLarge,
    Finished,
}

/// Where the agent finds a file, or why it cannot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentPathOutcome {
    Path(String),
    NotOnHost { reason: String },
}

/// `None` once the file is on the host, or why it is not.
pub type HostCopying = Pin<Box<dyn Future<Output = Result<Option<String>, BoxError>> + Send>>;

/// The SSH host of a project that is on one. Both are asked with the store locked, so neither may call it.
pub trait ProjectHosts: Send + Sync {
    /// `agentPathsForProjectPath`: what the project's host calls the file. `None` for a project on this
    /// computer.
    fn path_on_host(&self, project_path: &Path, local_path: &Path) -> Option<String>;

    /// `copyAttachmentsToHost`, for one file.
    fn copy_to_host(&self, project_path: &Path, local_path: &Path) -> HostCopying;
}

type HostCopy = Shared<BoxFuture<'static, AgentPathOutcome>>;

struct Record {
    upload: Arc<StagedUpload>,
    /// Ends when the newest piece is written. Pieces write one after another, so two that arrive together
    /// cannot both pass the check of their offset.
    last_write: Option<oneshot::Receiver<()>>,
    /// The copy to the project's host, which starts at `finish`.
    host_copy: Option<HostCopy>,
    /// A tool is storing the upload on a task, so a second call that names it is refused.
    storing: bool,
}

struct State {
    records: HashMap<String, Record>,
    expiries: Timers<String>,
}

pub struct UploadStoreParts {
    pub files: Arc<dyn UploadFiles>,
    pub hosts: Arc<dyn ProjectHosts>,
    pub reports: Arc<dyn BridgeReports>,
    pub random: Arc<dyn RandomSource>,
    pub clock: Arc<dyn Clock>,
    pub runtime: Handle,
}

struct Inner {
    parts: UploadStoreParts,
    state: Mutex<State>,
}

/// The uploads of every paired phone. What it starts goes on when its caller gives up.
#[derive(Clone)]
pub struct UploadStore(Arc<Inner>);

impl UploadStore {
    #[must_use]
    pub fn new(parts: UploadStoreParts) -> Self {
        let expiries = Timers::new(parts.runtime.clone());
        Self(Arc::new(Inner {
            parts,
            state: Mutex::new(State {
                records: HashMap::new(),
                expiries,
            }),
        }))
    }

    /// Makes the upload's folder and an empty file in it. The device's limits are checked, and its place taken,
    /// before anything waits.
    ///
    /// # Errors
    /// When there is no random id, or the folder or the file cannot be made. Nothing is held then.
    pub async fn begin(&self, new: NewUpload) -> Result<BeginOutcome, UploadError> {
        let Some(upload) = self.0.hold(new)? else {
            return Ok(BeginOutcome::Limit);
        };
        let inner = Arc::clone(&self.0);
        let made = self.0.parts.runtime.spawn(async move {
            inner.make_file(&upload).await?;
            inner.arm_expiry(&upload.facts.upload_id, UNUSED_UPLOAD_RETENTION_MS);
            Ok(BeginOutcome::Begun(upload))
        });
        made.await?
    }

    /// The device's upload with that id, and in that project when one is named.
    #[must_use]
    pub fn resolve(
        &self,
        upload_id: &str,
        device_id: &str,
        project_id: Option<&str>,
    ) -> Option<Arc<StagedUpload>> {
        let state = self.0.state();
        let upload = &state.records.get(upload_id)?.upload;
        let facts = &upload.facts;
        let is_theirs =
            facts.device_id == device_id && project_id.is_none_or(|id| facts.project_id == id);
        is_theirs.then(|| Arc::clone(upload))
    }

    /// Writes a piece after the ones asked for before it.
    ///
    /// # Errors
    /// When the file cannot be written. The phone can send the piece again.
    pub fn append_piece(
        &self,
        upload: &Arc<StagedUpload>,
        offset: u64,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<PieceOutcome, UploadError>> + Send + use<> {
        let (written, last_write) = oneshot::channel::<()>();
        let mut state = self.0.state();
        let record = state.records.get_mut(&upload.facts.upload_id);
        let writing = record.map(|record| {
            let earlier = record.last_write.replace(last_write);
            let (inner, upload) = (Arc::clone(&self.0), Arc::clone(upload));
            self.0.parts.runtime.spawn(async move {
                if let Some(earlier) = earlier {
                    // The sender is dropped, never used, so the wait ends in an error.
                    let _ = earlier.await;
                }
                let outcome = inner.write_piece(&upload, offset, bytes).await;
                drop(written);
                outcome
            })
        });
        drop(state);
        async move {
            match writing {
                Some(writing) => writing.await?,
                None => Ok(PieceOutcome::OutOfOrder),
            }
        }
    }

    /// Marks the upload as whole, and starts its copy to the project's host. `false` when bytes are missing.
    #[must_use]
    pub fn finish(&self, upload: &StagedUpload) -> bool {
        {
            let mut progress = upload.progress();
            if progress.received_bytes != upload.facts.size_bytes {
                return false;
            }
            progress.finished = true;
        }
        if let Some(record) = self.0.state().records.get_mut(&upload.facts.upload_id) {
            self.0.host_copy(record);
        }
        true
    }

    /// Where the agent finds the file. It waits a moment for the copy to a host, and starts one that failed
    /// again the next time it is asked.
    pub async fn agent_path_for(&self, upload: &StagedUpload) -> AgentPathOutcome {
        let upload_id = &upload.facts.upload_id;
        let copy = match self.0.state().records.get_mut(upload_id) {
            Some(record) => self.0.host_copy(record),
            None => return not_on_host("the upload is gone"),
        };
        let Some(copy) = copy else {
            return AgentPathOutcome::Path(upload.facts.local_path.to_string_lossy().into_owned());
        };
        let Ok(outcome) = tokio::time::timeout(HOST_COPY_WAIT, copy.clone()).await else {
            return not_on_host("the copy to the host did not finish in time");
        };
        if matches!(outcome, AgentPathOutcome::NotOnHost { .. })
            && let Some(record) = self.0.state().records.get_mut(upload_id)
            && record
                .host_copy
                .as_ref()
                .is_some_and(|newest| newest.ptr_eq(&copy))
        {
            record.host_copy = None;
        }
        outcome
    }

    /// Keeps the upload for a week from now, and writes that down for the sweep.
    pub async fn mark_pasted(&self, upload: &StagedUpload) {
        let pasted_at = self.0.parts.clock.now();
        if !self.0.state().records.contains_key(&upload.facts.upload_id) {
            return;
        }
        upload.progress().pasted_at = Some(pasted_at);
        self.0
            .arm_expiry(&upload.facts.upload_id, PASTED_UPLOAD_RETENTION_MS);
        let marker = upload.facts.folder_path.join(PASTED_MARKER);
        let marked = on_disk(&self.0.parts.files, move |files| {
            files.write(&marker, &js::iso_time(pasted_at))
        });
        if let Err(error) = marked.await {
            self.0.report("upload_pasted_marker", &error);
        }
    }

    /// Deletes the device's upload. `false` when there is none.
    pub async fn discard(&self, upload_id: &str, device_id: &str) -> bool {
        if self.resolve(upload_id, device_id, None).is_none() {
            return false;
        }
        self.remove(upload_id).await;
        true
    }

    /// Deletes an upload that a task now has its own copy of.
    pub async fn consume(&self, upload: &StagedUpload) {
        self.remove(&upload.facts.upload_id).await;
    }

    async fn remove(&self, upload_id: &str) {
        let removing = Arc::clone(&self.0).remove(upload_id);
        // It can only fail when the app is closing, and the sweep deletes the folder then.
        let _ = self.0.parts.runtime.spawn(removing).await;
    }

    #[must_use]
    pub fn holds_folder(&self, folder_name: &str) -> bool {
        parse_upload_folder_name(folder_name)
            .is_some_and(|folder| self.0.state().records.contains_key(&folder.upload_id))
    }

    /// Takes the uploads for storing on a task: all of them, or none when one is gone or already taken.
    #[must_use]
    pub fn begin_storing(&self, uploads: &[Arc<StagedUpload>]) -> bool {
        let records = &mut self.0.state().records;
        let is_free = |upload: &Arc<StagedUpload>| {
            records
                .get(&upload.facts.upload_id)
                .is_some_and(|record| !record.storing)
        };
        let all_free = uploads.iter().all(is_free);
        if all_free {
            set_storing(records, uploads, true);
        }
        all_free
    }

    pub fn end_storing(&self, uploads: &[Arc<StagedUpload>]) {
        set_storing(&mut self.0.state().records, uploads, false);
    }

    /// Forgets every upload and leaves the files to the sweep.
    pub fn clear(&self) {
        let mut state = self.0.state();
        state.expiries.clear_all();
        state.records.clear();
    }
}

fn set_storing(
    records: &mut HashMap<String, Record>,
    uploads: &[Arc<StagedUpload>],
    storing: bool,
) {
    for upload in uploads {
        if let Some(record) = records.get_mut(&upload.facts.upload_id) {
            record.storing = storing;
        }
    }
}

fn not_on_host(reason: &str) -> AgentPathOutcome {
    AgentPathOutcome::NotOnHost {
        reason: reason.to_owned(),
    }
}

/// The failures Node's `fs.rm` tries again after.
fn may_pass(error: &io::Error) -> bool {
    matches!(
        system_code(error),
        Some("EBUSY" | "EMFILE" | "ENFILE" | "ENOTEMPTY" | "EPERM")
    )
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn report(&self, stage: &str, error: &(dyn std::error::Error + 'static)) {
        let report = BridgeReport::at(stage, Failure::of(error));
        self.parts.reports.report(report);
    }

    /// Takes a place for the upload. `None` when the device has no room.
    fn hold(&self, new: NewUpload) -> Result<Option<Arc<StagedUpload>>, RandomError> {
        let mut state = self.state();
        let (mut held, mut held_bytes, mut kept_bytes) = (0, 0_u64, 0_u64);
        let records = state.records.values();
        for upload in records.map(|record| &record.upload) {
            if upload.facts.device_id != new.device_id {
                continue;
            }
            kept_bytes = kept_bytes.saturating_add(upload.facts.size_bytes);
            if upload.pasted_at().is_none() {
                held += 1;
                held_bytes = held_bytes.saturating_add(upload.facts.size_bytes);
            }
        }
        if held >= MAX_UPLOADS_PER_DEVICE
            || held_bytes.saturating_add(new.size_bytes) > MAX_UPLOAD_BYTES_PER_DEVICE
            || kept_bytes.saturating_add(new.size_bytes) > MAX_KEPT_BYTES_PER_DEVICE
        {
            return Ok(None);
        }

        let upload_id = base64_url_encode(&random_array::<16>(&*self.parts.random)?);
        let folder_name = upload_folder_name(self.parts.clock.now(), &upload_id);
        let folder_path = uploads_root(&new.project_path).join(folder_name);
        let stored_name = stored_upload_name(&new.filename);
        let upload = Arc::new(StagedUpload::new(UploadFacts {
            upload_id: upload_id.clone(),
            device_id: new.device_id,
            project_id: new.project_id,
            project_path: new.project_path,
            display_name: display_name(&new.filename),
            media_type: media_type_for_filename(&stored_name).to_owned(),
            size_bytes: new.size_bytes,
            local_path: folder_path.join(stored_name),
            folder_path,
        }));
        let record = Record {
            upload: Arc::clone(&upload),
            last_write: None,
            host_copy: None,
            storing: false,
        };
        state.records.insert(upload_id, record);
        Ok(Some(upload))
    }

    async fn make_file(&self, upload: &StagedUpload) -> io::Result<()> {
        let facts = &upload.facts;
        let (folder, file) = (facts.folder_path.clone(), facts.local_path.clone());
        let made = on_disk(&self.parts.files, move |files| {
            files.create_folder(&folder)?;
            files.write(&file, "")
        });
        let Err(error) = made.await else {
            return Ok(());
        };
        self.state().records.remove(&facts.upload_id);
        let folder = facts.folder_path.clone();
        // What stopped the folder from being made is what the caller hears of.
        let _ = on_disk(&self.parts.files, move |files| files.remove_folder(&folder)).await;
        Err(error)
    }

    async fn write_piece(
        self: Arc<Self>,
        upload: &StagedUpload,
        offset: u64,
        bytes: Vec<u8>,
    ) -> Result<PieceOutcome, UploadError> {
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        {
            let progress = upload.progress();
            let received_bytes = progress.received_bytes;
            if progress.last_piece == Some((offset, length)) {
                return Ok(PieceOutcome::Repeat { received_bytes });
            }
            if progress.finished {
                return Ok(PieceOutcome::Finished);
            }
            if offset.saturating_add(length) > upload.facts.size_bytes {
                return Ok(PieceOutcome::TooLarge);
            }
            if offset != received_bytes {
                return Ok(PieceOutcome::OutOfOrder);
            }
        }
        let path = upload.facts.local_path.clone();
        // At its offset, not at the end, because a write that failed may have left bytes past what counts.
        on_disk(&self.parts.files, move |files| {
            files.write_at(&path, offset, &bytes)
        })
        .await?;
        let received_bytes = {
            let mut progress = upload.progress();
            progress.received_bytes += length;
            progress.last_piece = Some((offset, length));
            progress.received_bytes
        };
        self.arm_expiry(&upload.facts.upload_id, UNUSED_UPLOAD_RETENTION_MS);
        Ok(PieceOutcome::Appended { received_bytes })
    }

    /// The record's copy to the project's host, started when there is none. `None` for a project here.
    fn host_copy(&self, record: &mut Record) -> Option<HostCopy> {
        if record.host_copy.is_none() {
            record.host_copy = self.start_host_copy(&record.upload.facts);
        }
        record.host_copy.clone()
    }

    fn start_host_copy(&self, facts: &UploadFacts) -> Option<HostCopy> {
        let hosts = &self.parts.hosts;
        let host_path = hosts.path_on_host(&facts.project_path, &facts.local_path)?;
        let copying = hosts.copy_to_host(&facts.project_path, &facts.local_path);
        let reports = Arc::clone(&self.parts.reports);
        let copy = self.parts.runtime.spawn(async move {
            match copying.await {
                Ok(None) => AgentPathOutcome::Path(host_path),
                Ok(Some(reason)) => AgentPathOutcome::NotOnHost { reason },
                Err(error) => {
                    reports.report(BridgeReport::at("upload_host_copy", Failure::of(&*error)));
                    not_on_host(&error.to_string())
                }
            }
        });
        let outcome =
            copy.map(|copied| copied.unwrap_or_else(|stopped| not_on_host(&stopped.to_string())));
        Some(outcome.boxed().shared())
    }

    /// Deletes the upload after `delay_ms`, in place of the time set before. Nothing for one that is gone.
    fn arm_expiry(self: &Arc<Self>, upload_id: &str, delay_ms: i64) {
        let mut state = self.state();
        if !state.records.contains_key(upload_id) {
            return;
        }
        let inner: Weak<Self> = Arc::downgrade(self);
        let expired = upload_id.to_owned();
        state
            .expiries
            .arm(upload_id.to_owned(), delay_ms, move |timer| {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                if inner.state().expiries.take(&expired, timer) {
                    let runtime = inner.parts.runtime.clone();
                    runtime.spawn(inner.remove(&expired));
                }
            });
    }

    /// Forgets the upload at once. What is returned deletes its folder, after the pieces under way, and in the
    /// background when a copy to a host still reads from it.
    fn remove(self: Arc<Self>, upload_id: &str) -> impl Future<Output = ()> + Send + use<> {
        let record = {
            let mut state = self.state();
            state.expiries.clear(&upload_id.to_owned());
            state.records.remove(upload_id)
        };
        async move {
            let Some(record) = record else {
                return;
            };
            if let Some(last_write) = record.last_write {
                let _ = last_write.await;
            }
            let folder = record.upload.facts.folder_path.clone();
            match record.host_copy {
                Some(copy) => {
                    let runtime = self.parts.runtime.clone();
                    runtime.spawn(async move {
                        copy.await;
                        self.delete_folder(&folder).await;
                    });
                }
                None => self.delete_folder(&folder).await,
            }
        }
    }

    async fn delete_folder(&self, folder: &Path) {
        let mut retries = 0;
        loop {
            let path = folder.to_owned();
            let deleted = on_disk(&self.parts.files, move |files| files.remove_folder(&path)).await;
            match deleted {
                Ok(()) => return,
                Err(error) if retries < REMOVE_RETRIES && may_pass(&error) => {
                    retries += 1;
                    tokio::time::sleep(REMOVE_RETRY_DELAY * retries).await;
                }
                Err(error) => return self.report("upload_remove", &error),
            }
        }
    }
}
