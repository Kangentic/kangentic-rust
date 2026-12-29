//! Stops the previews that run in a task's worktree before the worktree is removed.
//!
//! It ends no process. It writes the file the preview's own launcher waits for, and then waits for the
//! preview to leave: the launcher first, then the shell above it and whatever the launcher started. What is
//! left after that is for the caller, who reaps the task's processes next.

use std::io;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::join_all;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::process::Processes;
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_pty_host::protocol::HostProcessInfo;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use regex::Regex;
use serde::Serialize;
use tokio::time::sleep;

use super::in_node_order;
use crate::blocking;
use crate::scroll_latency::HostError;

/// The launcher looks for the stop file every half second, so this is three looks.
pub const PREVIEW_ACKNOWLEDGE_MS: i64 = 1500;
/// The launcher gives the app 8 seconds to quit, and then cleans up.
pub const PREVIEW_STOP_BOUND_MS: i64 = 15_000;
/// How long the rest of the preview may take once its launcher is gone.
pub const PREVIEW_TREE_EXIT_BOUND_MS: i64 = 2000;
/// What the stop file says: the worktree goes next, so the launcher deletes nothing on its way out.
pub const PREVIEW_STOP_FOR_WORKTREE_REMOVAL: &str = "worktree-removal";
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const TREE_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// The shell the launcher runs in on Windows.
const LAUNCHER_SHELL_NAME: &str = "cmd";

/// The processes of this computer, as the process that holds the terminals lists them: `comm` is in lower case,
/// without `.exe`.
#[async_trait]
pub trait ProcessListing: Send + Sync {
    /// Empty, or an error, when there is no list to give. It never means that nothing runs.
    async fn list(&self) -> Result<Vec<HostProcessInfo>, HostError>;
}

fn preview_file(worktree: &str, port: Number, ending: &str, platform: Platform) -> String {
    platform.join(&[worktree, ".kangentic", &format!("preview-{port}.{ending}")])
}

/// `previewPidFilePath(worktreePath, port)`
#[must_use]
pub fn preview_pid_file(worktree: &str, port: Number, platform: Platform) -> String {
    preview_file(worktree, port, "pid", platform)
}

/// `previewStopFilePath(worktreePath, port)`
#[must_use]
pub fn preview_stop_file(worktree: &str, port: Number, platform: Platform) -> String {
    preview_file(worktree, port, "stop", platform)
}

/// `previewStoppingMarkerPath(worktreePath, port)`
#[must_use]
pub fn preview_stopping_marker(worktree: &str, port: Number, platform: Platform) -> String {
    preview_file(worktree, port, "stopping", platform)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PreviewStopOutcome {
    /// The launcher is gone.
    Stopped,
    /// It never said that it is stopping: the pid is another program's, or the stop file was not written.
    Unacknowledged,
    /// It said so, and still runs.
    TimedOut,
}

impl PreviewStopOutcome {
    const fn name(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Unacknowledged => "unacknowledged",
            Self::TimedOut => "timed-out",
        }
    }
}

/// How the rest of a preview went once its launcher was gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PreviewTreeEnd {
    Gone {
        elapsed_ms: i64,
    },
    Listed {
        elapsed_ms: i64,
        leftovers: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewStopResult {
    pub worktree_path: String,
    pub port: Number,
    pub pid: u32,
    pub outcome: PreviewStopOutcome,
    pub elapsed_ms: i64,
    /// `None` when nothing was left to wait for, or no list could be read.
    pub tree: Option<PreviewTreeEnd>,
}

/// How long each wait may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewStopBounds {
    pub acknowledge_ms: i64,
    pub stop_ms: i64,
    pub tree_ms: i64,
}

impl Default for PreviewStopBounds {
    fn default() -> Self {
        Self {
            acknowledge_ms: PREVIEW_ACKNOWLEDGE_MS,
            stop_ms: PREVIEW_STOP_BOUND_MS,
            tree_ms: PREVIEW_TREE_EXIT_BOUND_MS,
        }
    }
}

/// What stopping needs.
#[derive(Clone)]
pub struct PreviewStops {
    pub files: Arc<dyn Files>,
    pub processes: Arc<dyn Processes>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// This process.
    pub own_pid: u32,
    /// The one that started it, which is never waited for either.
    pub parent_pid: Option<u32>,
    /// Without it a stop ends when the launcher does.
    pub listing: Option<Arc<dyn ProcessListing>>,
    pub bounds: PreviewStopBounds,
}

