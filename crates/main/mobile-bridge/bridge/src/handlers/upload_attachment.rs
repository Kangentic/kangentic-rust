//! `upload-attachment`: a file from the phone in pieces, and its paste into a session.

use std::path::PathBuf;
use std::sync::Arc;

use kangentic_automations::app::Failure;
use kangentic_mobile_bridge_relay::uploads::paste::{PasteError, paste_uploads_into_session};
use kangentic_mobile_bridge_relay::uploads::resolve::resolve_finished_uploads;
use kangentic_mobile_bridge_relay::uploads::store::{
    BeginOutcome, NewUpload, PieceOutcome, StagedUpload,
};
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::wire::base64url::base64_url_decode;
use kangentic_protocol::wire::messages::CapabilityErrorCode;
use kangentic_protocol::wire::payloads::{
    CapabilityRequestPayload, UPLOAD_ATTACHMENT_MAX_BYTES, UPLOAD_PIECE_MAX_BYTES,
    UploadAttachmentRequest, UploadBeginResponse, UploadDiscardResponse, UploadFinishResponse,
    UploadPasteResponse, UploadPieceResponse, UploadStatusResponse,
    parse_capability_request_payload,
};
use kangentic_shared_domain::sessions::is_shell_pane_session;
use serde_json::Value;

use super::known_project::resolve_known_project;
use super::session_refusals::{
    not_accepting_input, paste_refused, session_starting, unknown_session,
};
use crate::app::PhoneApp;
use crate::capability_router::Answer;

fn unknown_upload() -> Answer {
    Answer::refused_with(CapabilityErrorCode::UnknownUpload, "No such upload")
}

/// # Errors
/// When the payload is bad, or the disk or the terminal fails.
pub async fn upload_attachment(
    app: &PhoneApp,
    device_id: &str,
    payload: &Value,
) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::UploadAttachment, payload)?;
    let CapabilityRequestPayload::UploadAttachment(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let store = &app.actions.uploads.store;
    let find = |upload_id: &str| store.resolve(upload_id, device_id, None);
    match request {
        UploadAttachmentRequest::Begin {
            project_id,
            filename,
            size_bytes,
            ..
        } => begin(app, device_id, &project_id, filename, size_bytes).await,
        UploadAttachmentRequest::Piece {
            upload_id,
            offset,
            data,
        } => match find(&upload_id) {
            Some(upload) => piece(app, &upload, offset, &data).await,
            None => Ok(unknown_upload()),
        },
        UploadAttachmentRequest::Status { upload_id } => match find(&upload_id) {
            Some(upload) => Answer::done(&UploadStatusResponse {
                received_bytes: upload.received_bytes(),
                finished: upload.is_finished(),
            }),
            None => Ok(unknown_upload()),
        },
        UploadAttachmentRequest::Finish { upload_id } => match find(&upload_id) {
            Some(upload) => finish(app, &upload),
            None => Ok(unknown_upload()),
        },
        UploadAttachmentRequest::Discard { upload_id } => Answer::done(&UploadDiscardResponse {
            discarded: store.discard(&upload_id, device_id).await,
        }),
        UploadAttachmentRequest::Paste {
            session_id,
            upload_ids,
        } => paste(app, device_id, &session_id, &upload_ids).await,
    }
}

