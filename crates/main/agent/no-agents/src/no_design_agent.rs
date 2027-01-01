//! What is true for the artifacts of a core with no Design agent and no agent's terminal. `may_start.rs` says which
//! core that is.

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_agent_launch::board_prompts::{PasteFailure, TaskSendTarget};
use kangentic_app_traits::PartError;
use kangentic_artifacts::delivery::notes_relay::RelayDesigner;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::outside::{
    AgentPaste, AgentTerminals, DeliveredFile, SessionFile, SessionFileTarget, SessionFiles,
    TaskAgents,
};
use kangentic_ipc_task_handlers::local_artifacts::TaskDesigner;
use kangentic_shared_types::BoardPromptSendResultOutcome;

use crate::no_agents::NO_SESSION;

fn no_session() -> PartError {
    PartError::Refused(NO_SESSION.to_owned())
}

/// No agent draws, and none takes a message. What is sent waits for the task's next agent.
pub struct NoDesignAgent;

#[async_trait]
impl TaskDesigner for NoDesignAgent {
    fn publishing(&self, _project_id: &str) -> Result<Option<Arc<dyn ArtifactPublishing>>> {
        Ok(None)
    }

    async fn session_for(&self, _project_id: &str, _task_id: &str) -> Result<Option<String>> {
        Ok(None)
    }

    fn warm(&self, _project_id: &str, _task_id: &str) -> Result<()> {
        Ok(())
    }
}

#[async_trait]
impl TaskAgents for NoDesignAgent {
    fn live_session(&self, _task_id: &str) -> Option<String> {
        None
    }

    fn is_writable(&self, _session_id: &str) -> bool {
        false
    }

    async fn has_agent_left(&self, _session_id: &str) -> bool {
        false
    }

    fn is_launch_line_pending(&self, _session_id: &str) -> bool {
        false
    }

    fn retire(&self, _session_id: &str) {}

    fn send_target(&self, _task_id: &str) -> TaskSendTarget {
        TaskSendTarget::Hold {
            session_id: None,
            outcome: BoardPromptSendResultOutcome::Held,
        }
    }

    fn command_folder(&self, _session_id: &str) -> Option<String> {
        None
    }

    fn takes_paste_at_tool_result(&self, _session_id: &str) -> bool {
        false
    }

    fn reports_compaction(&self, _session_id: &str) -> bool {
        false
    }

    fn runs_calls_in_order(&self, _session_id: &str) -> bool {
        false
    }
}

#[async_trait]
impl AgentTerminals for NoDesignAgent {
    async fn paste(&self, _paste: AgentPaste) -> std::result::Result<(), PasteFailure<PartError>> {
        Err(PasteFailure::Other(no_session()))
    }
}

#[async_trait]
impl SessionFiles for NoDesignAgent {
    async fn deliver(
        &self,
        _target: SessionFileTarget,
        _files: Vec<SessionFile>,
    ) -> Result<Vec<Option<DeliveredFile>>> {
        Err(no_session())
    }
}

impl RelayDesigner for NoDesignAgent {
    fn refusal(&self, _project_id: &str, _task_id: &str) -> Result<Option<String>> {
        Ok(Some(NO_SESSION.to_owned()))
    }

    fn is_up(&self, _task_id: &str) -> bool {
        false
    }

    fn session(
        &self,
        _project_id: &str,
        _task_id: &str,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        Box::pin(async { Ok(None) })
    }
}
