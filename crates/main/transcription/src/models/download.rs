//! Downloads model files. The embedding model uses it too.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use reqwest::Url;
use tokio::sync::watch;

use super::disk::{ModelDisk, blocking};
use super::http::{DownloadHttp, HttpAnswer};
use super::registry::ModelDef;
use crate::locks::lock;
use crate::node_error::NodeError;

const MAX_REDIRECTS: u32 = 5;
/// The name of an error that is the host's fault or the network's. No report is sent for one.
const UNAVAILABLE: &str = "ModelDownloadUnavailableError";

impl NodeError {
    /// The host or the network did not serve the file, and a later try may get it.
    pub(crate) fn unavailable(message: impl Into<String>) -> Self {
        Self {
            name: UNAVAILABLE,
            ..Self::plain(message)
        }
    }
}

/// One file to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadFile {
    pub url: String,
    /// Its place under the model's folder.
    pub file: String,
}

/// A set of files with their size together, in MiB.
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadableModel {
    pub files: Vec<DownloadFile>,
    pub approx_size_mb: f64,
}

impl From<&ModelDef> for DownloadableModel {
    fn from(model: &ModelDef) -> Self {
        let files = model.files.list.iter().map(|file| DownloadFile {
            url: model.url(file),
            file: file.file.to_owned(),
        });
        Self {
            files: files.collect(),
            approx_size_mb: model.approx_size_mb.into(),
        }
    }
}

/// How far a download is. The total is an estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

/// One file's download, as its callers see it.
#[derive(Default)]
struct FileState {
    received_bytes: u64,
    outcome: Option<Result<(), NodeError>>,
}

/// Downloads files, each one once: a second caller joins a download that is running.
///
/// Every caller in the app shares one, by cloning it. A download goes on when its caller stops waiting.
#[derive(Clone)]
pub struct Downloader {
    disk: Arc<dyn ModelDisk>,
    http: Arc<dyn DownloadHttp>,
    running: Arc<Mutex<HashMap<PathBuf, watch::Receiver<FileState>>>>,
}

impl Downloader {
    pub fn new(disk: Arc<dyn ModelDisk>, http: Arc<dyn DownloadHttp>) -> Self {
        Self {
            disk,
            http,
            running: Arc::default(),
        }
    }

    pub(crate) fn disk(&self) -> &Arc<dyn ModelDisk> {
        &self.disk
    }

    /// Gets each file that is not in `folder` yet, one after another.
    pub async fn download(
        &self,
        model: &DownloadableModel,
        folder: &Path,
        on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
    ) -> Result<(), NodeError> {
        self.create_folder(folder.to_owned()).await?;
        let total_bytes = mebibytes(model.approx_size_mb).max(1);
        let mut downloaded_bytes = 0;
        for file in &model.files {
            let target = folder.join(&file.file);
            let (disk, wanted) = (Arc::clone(&self.disk), target.clone());
            if blocking(move || disk.exists(&wanted)).await? {
                continue;
            }
            // A file may sit deeper than the model's own folder.
            if let Some(parent) = target.parent() {
                self.create_folder(parent.to_owned()).await?;
            }
            let mut state = self.start_or_join(&file.url, target);
            let mut seen_bytes = 0;
            loop {
                let (received_bytes, outcome) = {
                    let state = state.borrow_and_update();
                    (state.received_bytes, state.outcome.clone())
                };
                if received_bytes > seen_bytes {
                    downloaded_bytes += received_bytes - seen_bytes;
                    seen_bytes = received_bytes;
                    on_progress(DownloadProgress {
                        downloaded_bytes,
                        total_bytes,
                    });
                }
                match outcome {
                    Some(outcome) => break outcome?,
                    None => state.changed().await.map_err(|_| {
                        NodeError::plain(format!("The download of {} stopped", file.url))
                    })?,
                }
            }
        }
        on_progress(DownloadProgress {
            downloaded_bytes: total_bytes,
            total_bytes,
        });
        Ok(())
    }

    async fn create_folder(&self, folder: PathBuf) -> Result<(), NodeError> {
        let disk = Arc::clone(&self.disk);
        blocking(move || {
            disk.create_folders(&folder)
                .map_err(|error| NodeError::file(&error, "mkdir", &folder))
        })
        .await?
    }