async fn begin(
    app: &PhoneApp,
    device_id: &str,
    project_id: &str,
    filename: String,
    size_bytes: u64,
) -> Result<Answer, Failure> {
    let Some(project) = resolve_known_project(app.boards.projects(), project_id)? else {
        return Ok(Answer::refused_with(
            CapabilityErrorCode::UnknownProject,
            format!("No such project: {project_id}"),
        ));
    };
    if size_bytes > UPLOAD_ATTACHMENT_MAX_BYTES {
        return Ok(Answer::refused_with(
            CapabilityErrorCode::AttachmentTooLarge,
            format!(
                "An upload holds at most {}MB",
                UPLOAD_ATTACHMENT_MAX_BYTES / 1024 / 1024
            ),
        ));
    }
    let new = NewUpload {
        device_id: device_id.to_owned(),
        project_id: project.project_id,
        project_path: PathBuf::from(project.project_path),
        filename,
        size_bytes,
    };
    match app.actions.uploads.store.begin(new).await? {
        BeginOutcome::Begun(upload) => Answer::done(&UploadBeginResponse {
            upload_id: upload.facts.upload_id.clone(),
            piece_bytes: UPLOAD_PIECE_MAX_BYTES,
        }),
        BeginOutcome::Limit => Ok(Answer::refused_with(
            CapabilityErrorCode::UploadLimit,
            "This device holds as many uploads as the desktop keeps for one device",
        )),
    }
}

async fn piece(
    app: &PhoneApp,
    upload: &Arc<StagedUpload>,
    offset: u64,
    data: &str,
) -> Result<Answer, Failure> {
    let Ok(bytes) = base64_url_decode(data) else {
        return Ok(Answer::refused(
            "upload-attachment piece has malformed \"data\"",
        ));
    };
    if u64::try_from(bytes.len()).is_ok_and(|length| length > UPLOAD_PIECE_MAX_BYTES) {
        return Ok(Answer::refused_with(
            CapabilityErrorCode::AttachmentTooLarge,
            format!("A piece holds at most {UPLOAD_PIECE_MAX_BYTES} bytes"),
        ));
    }
    let store = &app.actions.uploads.store;
    match store.append_piece(upload, offset, bytes).await? {
        PieceOutcome::Appended { received_bytes } | PieceOutcome::Repeat { received_bytes } => {
            Answer::done(&UploadPieceResponse { received_bytes })
        }
        PieceOutcome::TooLarge => Ok(Answer::refused_with(
            CapabilityErrorCode::AttachmentTooLarge,
            "The piece runs past the declared size",
        )),
        PieceOutcome::OutOfOrder | PieceOutcome::Finished => Ok(Answer::refused_with(
            CapabilityErrorCode::UploadOutOfOrder,
            format!(
                "The desktop holds {} bytes of this upload",
                upload.received_bytes()
            ),
        )),
    }
}

fn finish(app: &PhoneApp, upload: &StagedUpload) -> Result<Answer, Failure> {
    let facts = &upload.facts;
    if !app.actions.uploads.store.finish(upload) {
        return Ok(Answer::refused_with(
            CapabilityErrorCode::UploadIncomplete,
            format!(
                "The desktop holds {} of {} bytes",
                upload.received_bytes(),
                facts.size_bytes
            ),
        ));
    }
    Answer::done(&UploadFinishResponse {
        upload_id: facts.upload_id.clone(),
        size_bytes: facts.size_bytes,
        media_type: facts.media_type.clone(),
    })
}

async fn paste(
    app: &PhoneApp,
    device_id: &str,
    session_id: &str,
    upload_ids: &[String],
) -> Result<Answer, Failure> {
    let session = app.sessions.session(session_id);
    let Some(session) = session.filter(|session| !is_shell_pane_session(session)) else {
        return Ok(unknown_session(session_id));
    };
    if !app.sessions.is_writable(session_id) {
        return Ok(not_accepting_input(&session));
    }
    if app.sessions.is_agent_starting(session_id) {
        return Ok(session_starting());
    }
    let parts = &app.actions.uploads;
    let uploads =
        match resolve_finished_uploads(&parts.store, upload_ids, device_id, &session.project_id) {
            Ok(uploads) => uploads,
            Err(refusal) => return Ok(Answer::refused_with(refusal.code(), refusal.to_string())),
        };
    match paste_uploads_into_session(&*parts.sessions, &parts.store, session_id, &uploads, None)
        .await
    {
        Ok(()) => Answer::done(&UploadPasteResponse { pasted: true }),
        Err(PasteError::Refused(refusal)) => Ok(paste_refused(&refusal)),
        Err(PasteError::Terminal(error)) => Err(error),
    }
}
