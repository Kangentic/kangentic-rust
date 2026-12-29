//! What the components ask the core.

use dioxus::prelude::*;
use kangentic_core_link::{Failure, Request};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_types::{
    AgentSummarizeInput, AgentSummarizeResult, RendererErrorContext, ipc,
};
use kangentic_ui_kit::link::Core;
use serde::{Deserialize, Serialize};

/// `shell.openExternal`: opens a link in the default browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenExternal {
    pub url: String,
}

impl Request for OpenExternal {
    const NAME: &'static str = ipc::SHELL_OPEN_EXTERNAL;
    type Answer = ();
}

/// `sessions.setFocused`: the sessions whose terminals are in view.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetFocused {
    pub session_ids: Vec<String>,
}

impl Request for SetFocused {
    const NAME: &'static str = ipc::SESSION_SET_FOCUSED;
    type Answer = ();
}

/// `analytics.trackRendererError`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackRendererError {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<RendererErrorContext>,
}

impl Request for TrackRendererError {
    const NAME: &'static str = ipc::TRACK_RENDERER_ERROR;
    type Answer = ();
}

/// `app.restart`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Restart {}

impl Request for Restart {
    const NAME: &'static str = ipc::APP_RESTART;
    type Answer = ();
}

/// `agent.summarize`: a short title for a longer text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summarize {
    pub input: AgentSummarizeInput,
}

impl Request for Summarize {
    const NAME: &'static str = ipc::AGENT_SUMMARIZE;
    type Answer = AgentSummarizeResult;
}

/// Asks and does not wait: `void window.electronAPI...`.
pub fn send<Message: Request<Answer = ()>>(core: &Core, message: Message) {
    let core = core.clone();
    spawn(async move {
        if let Err(error) = core.request(&message).await {
            // As in the original, nobody hears of it. The core has reported it.
            tracing::warn!(%error, name = Message::NAME, "a request failed");
        }
    });
}

/// Opens a link in the default browser: `void window.electronAPI.shell.openExternal(url)`.
pub fn open_external(core: &Core, url: String) {
    send(core, OpenExternal { url });
}

/// The failure of a request as the error the original catches.
#[must_use]
pub fn caught(failure: &Failure) -> CaughtError {
    CaughtError {
        name: Some(failure.name.clone()),
        message: failure.message.clone(),
        code: failure.code.clone().map(ErrorCode::Text),
        seen: failure.seen,
        ..CaughtError::default()
    }
}