#[derive(Debug, Clone)]
struct RunningPreview {
    worktree_path: String,
    port: Number,
    pid: u32,
}

/// The processes of a preview, each with the name it was first listed under. A pid with another name now
/// belongs to another program.
type Tree = IndexMap<u32, String>;

/// Adds the children of every process in the tree, and theirs. A process that is gone still has children on
/// Windows.
fn adopt_children(tree: &mut Tree, rows: &[HostProcessInfo]) {
    let names: IndexMap<u32, &str> = rows
        .iter()
        .map(|row| (row.pid, row.comm.as_str()))
        .collect();
    loop {
        let before = tree.len();
        for row in rows {
            if tree.contains_key(&row.pid) || row.pid == row.ppid {
                continue;
            }
            let is_child = tree.get(&row.ppid).is_some_and(|tracked| {
                let listed = names.get(&row.ppid);
                listed.is_none_or(|listed| listed == tracked)
            });
            if is_child {
                tree.insert(row.pid, row.comm.clone());
            }
        }
        if tree.len() == before {
            return;
        }
    }
}

fn describe_tree(tree: Option<&PreviewTreeEnd>) -> String {
    match tree {
        None => String::new(),
        Some(PreviewTreeEnd::Gone { elapsed_ms }) => {
            format!("; the rest of its tree exited {elapsed_ms} ms later")
        }
        Some(PreviewTreeEnd::Listed {
            elapsed_ms,
            leftovers,
        }) => format!(
            "; still listed {elapsed_ms} ms later: {}",
            leftovers.join(", ")
        ),
    }
}

impl PreviewStops {
    /// `stopWorktreePreviews(worktreePaths, options)`: all at once. Pass worktrees of tasks only, because the
    /// launcher writes its file in the main checkout too.
    pub async fn stop(&self, worktrees: &[String]) -> Vec<PreviewStopResult> {
        let running = join_all(worktrees.iter().map(|worktree| self.running_in(worktree))).await;
        let running: Vec<RunningPreview> = running.into_iter().flatten().collect();
        let results = join_all(running.into_iter().map(|preview| self.stop_one(preview))).await;
        for result in &results {
            tracing::info!(
                "[PREVIEW-STOP] Preview on port {} (pid {}) in {}: {} after {} ms{}",
                result.port,
                result.pid,
                self.platform.basename(&result.worktree_path),
                result.outcome.name(),
                result.elapsed_ms,
                describe_tree(result.tree.as_ref()),
            );
        }
        results
    }

    fn is_own(&self, pid: u32) -> bool {
        pid == self.own_pid || Some(pid) == self.parent_pid
    }

    /// The previews whose file names a process that lives.
    async fn running_in(&self, worktree: &str) -> Vec<RunningPreview> {
        static PID_FILE: LazyLock<Option<Regex>> =
            LazyLock::new(|| Regex::new(r"^preview-([0-9]+)\.pid$").ok());
        let (stops, worktree) = (self.clone(), worktree.to_owned());
        blocking(move || {
            let folder = stops.platform.join(&[&worktree, ".kangentic"]);
            let names = stops.files.names_in(&folder).unwrap_or_default();
            let names = in_node_order(names, stops.platform);
            let running = names.iter().filter_map(|name| {
                let port = PID_FILE.as_ref()?.captures(name)?;
                let port = Number::new(js::parse_int(&port[1])?);
                let file = preview_pid_file(&worktree, port, stops.platform);
                let pid = js::parse_int(js::trim(&stops.files.read_text(&file).ok()?))?;
                // Node knows no process past 32 bits.
                let pid = u32::try_from(Number::new(pid).as_i64()?).ok()?;
                let is_running =
                    pid > 0 && !stops.is_own(pid) && is_process_alive(&*stops.processes, pid);
                is_running.then(|| RunningPreview {
                    worktree_path: worktree.clone(),
                    port,
                    pid,
                })
            });
            running.collect()
        })
        .await
    }

