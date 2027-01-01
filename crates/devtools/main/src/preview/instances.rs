//! Finds the previews that run, and asks whether they answer.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_common::files::{EntryKind, is_not_found};
use kangentic_git_core::worktree::task_worktree_folder::worktrees_root_for;
use kangentic_shared_types::WorktreeRecord;
use reqwest::Client;
use reqwest::redirect::Policy;
use serde::Serialize;
use serde_json::Value;

use super::in_node_order;
use super::lockfile::{Lockfiles, PreviewLockfile};
use crate::blocking;
use crate::loose::parse_json;

/// How long a preview may be silent before it counts as not answering.
const PING_TIMEOUT: Duration = Duration::from_millis(250);

/// `PreviewLockfileStatus` of `src/devtools/shared/types.ts`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PreviewLockfileStatus {
    /// Its server answers.
    Responding,
    /// Its process is gone, or its server does not answer.
    Stale,
    /// There is no lockfile.
    Absent,
}

/// `PreviewInstanceRecord` of `src/devtools/shared/types.ts`: a worktree and the preview in it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewInstanceRecord {
    #[serde(flatten)]
    pub worktree: WorktreeRecord,
    pub project_id: String,
    pub project_name: String,
    pub lockfile: Option<PreviewLockfile>,
    pub lockfile_status: PreviewLockfileStatus,
}

/// A project and its worktrees, from `enumerateWorktrees()`.
#[derive(Debug, Clone)]
pub struct ProjectWorktrees {
    pub project_id: String,
    pub project_name: String,
    pub worktrees: Vec<WorktreeRecord>,
}

/// Asks the server of a preview for `/info`.
#[async_trait]
pub trait PreviewServers: Send + Sync {
    /// Whether it answers with 200. The answer itself is not waited for.
    async fn answers(&self, port: &str) -> bool;

    /// The answer, when it is a whole 200.
    async fn info(&self, port: &str) -> Option<Vec<u8>>;
}

/// The previews of this computer.
#[derive(Clone)]
pub struct Previews {
    pub lockfiles: Lockfiles,
    pub servers: Arc<dyn PreviewServers>,
}

impl Previews {
    /// `enumeratePreviewInstances()`. Pass it what `enumerateWorktrees()` found, which runs git several times
    /// for each worktree. [`Self::responding`] does without.
    pub async fn all(&self, projects: Vec<ProjectWorktrees>) -> Vec<PreviewInstanceRecord> {
        let mut records = Vec::new();
        for project in projects {
            for worktree in project.worktrees {
                let lockfile = self.read(worktree.path.clone()).await;
                let lockfile_status = self.status_of(lockfile.as_ref()).await;
                records.push(PreviewInstanceRecord {
                    worktree,
                    project_id: project.project_id.clone(),
                    project_name: project.project_name.clone(),
                    lockfile,
                    lockfile_status,
                });
            }
        }
        records
    }

    /// `findRespondingPreviews(projectPath)`: the previews of a project and of its tasks that answer.
    pub async fn responding(&self, project_path: &str) -> Vec<PreviewLockfile> {
        let mut responding = Vec::new();
        let (previews, path) = (self.clone(), project_path.to_owned());
        let tasks = blocking(move || previews.task_worktrees(&path)).await;
        for root in [vec![project_path.to_owned()], tasks].concat() {
            if let Some(lockfile) = self.read(root).await
                && self.status_of(Some(&lockfile)).await == PreviewLockfileStatus::Responding
            {
                responding.push(lockfile);
            }
        }
        responding
    }

    /// `fetchPreviewInfo(port)`: what the server says about itself. `None` when it says nothing usable.
    pub async fn info(&self, port: u16) -> Option<Value> {
        let body = self.servers.info(&port.to_string()).await?;
        let info: Option<Value> = parse_json(&String::from_utf8_lossy(&body)).ok()?;
        info
    }

    async fn read(&self, root: String) -> Option<PreviewLockfile> {
        let lockfiles = self.lockfiles.clone();
        blocking(move || lockfiles.read(&root)).await
    }

    /// The folders of a project's tasks. It reads the disk on the thread that asks.
    pub fn task_worktrees(&self, project_path: &str) -> Vec<String> {
        let (files, platform) = (&self.lockfiles.files, self.lockfiles.platform);
        let root = worktrees_root_for(project_path, platform);
        match files.names_in(&root) {
            Ok(names) => (in_node_order(names, platform).iter())
                .map(|name| platform.join(&[&root, name]))
                .filter(|path| {
                    (files.link_stat(path)).is_ok_and(|stat| stat.kind == EntryKind::Directory)
                })
                .collect(),
            Err(error) => {
                if !is_not_found(&error) {
                    tracing::warn!("[devtools] Could not list {root}: {error}");
                }
                Vec::new()
            }
        }
    }

    async fn status_of(&self, lockfile: Option<&PreviewLockfile>) -> PreviewLockfileStatus {
        let Some(lockfile) = lockfile else {
            return PreviewLockfileStatus::Absent;
        };
        let (lockfiles, asked) = (self.lockfiles.clone(), lockfile.clone());
        let is_alive = blocking(move || lockfiles.is_alive(&asked)).await;
        if is_alive && self.servers.answers(&lockfile.port.to_string()).await {
            PreviewLockfileStatus::Responding
        } else {
            PreviewLockfileStatus::Stale
        }
    }
}

/// The servers on this computer.
#[derive(Clone)]
pub struct LocalPreviewServers {
    client: Client,
}

impl LocalPreviewServers {
    /// # Errors
    /// When the system gives no client for HTTP.
    pub fn new() -> Result<Self, reqwest::Error> {
        // Node's `timeout` is about silence, not about the whole answer.
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(PING_TIMEOUT)
            .read_timeout(PING_TIMEOUT)
            .build()?;
        Ok(Self { client })
    }

    async fn ask(&self, port: &str) -> Option<reqwest::Response> {
        let answer = (self.client)
            .get(format!("http://127.0.0.1:{port}/info"))
            .send()
            .await;
        answer.ok().filter(|answer| answer.status() == 200)
    }
}

#[async_trait]
impl PreviewServers for LocalPreviewServers {
    async fn answers(&self, port: &str) -> bool {
        self.ask(port).await.is_some()
    }

    async fn info(&self, port: &str) -> Option<Vec<u8>> {
        Some(self.ask(port).await?.bytes().await.ok()?.to_vec())
    }
}
