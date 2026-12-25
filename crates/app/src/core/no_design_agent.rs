//! What is true of a core with no Design agent, no agent's terminal and no page of its own, for the artifacts.
//!
//! `join-agents` replaces [`NoDesignAgent`]. `join-all` has the browser, and replaces the rest.

use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::artifact_publishing::ArtifactPublishing;
use kangentic_agent_launch::board_prompts::{PasteFailure, TaskSendTarget};
use kangentic_app_messages_tasks::local_artifacts::TaskDesigner;
use kangentic_app_services::app::Failure;
use kangentic_app_services::clipboard_image::{Clipboard, ClipboardEntry, Picture};
use kangentic_artifact_store::board_pick::ViewerPages;
use kangentic_artifact_store::error::{ArtifactError, Result};
use kangentic_artifact_store::live_page::{
    PageFrame, SnapshotPages, SnapshotRequest, SnapshotWork, StillPages, StillWork,
};
use kangentic_artifact_store::outside::{
    AgentPaste, AgentTerminals, DeliveredFile, SessionFile, SessionFileTarget, SessionFiles, TaskAgents,
};
use kangentic_artifact_store::picture_size::PictureSize;
use kangentic_shared_types::BoardPromptSendResultOutcome;

use super::no_agents::NO_SESSION;

const NO_PAGE: &str = "The core opens no page to draw yet";

fn no_session() -> ArtifactError {
    ArtifactError::Refused(NO_SESSION.to_owned())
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
    async fn paste(&self, _paste: AgentPaste) -> std::result::Result<(), PasteFailure<ArtifactError>> {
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

/// The hidden pages that pictures and copies of links are taken of, and the viewers in the windows.
pub struct NoHiddenPages;

#[async_trait]
impl StillPages for NoHiddenPages {
    async fn with_still_page(&self, _url: &str, _size: PictureSize, _work: StillWork<'_>) -> Result<()> {
        Err(ArtifactError::Refused(NO_PAGE.to_owned()))
    }
}

#[async_trait]
impl SnapshotPages for NoHiddenPages {
    async fn with_snapshot_page(&self, _request: SnapshotRequest, _work: SnapshotWork<'_>) -> Result<()> {
        Err(ArtifactError::Refused(NO_PAGE.to_owned()))
    }
}

impl ViewerPages for NoHiddenPages {
    fn shown_in(&self, _window_id: u32, _page_id: i64) -> Option<Arc<dyn PageFrame>> {
        None
    }
}

/// A picture for the clipboard is one of a hidden page, so there is none to put there.
pub struct NoClipboard;

impl Clipboard for NoClipboard {
    fn read(&self) -> LocalBoxFuture<'_, std::result::Result<Vec<Rc<dyn ClipboardEntry>>, Failure>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn write_png(&self, _png: Vec<u8>) -> LocalBoxFuture<'_, std::result::Result<(), Failure>> {
        Box::pin(async { Err(NO_PAGE.into()) })
    }

    fn decode(&self, _bytes: &[u8]) -> Rc<dyn Picture> {
        Rc::new(EmptyPicture)
    }
}

/// `nativeImage.createEmpty()`
struct EmptyPicture;

impl Picture for EmptyPicture {
    fn is_empty(&self) -> bool {
        true
    }

    fn size(&self) -> (f64, f64) {
        (0.0, 0.0)
    }

    fn resized(&self, _width: f64, _height: f64) -> Rc<dyn Picture> {
        Rc::new(Self)
    }

    fn to_png(&self) -> Vec<u8> {
        Vec::new()
    }
}
