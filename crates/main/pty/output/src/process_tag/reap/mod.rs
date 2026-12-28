//! Stops what a finished task left running, and says what it left alone.
//!
//! - [`reap_tagged_once`] stops the leftovers of some tasks, and [`stop_process_tree`] one process the user
//!   picked from the list.
//! - [`probe_task_trees`] and [`census_host_memory`] only look.
//! - [`TaggedReaper`] puts the callers in line, so two reaps never run into each other.
//!
//! None of these fails. An error becomes part of the answer, with the pass it happened in.

mod look;
mod once;
mod queue;
mod stop;

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{
    LeftoverKeptReason as KeptReason, LeftoverProcessOutcome, LeftoverProcessPlace,
};
use serde::{Deserialize, Serialize};

pub use look::{
    ProbedProcess, TaskProbe, TaskProbeRequest, TaskProbeResult, census_host_memory,
    probe_task_trees,
};
pub use once::{TaggedReapRequest, TaggedReapResult, reap_tagged_once};
pub use queue::TaggedReaper;
pub use stop::{StopProcessRequest, StopProcessResult, stop_process_tree};

use super::census::CensusLiveRoot;
use super::directories::is_usable_reap_root;
use super::label::UNNAMED_LABEL;
use super::paths::Platform;
use super::plan::{KeptBasis, ReapTaskScope};
use super::scan::{
    KillStrength, ProcessIdentity, ProcessReader, ProcessScan, ReaderError, ScanOptions, ScanStep,
    ScannedProcess, ToolFailureCause,
};
use super::tag::is_valid_task_tag;

/// How long a process gets to exit after it was asked to.
pub const REAP_GRACE_MS: u64 = 1000;
/// How long after the forced stop the last look comes.
pub const SURVIVOR_CHECK_MS: u64 = 500;

/// A task whose leftovers are looked for, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggedReapTask {
    pub task_id: String,
    pub directories: Vec<String>,
    pub worktree_path: Option<String>,
}

/// Why a look or a reap stopped short. The text stays in the local log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReapError {
    #[error("{0}")]
    HomeDirectory(String),
    /// A computer always runs something, so an empty list is a failed look and not a clean computer.
    #[error("the process scan listed nothing")]
    EmptyScan,
    #[error(transparent)]
    Reader(#[from] ReaderError),
}

impl ReapError {
    fn code(&self) -> ReapFailureCode {
        match self {
            Self::EmptyScan => ReapFailureCode::EmptyScan,
            Self::Reader(ReaderError {
                step: Some(step), ..
            }) => match step {
                ScanStep::ProcessList => ReapFailureCode::ProcessList,
                ScanStep::WindowList => ReapFailureCode::WindowList,
                ScanStep::ConnectionList => ReapFailureCode::ConnectionList,
            },
            Self::HomeDirectory(_) | Self::Reader(_) => ReapFailureCode::ReapError,
        }
    }

    fn cause(&self) -> Option<ToolFailureCause> {
        match self {
            Self::Reader(error) => error.cause,
            Self::HomeDirectory(_) | Self::EmptyScan => None,
        }
    }
}

/// Which part failed, as it is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReapFailureCode {
    ReaderLoad,
    EmptyScan,
    ProcessList,
    WindowList,
    ConnectionList,
    ReapError,
}

/// Which look at the processes a failure happened in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReapPass {
    First,
    /// After the processes were asked to exit.
    Second,
    /// After the rest was forced to.
    Last,
}

/// The two lines a caller can wait in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReapQueue {
    Reap,
    Stop,
}

/// A look that failed and has no caller to tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailedLook {
    TaskTreeProbe,
    HostMemoryCensus,
}

/// What a reap needs to know besides the processes.
pub trait Surroundings {
    fn platform(&self) -> Platform;

    /// The process this runs in, which the census counts as Kangentic's.
    fn own_pid(&self) -> u32;

    /// # Errors
    /// The system did not name one.
    fn home_directory(&self) -> Result<String, String>;

    /// Every terminal still open. It is asked after each scan, so one that opened meanwhile is safe too.
    fn live_roots(&self) -> Vec<CensusLiveRoot>;

    fn wait(&self, milliseconds: u64);

    /// A batch left the line. A caller measures its patience from here.
    fn batch_started(&self, _queue: ReapQueue) {}

    /// Tells the app of a failure, once for each kind.
    fn report(&self, _look: FailedLook, _error: &ReapError) {}
}

/// Why a process was kept, with a name for the process that decided it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptExplanation {
    pub basis: KeptBasis,
    pub evidence_pid: Option<u32>,
    pub evidence_label: Option<String>,
}