    fn start_or_join(&self, url: &str, target: PathBuf) -> watch::Receiver<FileState> {
        let mut running = lock(&self.running);
        if let Some(state) = running.get(&target) {
            return state.clone();
        }
        let (sender, receiver) = watch::channel(FileState::default());
        running.insert(target.clone(), receiver.clone());
        let (downloader, url) = (self.clone(), url.to_owned());
        tokio::spawn(async move {
            let outcome = downloader.fetch(url, &target, &sender).await;
            // The entry goes first, so a caller that sees the failure can start a new download.
            lock(&downloader.running).remove(&target);
            sender.send_modify(|state| state.outcome = Some(outcome));
        });
        receiver
    }

    /// Follows the redirects to the file and puts it at `target`.
    async fn fetch(
        &self,
        mut url: String,
        target: &Path,
        state: &watch::Sender<FileState>,
    ) -> Result<(), NodeError> {
        // Another download may have finished between the caller's look and this start.
        let (disk, wanted) = (Arc::clone(&self.disk), target.to_owned());
        if blocking(move || disk.exists(&wanted)).await? {
            return Ok(());
        }
        let mut redirects_left = MAX_REDIRECTS;
        loop {
            let answer = match self.http.get(&url).await {
                Ok(answer) => answer,
                Err(failure) => {
                    // The original clears an older download's part here, but not for an address it
                    // cannot use.
                    if !matches!(
                        failure.code,
                        Some("ERR_INVALID_URL" | "ERR_INVALID_PROTOCOL")
                    ) {
                        self.remove_part(target).await?;
                    }
                    return Err(failure);
                }
            };
            match answer {
                HttpAnswer {
                    status: 300..400,
                    location: Some(location),
                    ..
                } if !location.is_empty() => {
                    if redirects_left == 0 {
                        return Err(NodeError::plain(format!(
                            "Too many redirects downloading {url}"
                        )));
                    }
                    redirects_left -= 1;
                    // The original has no answer to an address it cannot read: the error ended the app.
                    url = Url::parse(&url)
                        .and_then(|base| base.join(&location))
                        .map_err(|_| NodeError::invalid_url())?
                        .into();
                }
                HttpAnswer {
                    status: 200, body, ..
                } => {
                    let received = self.receive(body, &part_of(target), target, state).await;
                    if received.is_err() {
                        self.remove_part(target).await?;
                    }
                    return received;
                }
                HttpAnswer { status, .. } => {
                    let message = format!("Download failed ({status}) for {url}");
                    return Err(if matches!(status, 408 | 429 | 500..) {
                        NodeError::unavailable(message)
                    } else {
                        NodeError::plain(message)
                    });
                }
            }
        }
    }

    async fn remove_part(&self, target: &Path) -> Result<(), NodeError> {
        let (disk, part) = (Arc::clone(&self.disk), part_of(target));
        // Often there is none. The error of the download is the one that is told.
        blocking(move || disk.remove_file(&part)).await?.ok();
        Ok(())
    }

    /// Writes the body beside `target` and moves it there once it is whole.
    async fn receive(
        &self,
        mut body: Box<dyn super::http::HttpBody>,
        part: &Path,
        target: &Path,
        state: &watch::Sender<FileState>,
    ) -> Result<(), NodeError> {
        let (disk, path) = (Arc::clone(&self.disk), part.to_owned());
        let mut file: Box<dyn Write + Send> = blocking(move || {
            disk.create_file(&path)
                .map_err(|error| NodeError::file(&error, "open", &path))
        })
        .await??;
        while let Some(bytes) = body.chunk().await? {
            state.send_modify(|state| state.received_bytes += bytes.len() as u64);
            file = blocking(move || {
                file.write_all(&bytes)
                    .map(|()| file)
                    .map_err(|error| NodeError::file_call(&error, "write"))
            })
            .await??;
        }
        let (disk, from, to) = (Arc::clone(&self.disk), part.to_owned(), target.to_owned());
        blocking(move || {
            // Windows does not rename a file that is still open.
            drop(file);
            disk.rename(&from, &to).map_err(|error| {
                let failure = NodeError::file(&error, "rename", &from);
                NodeError {
                    message: format!("{} -> '{}'", failure.message, to.display()),
                    ..failure
                }
            })
        })
        .await?
    }
}

fn part_of(target: &Path) -> PathBuf {
    let mut part = target.as_os_str().to_owned();
    part.push(".part");
    part.into()
}

/// MiB as whole bytes.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a size is a small positive number"
)]
pub(crate) fn mebibytes(size: f64) -> u64 {
    (size * 1024.0 * 1024.0).round() as u64
}
