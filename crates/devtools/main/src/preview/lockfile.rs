//! `.kangentic/preview.lock`: the file that says where the server of a preview listens.
//!
//! It is written when the server starts and removed when the app quits. A preview that crashed leaves it
//! behind, so its process is looked up too.

use std::path::Path;
use std::sync::Arc;

use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::Processes;
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_agent_common::{Platform, clock::Clock};
use kangentic_browser_cdp::{ShotFiles, ShotFolder};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::iso_string;
use crate::loose::parse_json;

const LOCKFILE_NAME: &str = "preview.lock";

/// `PreviewLockfile` of `src/devtools/shared/types.ts`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLockfile {
    pub pid: Number,
    pub port: Number,
    pub worktree_path: String,
    pub project_root: String,
    pub project_id: String,
    pub started_at: String,
    pub kangentic_version: String,
    /// What another version of the app wrote besides.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// What this preview writes about itself.
#[derive(Debug, Clone, Copy)]
pub struct WriteLockfile<'text> {
    pub project_root: &'text str,
    pub port: u16,
    pub worktree_path: &'text str,
    pub project_id: &'text str,
    /// The process of the app.
    pub pid: u32,
    pub kangentic_version: &'text str,
}

/// The lockfiles of every preview.
#[derive(Clone)]
pub struct Lockfiles {
    pub files: Arc<dyn Files>,
    pub shots: Arc<dyn ShotFiles>,
    pub processes: Arc<dyn Processes>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
}

impl Lockfiles {
    /// `writeLockfile(options)`. It also empties the folder of screenshots. A disk that refuses is no reason
    /// for a preview not to start.
    pub fn write(&self, options: WriteLockfile<'_>) {
        let folder = (self.platform).join(&[options.project_root, ".kangentic"]);
        if self.files.create_directories(&folder).is_err() {
            return;
        }
        self.reset_shots(options.project_root);
        let record = PreviewLockfile {
            pid: Number::new(options.pid.into()),
            port: Number::new(options.port.into()),
            worktree_path: options.worktree_path.to_owned(),
            project_root: options.project_root.to_owned(),
            project_id: options.project_id.to_owned(),
            started_at: iso_string(self.clock.now_ms()),
            kangentic_version: options.kangentic_version.to_owned(),
            other: Map::new(),
        };
        let text = js::stringify_pretty(&serde_json::to_value(record).unwrap_or_default());
        // Without the file the tools do not find this preview. The preview itself goes on.
        let _ = (self.files).write(&self.path(options.project_root), text.as_bytes());
    }

    /// `removeLockfile(projectRoot)`. Fine when there is none.
    pub fn remove(&self, project_root: &str) {
        // One that stays names a program that has ended, and the next preview writes over it.
        let _ = self.files.remove_file(&self.path(project_root));
        self.reset_shots(project_root);
    }

    /// `readLockfile(projectRoot)`: `None` for a file that is not there or not whole.
    #[must_use]
    pub fn read(&self, project_root: &str) -> Option<PreviewLockfile> {
        let text = self.files.read_text(&self.path(project_root)).ok()?;
        let record: Value = parse_json(&text).ok()?;
        // Serde would also take the values from a list.
        serde_json::from_value(record.is_object().then_some(record)?).ok()
    }

    /// `isLockfilePidAlive(record)`
    #[must_use]
    pub fn is_alive(&self, record: &PreviewLockfile) -> bool {
        // Node refuses a number past 32 bits, which reads as a process that is gone.
        (record.pid.as_i64())
            .and_then(|pid| i32::try_from(pid).ok())
            .and_then(|pid| u32::try_from(pid).ok())
            .is_some_and(|pid| is_process_alive(&*self.processes, pid))
    }

    fn path(&self, project_root: &str) -> String {
        (self.platform).join(&[project_root, ".kangentic", LOCKFILE_NAME])
    }

    fn reset_shots(&self, project_root: &str) {
        ShotFolder::new(Path::new(project_root), Arc::clone(&self.shots)).reset();
    }
}