/// One process in the answer of a reap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverEntry {
    pub task_id: String,
    pub pid: u32,
    pub start_key: String,
    pub label: String,
    pub outcome: LeftoverProcessOutcome,
    /// Why it was kept. `None` when it was not, or when stopping is off.
    pub reason: Option<KeptReason>,
    pub because: Option<KeptExplanation>,
    pub place: LeftoverProcessPlace,
}

fn why_kept(reason: KeptReason, because: Option<&KeptExplanation>) -> String {
    let reason_text = reason.as_str();
    let Some(because) = because else {
        return reason_text.to_owned();
    };
    let label = because.evidence_label.as_deref().unwrap_or(UNNAMED_LABEL);
    let pid = because
        .evidence_pid
        .map_or_else(|| "null".to_owned(), |pid| pid.to_string());
    let evidence = format!("{label} (pid {pid})");
    match because.basis {
        KeptBasis::Descendant if reason == KeptReason::Outside => format!(
            "its descendant {evidence} carries the task's tag and works outside the task's directories"
        ),
        KeptBasis::Descendant => format!(
            "shared, by descendant {evidence}, which works outside the task's directories or does not \
             carry its tag"
        ),
        KeptBasis::Connection => format!("shared, by a connection from {evidence}"),
        KeptBasis::Children => format!("{reason_text}, because every child it has is kept"),
        KeptBasis::Role => reason_text.to_owned(),
    }
}

/// The line the local log gets for one entry. `None` for a process that was stopped.
#[must_use]
pub fn leftover_log_line(entry: &LeftoverEntry) -> Option<String> {
    let task: String = entry.task_id.chars().take(8).collect();
    let place = entry.place.as_str();
    let who = format!(
        "{} (pid {}) of task {task} in the {place}",
        entry.label, entry.pid
    );
    match (entry.outcome, entry.reason) {
        (LeftoverProcessOutcome::Failed, _) => Some(format!("could not stop {who}")),
        (LeftoverProcessOutcome::Kept, None) => {
            Some(format!("left {who} running: stopping is off"))
        }
        (LeftoverProcessOutcome::Kept, Some(reason)) => Some(format!(
            "kept {who}: {}",
            why_kept(reason, entry.because.as_ref())
        )),
        _ => None,
    }
}

/// The folders of each task that a reap may look in. A task left with none is not in the answer.
fn scopes_of(
    tasks: &[TaggedReapTask],
    surroundings: &impl Surroundings,
) -> Result<IndexMap<String, ReapTaskScope>, ReapError> {
    let home_directory = surroundings
        .home_directory()
        .map_err(ReapError::HomeDirectory)?;
    let platform = surroundings.platform();
    let is_usable = |directory: &&String| is_usable_reap_root(directory, &home_directory, platform);
    let mut scopes: IndexMap<&str, (IndexSet<&String>, Option<&String>)> = IndexMap::new();
    for task in tasks.iter().filter(|task| is_valid_task_tag(&task.task_id)) {
        let (directories, worktree_path) = scopes.entry(&task.task_id).or_default();
        directories.extend(task.directories.iter().filter(is_usable));
        if worktree_path.is_none() {
            *worktree_path = task.worktree_path.as_ref().filter(is_usable);
        }
    }
    let usable = scopes
        .into_iter()
        .filter(|(_, (directories, _))| !directories.is_empty());
    Ok(usable
        .map(|(task_id, (directories, worktree_path))| {
            let scope = ReapTaskScope {
                directories: directories.into_iter().cloned().collect(),
                worktree_path: worktree_path.cloned(),
            };
            (task_id.to_owned(), scope)
        })
        .collect())
}

fn scan(reader: &impl ProcessReader, options: ScanOptions) -> Result<ProcessScan, ReapError> {
    let scan = reader.scan(options)?;
    if scan.processes.is_empty() {
        return Err(ReapError::EmptyScan);
    }
    Ok(scan)
}

fn live_root_pids(surroundings: &impl Surroundings) -> Vec<u32> {
    surroundings
        .live_roots()
        .iter()
        .map(|root| root.pid)
        .collect()
}

/// Everything the scan saw that is not already ending.
fn running_identities(scan: &ProcessScan) -> HashSet<ProcessIdentity> {
    let running = scan.processes.iter().filter(|scanned| !scanned.exited);
    running.map(ScannedProcess::identity).collect()
}

/// Gives the pids that were told to stop.
fn kill_all(
    reader: &impl ProcessReader,
    targets: &[&ScannedProcess],
    strength: KillStrength,
) -> Vec<u32> {
    targets
        .iter()
        .filter(|target| reader.kill(target, strength))
        .map(|target| target.pid)
        .collect()
}

fn describe(reader: &impl ProcessReader, targets: &[&ScannedProcess]) -> HashMap<u32, String> {
    if targets.is_empty() {
        return HashMap::new();
    }
    reader.describe(targets)
}
