//! What the tests share: a core to connect to, and this test program started again as a second process.
#![allow(dead_code, reason = "each test program uses a part of it")]
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use kangentic_core_link::{Request, Role, Services, Terminals, Topic, claim};
use kangentic_run_guard::RunGuard;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Longer than anything here takes on a busy computer.
pub const PATIENCE: Duration = Duration::from_secs(30);

pub async fn soon<T>(what: impl Future<Output = T>) -> T {
    tokio::time::timeout(PATIENCE, what)
        .await
        .expect("it took too long")
}

pub struct DataFolder {
    folder: TempDir,
}

impl DataFolder {
    pub fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    pub fn path(&self) -> &Path {
        self.folder.path()
    }

    pub fn guard(&self) -> RunGuard {
        RunGuard::new(self.path()).unwrap()
    }
}

/// A process's worth of core, inside this one.
pub struct Core {
    pub terminals: Arc<Terminals>,
    stop: oneshot::Sender<()>,
    serving: JoinHandle<()>,
}

impl Core {
    pub fn start(guard: &RunGuard, role: Role, services: Services) -> Self {
        let claim = claim(guard, role).unwrap();
        let terminals = claim.terminals();
        let (stop, stopped) = oneshot::channel();
        let serving = tokio::spawn(claim.serve(services, async {
            let _ = stopped.await;
        }));
        Self {
            terminals,
            stop,
            serving,
        }
    }

    pub async fn stop(self) {
        self.stop.send(()).unwrap();
        soon(self.serving).await.unwrap();
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Add(pub u64);
impl Request for Add {
    const NAME: &'static str = "add";
    type Answer = u64;
}

/// Every number added, in order.
pub struct Added;
impl Topic for Added {
    const NAME: &'static str = "added";
    type State = Vec<u64>;
    type Change = u64;
}

const TASK: &str = "CORE_LINK_TEST_TASK";
const FOLDER: &str = "CORE_LINK_TEST_FOLDER";

/// This test program again, running only the test called `again`, which does `task` and ends by itself.
pub fn this_program_again(task: &str, folder: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "again", "--nocapture"])
        .env(TASK, task)
        .env(FOLDER, folder);
    command
}

/// What `again` was asked to do, or `None` in an ordinary run of the tests.
pub fn asked_to() -> Option<(String, PathBuf)> {
    let task = std::env::var(TASK).ok()?;
    // Whatever goes wrong, a second process does not stay behind.
    std::thread::spawn(|| {
        std::thread::sleep(PATIENCE);
        std::process::exit(3);
    });
    Some((task, std::env::var_os(FOLDER).unwrap().into()))
}