    async fn stop_one(&self, preview: RunningPreview) -> PreviewStopResult {
        let started_at = self.clock.now_ms();
        let elapsed = || self.clock.now_ms() - started_at;
        let result = |outcome, elapsed_ms, tree| PreviewStopResult {
            worktree_path: preview.worktree_path.clone(),
            port: preview.port,
            pid: preview.pid,
            outcome,
            elapsed_ms,
            tree,
        };
        // Read while the launcher runs. Once it is gone, nothing links its shell to what it started.
        let mut tree = match self.list().await {
            Some(rows) => self.tree_of(preview.pid, &rows),
            None => Tree::new(),
        };
        let marker = preview_stopping_marker(&preview.worktree_path, preview.port, self.platform);
        // One that is stopping already is only waited for.
        let mut acknowledged = self.has_fresh_marker(&marker).await;
        if !acknowledged {
            let stop_file = preview_stop_file(&preview.worktree_path, preview.port, self.platform);
            if self.write_stop_file(stop_file).await.is_err() {
                return result(PreviewStopOutcome::Unacknowledged, elapsed(), None);
            }
        }
        loop {
            if !is_process_alive(&*self.processes, preview.pid) {
                let stopped_after = elapsed();
                let rest = match tree.is_empty() {
                    true => None,
                    false => self.wait_for_tree(&mut tree).await,
                };
                return result(PreviewStopOutcome::Stopped, stopped_after, rest);
            }
            let elapsed_ms = elapsed();
            if !acknowledged {
                acknowledged = self.has_fresh_marker(&marker).await;
            }
            if !acknowledged && elapsed_ms >= self.bounds.acknowledge_ms {
                return result(PreviewStopOutcome::Unacknowledged, elapsed(), None);
            }
            if elapsed_ms >= self.bounds.stop_ms {
                return result(PreviewStopOutcome::TimedOut, elapsed(), None);
            }
            sleep(POLL_INTERVAL).await;
        }
    }

    async fn list(&self) -> Option<Vec<HostProcessInfo>> {
        let rows = self.listing.as_ref()?.list().await.ok()?;
        (!rows.is_empty()).then_some(rows)
    }

    /// The launcher, all below it, and its shell.
    fn tree_of(&self, launcher: u32, rows: &[HostProcessInfo]) -> Tree {
        let mut tree = Tree::new();
        let find = |pid: u32| rows.iter().find(|row| row.pid == pid);
        let Some(launcher) = find(launcher) else {
            return tree;
        };
        tree.insert(launcher.pid, launcher.comm.clone());
        if let Some(shell) = find(launcher.ppid).filter(|parent| parent.comm == LAUNCHER_SHELL_NAME)
        {
            tree.insert(shell.pid, shell.comm.clone());
        }
        adopt_children(&mut tree, rows);
        self.forget_own(&mut tree);
        tree
    }

    fn forget_own(&self, tree: &mut Tree) {
        tree.retain(|pid, _| !self.is_own(*pid));
    }

    async fn wait_for_tree(&self, tree: &mut Tree) -> Option<PreviewTreeEnd> {
        let started_at = self.clock.now_ms();
        loop {
            let rows = self.list().await?;
            adopt_children(tree, &rows);
            self.forget_own(tree);
            let remaining = rows
                .iter()
                .filter(|row| tree.get(&row.pid) == Some(&row.comm));
            let leftovers: Vec<String> = remaining
                .map(|row| format!("{} {}", row.comm, row.pid))
                .collect();
            let elapsed_ms = self.clock.now_ms() - started_at;
            if leftovers.is_empty() {
                return Some(PreviewTreeEnd::Gone { elapsed_ms });
            }
            if elapsed_ms >= self.bounds.tree_ms {
                return Some(PreviewTreeEnd::Listed {
                    elapsed_ms,
                    leftovers,
                });
            }
            sleep(TREE_POLL_INTERVAL).await;
        }
    }

    /// Writes it whole, or the launcher could read it empty and miss why it was asked.
    async fn write_stop_file(&self, stop_file: String) -> io::Result<()> {
        let files = Arc::clone(&self.files);
        let temporary = format!("{stop_file}.{}.tmp", self.own_pid);
        blocking(move || {
            let written = files
                .write(&temporary, PREVIEW_STOP_FOR_WORKTREE_REMOVAL.as_bytes())
                .and_then(|()| files.rename(&temporary, &stop_file));
            if written.is_err() {
                // The error of the write is the one that is told.
                let _ = files.remove_file(&temporary);
            }
            written
        })
        .await
    }

    /// A launcher that was killed while it stopped leaves its marker behind, so an old one counts for nothing.
    async fn has_fresh_marker(&self, marker: &str) -> bool {
        let (files, marker) = (Arc::clone(&self.files), marker.to_owned());
        let Ok(stat) = blocking(move || files.stat(&marker)).await else {
            return false;
        };
        let age_ns = i128::from(self.clock.now_ms()) * 1_000_000 - stat.modified_ns;
        age_ns < i128::from(self.bounds.stop_ms) * 1_000_000
    }
}
