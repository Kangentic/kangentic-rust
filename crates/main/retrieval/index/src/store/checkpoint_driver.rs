//! Who copies the write-ahead log back into the databases (`checkpoint-driver.ts`).
//!
//! While the search worker runs, the app does not: it asks the worker every five seconds, for the writes of
//! both. A copy that runs in the app holds up whoever wrote last. When the worker goes, the app takes over.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_config::databases::Databases;
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use crate::store::connection::lock;
use crate::worker::calls::{CallTimeout, RetrievalCalls, call, request};
use crate::worker::retrieval_client::{RetrievalEvent, RetrievalEvents};

pub const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(5);

/// `db.checkpoint`: copies what it can without waiting for anyone, in each of these projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointProjects {
    pub project_ids: Vec<String>,
}
request!(CheckpointProjects, "db.checkpoint" => Vec<Option<CheckpointedProject>>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointedProject {
    pub project_id: String,
    /// The pages in the log.
    pub wal_frames: i64,
    /// Those that were copied.
    pub checkpointed: i64,
    pub busy: bool,
}

/// The app's own connections to the projects.
pub trait CheckpointDatabases: Send + Sync {
    fn open_project_ids(&self) -> Vec<String>;
    /// After how many pages a write copies the log. None is what `SQLite` does by itself, and 0 is never.
    fn set_wal_auto_checkpoint(&self, pages: Option<u32>);
}

impl CheckpointDatabases for Databases {
    fn open_project_ids(&self) -> Vec<String> {
        self.open_project_ids()
    }

    fn set_wal_auto_checkpoint(&self, pages: Option<u32>) {
        self.set_wal_auto_checkpoint(pages);
    }
}

struct Driver {
    calls: Arc<dyn RetrievalCalls>,
    databases: Arc<dyn CheckpointDatabases>,
    runtime: Handle,
    is_asking: AtomicBool,
    timer: Mutex<Option<AbortHandle>>,
}

impl Driver {
    fn checkpoint(self: &Arc<Self>) {
        if self.is_asking.load(Ordering::Acquire) {
            return;
        }
        let project_ids = self.databases.open_project_ids();
        if project_ids.is_empty() {
            return;
        }
        self.is_asking.store(true, Ordering::Release);
        let driver = Arc::clone(self);
        self.runtime.spawn(async move {
            let request = CheckpointProjects { project_ids };
            // The next round asks again.
            let _ = call(&*driver.calls, &request, CallTimeout::Never).await;
            driver.is_asking.store(false, Ordering::Release);
        });
    }

    fn start(self: &Arc<Self>) {
        let driver = Arc::clone(self);
        let timer = self.runtime.spawn(async move {
            loop {
                tokio::time::sleep(CHECKPOINT_INTERVAL).await;
                driver.checkpoint();
            }
        });
        if let Some(earlier) = lock(&self.timer).replace(timer.abort_handle()) {
            earlier.abort();
        }
    }

    fn stop(&self) {
        if let Some(timer) = lock(&self.timer).take() {
            timer.abort();
        }
    }
}

/// `attachCheckpointDriver`: works from the next time the worker says that it runs.
pub struct CheckpointDriver(Arc<Driver>);

impl CheckpointDriver {
    #[must_use]
    pub fn attach(
        calls: Arc<dyn RetrievalCalls>,
        events: &dyn RetrievalEvents,
        databases: Arc<dyn CheckpointDatabases>,
        runtime: Handle,
    ) -> Self {
        let driver = Arc::new(Driver {
            calls,
            databases,
            runtime,
            is_asking: AtomicBool::new(false),
            timer: Mutex::default(),
        });
        // The worker's side must not keep the driver, which keeps the worker's side.
        let listener = Arc::downgrade(&driver);
        events.listen(Arc::new(move |event| {
            let Some(driver) = listener.upgrade() else {
                return;
            };
            match event {
                RetrievalEvent::Ready => {
                    driver.databases.set_wal_auto_checkpoint(Some(0));
                    driver.start();
                }
                RetrievalEvent::Down => {
                    driver.stop();
                    driver.databases.set_wal_auto_checkpoint(None);
                }
                RetrievalEvent::Respawned
                | RetrievalEvent::GraphChanged { .. }
                | RetrievalEvent::GraphProgress { .. } => {}
            }
        }));
        Self(driver)
    }

    /// Asks no more, until the next worker starts.
    pub fn stop(&self) {
        self.0.stop();
    }
}
