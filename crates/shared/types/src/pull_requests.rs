//! Pull requests, their state, checks and merge readiness.

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{Number, OrUnknown, Task};

string_enum! {
    /// Normalized, platform-agnostic pull-request state.
    pub enum PRState {
        Open = "open",
        Draft = "draft",
        Merged = "merged",
        Closed = "closed",
    }
}

/// Where a pull request's commits live, normalized by its connector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PRHead {
    /// The PR's head commit, as the host reports it (a host may abbreviate it).
    #[serde(deserialize_with = "required")]
    pub sha: Option<String>,
    /// The head branch, in the head repository.
    #[serde(deserialize_with = "required")]
    pub branch: Option<String>,
    /// The head repository's path on the host (`owner/repo`), or null when it is the base
    /// repository.
    #[serde(deserialize_with = "required")]
    pub repository: Option<String>,
    /// Whether the viewer may push to the head branch: false when the author turned off edits by
    /// maintainers and the viewer cannot write to the fork, null when the host does not say.
    #[serde(deserialize_with = "required")]
    pub maintainer_can_push: Option<bool>,
}

string_enum! {
    pub enum PRMergeReadiness {
        Ready = "ready",
        Failing = "failing",
        Blocked = "blocked",
        Conflicting = "conflicting",
        Queued = "queued",
        Running = "running",
        Unknown = "unknown",
    }
}

string_enum! {
    pub enum PRCheckStatus {
        Passed = "passed",
        Failed = "failed",
        Pending = "pending",
        Skipped = "skipped",
    }
}

/// One CI check on a task's PR, normalized by its connector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PRCheck {
    pub id: String,
    pub name: String,
    #[serde(deserialize_with = "required")]
    pub group: Option<String>,
    pub url: String,
    pub status: OrUnknown<PRCheckStatus>,
    pub has_log: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PRChecksSignInRequired {
    pub host: String,
}

/// A PR's checks, with the page that lists them all (opened by "N passed").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PRChecks {
    pub checks: Vec<PRCheck>,
    #[serde(deserialize_with = "required")]
    pub checks_page_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in_required: Option<PRChecksSignInRequired>,
}

string_enum! {
    pub enum PRCreateBlockKind {
        SignInMissing = "sign-in-missing",
        SignInReadOnly = "sign-in-read-only",
    }
}

/// Why Create pull request is off although the repository's host can create one: Kangentic holds no
/// sign-in for the server (`sign-in-missing`), or the one it holds can only read
/// (`sign-in-read-only`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PRCreateBlock {
    pub kind: PRCreateBlockKind,
    pub provider: String,
}

string_enum! {
    pub enum PrChecksSendResultOutcome {
        Sent = "sent",
        Held = "held",
    }
}

/// What `tasks.sendPrChecks` did.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PrChecksSendResult {
    pub outcome: PrChecksSendResultOutcome,
    pub count: Number,
}

string_enum! {
    /// Outcome of an on-demand PR resolve.
    pub enum PRLinkStatus {
        Linked = "linked",
        Unchanged = "unchanged",
        NotFound = "not-found",
        NoAnchor = "no-anchor",
        ResolverUnavailable = "resolver-unavailable",
        TransientError = "transient-error",
    }
}

/// What came of a look for the pull request of a task.
#[derive(Debug, Clone, PartialEq)]
pub struct PrLinkResult {
    /// What came of it.
    pub status: PRLinkStatus,
    /// The task as it is now.
    pub task: Option<Task>,
    /// Why no platform could be asked.
    pub message: Option<String>,
}

/// Stands in for the name of a fork the host no longer names, such as a deleted one. Nothing can be pushed
/// to it or pulled from it.
pub const UNNAMED_FORK_REPOSITORY: &str = "(unnamed fork)";
