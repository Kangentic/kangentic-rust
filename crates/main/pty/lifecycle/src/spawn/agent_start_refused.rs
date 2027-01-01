//! `agent-start-refused.ts`: a start that is refused before it has a terminal, with the reason the card shows.

use std::sync::LazyLock;

use kangentic_agent_common::agent::cli::npm_shim_target::BatchShimGiveUpDetail;
use kangentic_agent_common::files::Files;
use kangentic_shared_types::StartBlockedReason;
use regex::Regex;
use serde::Serialize;

/// Why a shim that could not be read stops a start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchShimRefusedFor {
    /// cmd cannot take the line the shim would hand it.
    TooLong,
    /// cmd would act on a character of the command.
    CmdOperator,
}

impl BatchShimRefusedFor {
    /// The original's text for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooLong => "too_long",
            Self::CmdOperator => "cmd_operator",
        }
    }

    const fn reason(self) -> StartBlockedReason {
        match self {
            Self::TooLong => StartBlockedReason::PromptTooLong,
            Self::CmdOperator => StartBlockedReason::ShimUnreadable,
        }
    }

    const fn message(self) -> &'static str {
        match self {
            Self::TooLong => PROMPT_TOO_LONG_MESSAGE,
            Self::CmdOperator => {
                "This agent's launcher could not be read, so Kangentic could not start it safely from this shell."
            }
        }
    }
}

const PROMPT_TOO_LONG_MESSAGE: &str =
    "This task's prompt is too long for this agent to start with.";

/// What stopped a start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartRefusal {
    /// `AgentCwdMissingError`
    #[error("The folder this agent starts in no longer exists: {cwd}")]
    CwdMissing { cwd: String },
    /// `AgentCommandTooLongError`
    #[error("{PROMPT_TOO_LONG_MESSAGE}")]
    CommandTooLong,
    /// `AgentBatchShimUnresolvedError`: the agent's `.cmd` could not be read past.
    #[error("{}", refused_for.message())]
    BatchShimUnresolved {
        detail: BatchShimGiveUpDetail,
        refused_for: BatchShimRefusedFor,
    },
    /// Only a preview of the port refuses this way.
    #[error("This preview does not start it: {why}")]
    ByGate { why: String },
}

/// `AgentStartRefusedError`
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{refusal}")]
pub struct AgentStartRefusedError {
    pub refusal: StartRefusal,
    /// The agent's name, which the caller that knows it fills in.
    pub agent_name: Option<String>,
}

impl From<StartRefusal> for AgentStartRefusedError {
    fn from(refusal: StartRefusal) -> Self {
        Self {
            refusal,
            agent_name: None,
        }
    }
}

impl AgentStartRefusedError {
    /// The original's name for the error, which reports group by.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self.refusal {
            StartRefusal::CwdMissing { .. } => "AgentCwdMissingError",
            StartRefusal::CommandTooLong => "AgentCommandTooLongError",
            StartRefusal::BatchShimUnresolved { .. } => "AgentBatchShimUnresolvedError",
            StartRefusal::ByGate { .. } => "AgentStartRefusedError",
        }
    }

    /// The reason the task's card shows.
    #[must_use]
    pub fn reason(&self) -> StartBlockedReason {
        match &self.refusal {
            StartRefusal::CwdMissing { cwd } => start_blocked_reason_for_cwd(cwd),
            StartRefusal::CommandTooLong => StartBlockedReason::PromptTooLong,
            StartRefusal::BatchShimUnresolved { refused_for, .. } => refused_for.reason(),
            StartRefusal::ByGate { .. } => StartBlockedReason::SpawnFailed,
        }
    }
}

/// `startBlockedReasonForCwd(cwd)`: whether a missing folder is a task's worktree or the project itself.
#[must_use]
pub fn start_blocked_reason_for_cwd(cwd: &str) -> StartBlockedReason {
    #[expect(
        clippy::expect_used,
        reason = "a fixed pattern, which the tests compile"
    )]
    static WORKTREE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[\\/]\.kangentic[\\/]worktrees[\\/]").expect("a valid pattern")
    });
    if WORKTREE.is_match(cwd) {
        StartBlockedReason::WorktreeMissing
    } else {
        StartBlockedReason::FolderMissing
    }
}

/// `assertAgentCwdExists(cwd)`
///
/// # Errors
/// When the folder is not there.
pub fn assert_agent_cwd_exists(files: &dyn Files, cwd: &str) -> Result<(), AgentStartRefusedError> {
    if files.exists(cwd) {
        return Ok(());
    }
    let cwd = cwd.to_owned();
    Err(StartRefusal::CwdMissing { cwd }.into())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::testing::disk::MemoryDisk;
    use crate::testing::recorded_form;
    use serde_json::json;

    use super::*;

    #[test]
    fn names_a_missing_folder_as_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "start-blocked-reason")
        {
            let cwd: String = case.argument(0);
            let missing =
                assert_agent_cwd_exists(&MemoryDisk::new(&BTreeMap::new()), &cwd).unwrap_err();
            case.assert_returns(&json!([
                start_blocked_reason_for_cwd(&cwd),
                recorded_form(&missing)
            ]));
        }
    }

    #[test]
    fn lets_a_start_in_a_folder_that_is_there_through() {
        let files = MemoryDisk::new(&BTreeMap::from([("/p/file".to_owned(), String::new())]));
        assert!(assert_agent_cwd_exists(&files, "/p").is_ok());
    }

    #[test]
    fn writes_the_reason_the_same_in_a_tag_and_in_json() {
        for refused_for in [
            BatchShimRefusedFor::TooLong,
            BatchShimRefusedFor::CmdOperator,
        ] {
            assert_eq!(json!(refused_for), json!(refused_for.as_str()));
        }
    }
}

#[cfg(test)]
mod gate_tests {
    use kangentic_shared_types::StartBlockedReason;

    use super::{AgentStartRefusedError, StartRefusal};

    /// A start that a preview's gate refuses leaves a reason on the task's card, as any refused start does.
    #[test]
    fn a_start_that_a_gate_refuses_has_a_name_and_a_reason() {
        let why = "not in this preview".to_owned();
        let refused = AgentStartRefusedError::from(StartRefusal::ByGate { why });
        assert_eq!(refused.name(), "AgentStartRefusedError");
        assert_eq!(refused.reason(), StartBlockedReason::SpawnFailed);
    }
}
