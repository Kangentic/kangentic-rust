//! Which agent a preview starts: the mock one, or the real one when `--real-agents` was asked for.

use std::path::{Path, PathBuf};

use kangentic_agent_claude::claude::launch::cheap_start::PROGRAM;

use kangentic_run_guard::plain_path;

/// Only the supervisor sets it. Any other value means the mock agent.
pub const WHICH: &str = "KANGENTIC_PREVIEW_AGENTS";
pub const REAL: &str = "real";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewAgents {
    Mock,
    Real,
}

impl PreviewAgents {
    /// What the supervisor picked for this program.
    pub fn here() -> Self {
        if std::env::var_os(WHICH).is_some_and(|which| which == REAL) {
            Self::Real
        } else {
            Self::Mock
        }
    }
}

/// The program of the mock agent, in the data of a preview.
pub fn mock_agent(data: &Path) -> PathBuf {
    let ending = if cfg!(windows) { ".cmd" } else { "" };
    plain_path(data)
        .join("mock-agent")
        .join(format!("{PROGRAM}{ending}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mock_agent_starts_when_no_supervisor_asked_for_the_real_one() {
        assert_eq!(PreviewAgents::here(), PreviewAgents::Mock);
    }
}
