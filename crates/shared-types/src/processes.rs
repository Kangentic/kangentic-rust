//! Processes a task or the app left running, and their memory.

use serde::{Deserialize, Serialize};

use crate::Number;
use crate::json::required;
use crate::text_enum::string_enum;

/// A dev-server port reserved by one task, held in the GLOBAL database because ports are a shared
/// resource across every project in the instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevPortLease {
    pub port: Number,
    pub project_id: String,
    pub task_id: String,
    pub allocated_at: String,
}

string_enum! {
    /// Why a task's own process was left running when the task ended: it has an open window, it is
    /// a tmux server, other work uses it too (something under it is not the task's, or other
    /// Kangentic work is connected to it), or part of it runs outside the task's folders with
    /// nothing showing other work uses it.
    pub enum LeftoverKeptReason {
        Window = "window",
        Multiplexer = "multiplexer",
        Shared = "shared",
        Outside = "outside",
    }
}

string_enum! {
    pub enum LeftoverProcessOutcome {
        Stopped = "stopped",
        Failed = "failed",
        Kept = "kept",
    }
}

string_enum! {
    pub enum LeftoverProcessPlace {
        Worktree = "worktree",
        Project = "project",
    }
}

/// One process a task left running, as the toast and the list show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverProcess {
    /// Report-scoped id the list's Stop button sends back; never a pid.
    pub id: String,
    pub task_id: String,
    pub task_title: String,
    pub pid: Number,
    /// "node (vite)": the program and, for an interpreter, its script.
    pub label: String,
    /// `stopped` by the transition, `failed` to stop, or `kept` running.
    pub outcome: LeftoverProcessOutcome,
    /// Why a `kept` process was left running; null when stopping is off.
    #[serde(deserialize_with = "required")]
    pub reason: Option<LeftoverKeptReason>,
    /// Where it worked: the task's worktree, or elsewhere in its project.
    pub place: LeftoverProcessPlace,
}

/// What one burst of terminal transitions (one Done move, a bulk delete) left running.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverProcessReport {
    pub id: String,
    /// False when the user turned stopping off: every process is `kept`.
    pub stopping_enabled: bool,
    pub processes: Vec<LeftoverProcess>,
    /// When main sent the report, UTC ISO 8601.
    pub reported_at: String,
}

string_enum! {
    /// `ended`: it had already exited.
    pub enum LeftoverStopOutcome {
        Stopped = "stopped",
        Ended = "ended",
        Failed = "failed",
    }
}

/// The outcome of a Stop that `stop` answered `failed` because main stopped waiting for the pty
/// host, which then finished it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverStopSettled {
    /// The `LeftoverProcess.id` the Stop named.
    pub process_id: String,
    pub outcome: LeftoverStopOutcome,
}

/// Why a Stop script failed, as facts the renderer words: a non-zero exit with the last line it
/// printed, a run past its budget, or a run that never got that far (`detail` is the raw error).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum StopScriptFailure {
    ExitCode { exit_code: Number, detail: String },
    Timeout { timeout_ms: Number },
    Error { detail: String },
}

/// A Stop script run that failed, pushed on `STOP_SCRIPT_FAILED`, at most one a minute per project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopScriptFailedEvent {
    pub project_id: String,
    pub task_id: String,
    pub task_title: String,
    pub failure: StopScriptFailure,
}
