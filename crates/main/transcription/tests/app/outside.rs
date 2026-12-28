//! What the service reaches outside the worker: a disk, a download host and the app's reports.

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_transcription::engines::BoxFuture;
use kangentic_transcription::models::registry::{MODELS, ModelDef, get_model};
use kangentic_transcription::models::{DownloadHttp, HttpAnswer, HttpBody, ModelDisk, NextBytes};
use kangentic_transcription::node_error::NodeError;
use kangentic_transcription::service::{FailureReport, ServiceReports};
use tokio::sync::watch;

pub fn model(id: &str) -> &'static ModelDef {
    get_model(id).unwrap()
}

pub fn folder_of(id: &str) -> PathBuf {
    Path::new("/models").join(id)
}

/// Remembers names of files, not what is in them.
#[derive(Default)]
pub struct FakeDisk {
    files: Mutex<BTreeSet<PathBuf>>,
    /// The folders that were deleted, by name.
    pub deleted: Mutex<Vec<String>>,
    pub refuses_delete: AtomicBool,
}

impl FakeDisk {
    pub fn install(&self, id: &str) {
        let files = model(id).files.list.iter();
        let paths = files.map(|file| folder_of(id).join(file.file));
        self.files.lock().unwrap().extend(paths);
    }

    pub fn lose_everything(&self) {
        self.files.lock().unwrap().clear();
    }

    pub fn deletes(&self) -> usize {
        self.deleted.lock().unwrap().len()
    }
}

impl ModelDisk for FakeDisk {
    fn exists(&self, path: &Path) -> bool {
        self.files.lock().unwrap().contains(path)
    }

    fn create_folders(&self, _path: &Path) -> io::Result<()> {
        Ok(())
    }

    fn create_file(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        self.files.lock().unwrap().insert(path.to_owned());
        Ok(Box::new(io::sink()))
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let mut files = self.files.lock().unwrap();
        assert!(files.remove(from), "{} is gone", from.display());
        files.insert(to.to_owned());
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.files.lock().unwrap().remove(path);
        Ok(())
    }

    fn remove_tree(&self, path: &Path) -> io::Result<()> {
        if self.refuses_delete.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        self.files
            .lock()
            .unwrap()
            .retain(|file| !file.starts_with(path));
        let name = path.file_name().unwrap().to_str().unwrap();
        self.deleted.lock().unwrap().push(name.to_owned());
        Ok(())
    }
}

/// The bytes of one piece. Each file comes in two.
pub const PIECE: usize = 1_000_000;

/// Answers for every file of every model.
pub struct FakeHost {
    /// The model each request was for.
    pub requests: Mutex<Vec<&'static str>>,
    /// The time each piece takes.
    pub pace: Mutex<Duration>,
    /// Files of this model stop after their first piece, until it is let go of.
    held: watch::Sender<Option<&'static str>>,
    failing: Mutex<Option<(&'static str, NodeError)>>,
}

impl Default for FakeHost {
    fn default() -> Self {
        Self {
            requests: Mutex::default(),
            pace: Mutex::default(),
            held: watch::channel(None).0,
            failing: Mutex::default(),
        }
    }
}

impl FakeHost {
    pub fn hold(&self, id: &'static str) {
        self.held.send_replace(Some(id));
    }

    pub fn let_go(&self) {
        self.held.send_replace(None);
    }

    /// Every request for this model fails from now on.
    pub fn fail(&self, id: &'static str, code: Option<&'static str>, message: &str) {
        let error = NodeError {
            name: "Error",
            code,
            syscall: None,
            message: message.to_owned(),
        };
        *self.failing.lock().unwrap() = Some((id, error));
    }

    pub fn requests_for(&self, id: &str) -> usize {
        let requests = self.requests.lock().unwrap();
        requests
            .iter()
            .filter(|requested| **requested == id)
            .count()
    }
}

impl DownloadHttp for FakeHost {
    fn get(&self, url: &str) -> BoxFuture<Result<HttpAnswer, NodeError>> {
        let has_file =
            |model: &&ModelDef| model.files.list.iter().any(|file| model.url(file) == url);
        let id = MODELS.iter().find(has_file).unwrap().id;
        self.requests.lock().unwrap().push(id);
        let failing = self.failing.lock().unwrap().clone();
        let answer = match failing {
            Some((failing, error)) if failing == id => Err(error),
            _ => Ok(HttpAnswer {
                status: 200,
                location: None,
                body: Box::new(Pieces {
                    id,
                    sent: 0,
                    pace: *self.pace.lock().unwrap(),
                    held: self.held.subscribe(),
                }),
            }),
        };
        Box::pin(async move { answer })
    }
}

struct Pieces {
    id: &'static str,
    sent: usize,
    pace: Duration,
    held: watch::Receiver<Option<&'static str>>,
}

impl HttpBody for Pieces {
    fn chunk(&mut self) -> NextBytes<'_> {
        Box::pin(async move {
            if self.sent == 2 {
                return Ok(None);
            }
            if self.sent == 1 {
                let id = self.id;
                self.held.wait_for(|held| *held != Some(id)).await.unwrap();
            }
            if !self.pace.is_zero() {
                tokio::time::sleep(self.pace).await;
            }
            self.sent += 1;
            Ok(Some(vec![0; PIECE]))
        })
    }
}

#[derive(Default)]
pub struct FakeReports {
    pub reports: Mutex<Vec<FailureReport>>,
    pub used: AtomicUsize,
}

impl ServiceReports for FakeReports {
    fn report(&self, report: FailureReport) {
        self.reports.lock().unwrap().push(report);
    }

    fn is_network_failure(&self, error: &CaughtError) -> bool {
        error.code == Some(ErrorCode::Text("ECONNRESET".to_owned()))
    }

    fn dictation_used(&self) {
        self.used.fetch_add(1, Ordering::SeqCst);
    }
}

pub type Shared<Value> = Arc<Mutex<Vec<Value>>>;
