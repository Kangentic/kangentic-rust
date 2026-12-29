//! `board-tool-read` and `board-tool-write`: the board's tools, as an agent has them, for a phone.

use std::io;
use std::sync::Arc;

use kangentic_agent_commands::StagedAttachment;
use kangentic_automations::app::Failure;
use kangentic_db_repositories::attachment_from_bytes;
use kangentic_mobile_bridge_relay::uploads::resolve::resolve_finished_uploads;
use kangentic_mobile_bridge_relay::uploads::store::{StagedUpload, UploadStore};
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::wire::messages::CapabilityErrorCode;
use kangentic_protocol::wire::payloads::{
    BoardToolResponse, CapabilityRequestPayload, parse_capability_request_payload,
};
use kangentic_shared_domain::missing_file::is_not_found;
use serde_json::{Map, Value};
use tokio::task::spawn_blocking;

use super::board_tool_allowlist::{BoardToolAccess, is_board_tool_allowed};
use crate::app::PhoneApp;
use crate::capability_router::Answer;
use crate::phone_tasks::{PhoneUploads, ToolCall};

/// The tools that put files on a task.
const ATTACHING_TOOLS: [&str; 4] = [
    "create_task",
    "update_task",
    "create_backlog_task",
    "update_backlog_item",
];

/// Uploads a tool puts on a task. No other tool can take them meanwhile.
struct Storing {
    store: UploadStore,
    uploads: Vec<Arc<StagedUpload>>,
}

impl Storing {
    /// `None` when another tool has one of them.
    fn begin(store: &UploadStore, uploads: Vec<Arc<StagedUpload>>) -> Option<Self> {
        store.begin_storing(&uploads).then(|| Self {
            store: store.clone(),
            uploads,
        })
    }
}

impl Drop for Storing {
    fn drop(&mut self) {
        self.store.end_storing(&self.uploads);
    }
}

async fn staged_attachments(
    parts: &PhoneUploads,
    uploads: &[Arc<StagedUpload>],
) -> io::Result<Vec<StagedAttachment>> {
    let (files, uploads) = (Arc::clone(&parts.files), uploads.to_vec());
    let reading = spawn_blocking(move || {
        let staged = uploads.iter().map(|upload| {
            let facts = &upload.facts;
            let bytes = files.read(&facts.local_path)?;
            let named_path = facts.local_path.to_string_lossy();
            Ok(StagedAttachment {
                file_path: facts.display_name.clone(),
                file: attachment_from_bytes(&bytes, &named_path, Some(&facts.display_name)),
            })
        });
        staged.collect()
    });
    reading
        .await
        .unwrap_or_else(|stopped| Err(io::Error::other(stopped)))
}

/// The ids in `uploadIds`, or why they are none.
fn upload_ids_of(tool: &str, value: Option<Value>) -> Result<Vec<String>, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };
    if !ATTACHING_TOOLS.contains(&tool) {
        return Err(format!("\"uploadIds\" is not a parameter of {tool}"));
    }
    let ids = value.as_array().and_then(|ids| {
        let ids = ids.iter().map(|id| id.as_str().filter(|id| !id.is_empty()));
        ids.map(|id| id.map(str::to_owned)).collect()
    });
    ids.ok_or_else(|| "\"uploadIds\" must be a list of upload ids".to_owned())
}

/// The project the call is about: the one it names, or the one that is open on the desktop.
fn project_of(app: &PhoneApp, params: &Map<String, Value>) -> Option<String> {
    let named = params
        .get("project")
        .and_then(Value::as_str)
        .map(str::to_owned);
    // An empty name counts as named, and is no project.
    named
        .or_else(|| app.actions.tools.open_project())
        .filter(|project_id| !project_id.is_empty())
}

/// # Errors
/// When the payload is bad, the global database or an uploaded file cannot be read, or the tool fails.
pub async fn board_tool(
    app: &PhoneApp,
    device_id: &str,
    access: BoardToolAccess,
    payload: &Value,
) -> Result<Answer, Failure> {
    let verb = match access {
        BoardToolAccess::Read => CapabilityVerb::BoardToolRead,
        BoardToolAccess::Mutate => CapabilityVerb::BoardToolWrite,
    };
    let payload = parse_capability_request_payload(verb, payload)?;
    let (CapabilityRequestPayload::BoardToolRead(request)
    | CapabilityRequestPayload::BoardToolWrite(request)) = payload
    else {
        return Ok(Answer::Done(None));
    };
    let tool = request.tool;
    if !is_board_tool_allowed(&tool, access) {
        return Ok(Answer::refused(format!(
            "Tool not allowed for {}: {tool}",
            access.verb()
        )));
    }
    let Value::Object(mut params) = request.params else {
        return Ok(Answer::refused("\"params\" must be an object"));
    };
    let raw_upload_ids = params.shift_remove("uploadIds");
    let has_paths = params
        .get("attachments")
        .is_some_and(|paths| !paths.is_null());
    if has_paths && ATTACHING_TOOLS.contains(&&*tool) {
        return Ok(Answer::refused(
            "A phone cannot attach files by path; upload them and pass \"uploadIds\"",
        ));
    }
    let upload_ids = match upload_ids_of(&tool, raw_upload_ids) {
        Ok(upload_ids) => upload_ids,
        Err(refusal) => return Ok(Answer::refused(refusal)),
    };
    let Some(project_id) = project_of(app, &params) else {
        return Ok(Answer::refused(
            "No project is currently open and no project was specified",
        ));
    };
    let Some(run) = app.actions.tools.of_project(&project_id)? else {
        return Ok(Answer::refused(format!("No such project: {project_id}")));
    };

    let parts = &app.actions.uploads;
    let mut uploads = Vec::new();
    if !upload_ids.is_empty() {
        match resolve_finished_uploads(&parts.store, &upload_ids, device_id, &project_id) {
            Ok(resolved) => uploads = resolved,
            Err(refusal) => return Ok(Answer::refused_with(refusal.code(), refusal.to_string())),
        }
    }
    let Some(storing) = Storing::begin(&parts.store, uploads) else {
        return Ok(Answer::refused_with(
            CapabilityErrorCode::UnknownUpload,
            "The upload is already being stored",
        ));
    };
    let mut attachments = Vec::new();
    if !storing.uploads.is_empty() {
        attachments = match staged_attachments(parts, &storing.uploads).await {
            Ok(attachments) => attachments,
            Err(error) if is_not_found(&error) => {
                return Ok(Answer::refused_with(
                    CapabilityErrorCode::UnknownUpload,
                    "No such upload",
                ));
            }
            Err(error) => return Err(error.into()),
        };
    }
    let call = ToolCall {
        tool,
        params,
        attachments,
    };
    let response = run(call).await?;
    if !response.success {
        let error = response.error.or(response.message);
        return Ok(Answer::refused(
            error.unwrap_or_else(|| "Tool call failed".to_owned()),
        ));
    }
    // The task has copies of its own now.
    for upload in &storing.uploads {
        parts.store.consume(upload).await;
    }
    match response.data {
        Some(result) => Answer::done(&BoardToolResponse { result }),
        None => Ok(Answer::Done(Some(Value::Object(Map::new())))),
    }
}
