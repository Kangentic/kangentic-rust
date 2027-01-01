//! `IPC.BROWSER_CAPTURE_SEND`: a picture of the page, with the user's notes on it, goes to the agent of the task.
//!
//! The picture lives in the folder of the session, which goes with the session. The agent gets its path, and reads it
//! by itself.

use std::fmt;
use std::io;
use std::path::Path;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::files::Files;
use kangentic_automations::held_messages::AGENT_STARTING_REFUSAL;
use kangentic_automations::turn_end::turn_app::PasteOptions;
use kangentic_browser_sessions::pane::annotation_drafts::annotation_capture_path;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::files::session_captures::{path_for_agent, session_capture_dir};
use kangentic_shared_domain::js;
use kangentic_shared_types::{BrowserCaptureAndSendResult, BrowserCaptureInput};
use serde_json::Value;

use super::BrowserMessages;
use crate::app::Failure;
use crate::browser::browser_payload::{
    AnnotationsPayloadPaths, CaptureRules, build_annotations_payload, build_prompt_payload,
    is_valid_session_id, read_capture_input,
};

/// The disk, for what goes with a message.
pub trait CaptureFiles {
    /// Makes the folder, and those above it.
    fn create_folder(&self, folder: &str) -> LocalBoxFuture<'static, io::Result<()>>;

    fn write(&self, file: &str, bytes: Vec<u8>) -> LocalBoxFuture<'static, io::Result<()>>;

    fn copy(&self, from: &Path, to: &str) -> LocalBoxFuture<'static, io::Result<()>>;
}

/// The real disk, on the threads tokio has for work that blocks.
#[derive(Clone)]
pub struct DiskCaptures(pub Arc<dyn Files>);

impl DiskCaptures {
    fn run(
        &self,
        work: impl FnOnce(&dyn Files) -> io::Result<()> + Send + 'static,
    ) -> LocalBoxFuture<'static, io::Result<()>> {
        let files = self.0.clone();
        let running = tokio::task::spawn_blocking(move || work(&*files));
        Box::pin(async move { running.await.map_err(io::Error::other)? })
    }
}

impl CaptureFiles for DiskCaptures {
    fn create_folder(&self, folder: &str) -> LocalBoxFuture<'static, io::Result<()>> {
        let folder = folder.to_owned();
        self.run(move |files| files.create_directories(&folder))
    }

    fn write(&self, file: &str, bytes: Vec<u8>) -> LocalBoxFuture<'static, io::Result<()>> {
        let file = file.to_owned();
        self.run(move |files| files.write(&file, &bytes))
    }

    fn copy(&self, from: &Path, to: &str) -> LocalBoxFuture<'static, io::Result<()>> {
        let (from, to) = (from.to_string_lossy().into_owned(), to.to_owned());
        self.run(move |files| files.copy(&from, &to))
    }
}

impl fmt::Debug for DiskCaptures {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiskCaptures")
            .finish_non_exhaustive()
    }
}

/// Where the files of one message go.
struct CapturePlace {
    project_root: String,
    folder: String,
    agent_folder: String,
    /// The time of the message in milliseconds, which makes the names its own.
    stamp: i64,
}

impl BrowserMessages {
    /// `BROWSER_CAPTURE_SEND`
    ///
    /// # Errors
    /// A refusal while the agent starts, and when it did not take the message. Otherwise when the page left something
    /// out or a file cannot be written.
    pub async fn capture_and_send(
        &self,
        input: Value,
    ) -> Result<BrowserCaptureAndSendResult, Failure> {
        for (member, refusal) in [
            ("sessionId", "captureAndSend requires a sessionId"),
            ("pngBase64", "captureAndSend requires pngBase64"),
            ("cwd", "captureAndSend requires cwd"),
        ] {
            if input[member].as_str().is_none_or(str::is_empty) {
                return Err(refusal.into());
            }
        }
        let input = read_capture_input(input)?;
        if !is_valid_session_id(&input.session_id) {
            return Err("captureAndSend received malformed sessionId".into());
        }
        let parts = &self.parts;
        // What is typed now would be lost. The pane keeps the notes.
        if parts.sessions.is_agent_starting(&input.session_id) {
            return Err(RefusalError::new(AGENT_STARTING_REFUSAL).into());
        }
        let project_id = input.project_id.as_ref().and_then(Option::as_deref);
        let project_path = parts.repos.context(project_id)?.project_path;
        let project_root = project_path.unwrap_or_else(|| input.cwd.clone());
        let folder = session_capture_dir(
            &CaptureRules,
            parts.platform,
            &project_root,
            &input.session_id,
        )?;
        parts.files.create_folder(&folder).await?;
        let stamp = self.now_ms();
        let screenshot = parts
            .platform
            .join(&[&folder, &format!("capture-{stamp}.png")]);
        let picture = js::from_base64(&input.png_base64);
        parts.files.write(&screenshot, picture).await?;

        // The page takes its own idea of the folder from the board, which can be behind.
        let command_folder = parts.sessions.command_folder(&input.session_id);
        let place = CapturePlace {
            project_root,
            folder,
            agent_folder: command_folder.unwrap_or_else(|| input.cwd.clone()),
            stamp,
        };
        let relative = self.agent_path(&place, &screenshot);
        if relative == screenshot {
            tracing::warn!(
                "[browser] capture path crosses drives (cwd={}); using absolute path",
                place.agent_folder
            );
        }
        let payload = if input.annotations.is_empty() {
            build_prompt_payload(&input, &relative)
        } else {
            self.annotated(&input, &place, relative).await?
        };
        self.paste(&input.session_id, &payload).await?;
        Ok(BrowserCaptureAndSendResult {
            file_path: screenshot,
        })
    }

    fn agent_path(&self, place: &CapturePlace, file: &str) -> String {
        path_for_agent(
            &CaptureRules,
            self.parts.platform,
            &place.agent_folder,
            file,
        )
    }

    /// The message of a page with annotations. What they need beside it is in files.
    async fn annotated(
        &self,
        input: &BrowserCaptureInput,
        place: &CapturePlace,
        screenshot: String,
    ) -> Result<String, Failure> {
        let CapturePlace { folder, stamp, .. } = place;
        let details = self
            .parts
            .platform
            .join(&[folder, &format!("annotations-{stamp}.xml")]);
        let paths = AnnotationsPayloadPaths {
            screenshot,
            captures: self.copy_captures(input, place).await,
            details: self.agent_path(place, &details),
        };
        let built = build_annotations_payload(input, &paths);
        if let Some(xml) = built.details_xml {
            self.parts.files.write(&details, xml.into_bytes()).await?;
        }
        Ok(built.payload)
    }

    /// Copies what the page looked like for each annotation that the screenshot does not show, and says where the
    /// agent finds it. A message goes out without a copy that failed.
    async fn copy_captures(
        &self,
        input: &BrowserCaptureInput,
        place: &CapturePlace,
    ) -> IndexMap<String, String> {
        let mut captures = IndexMap::new();
        for annotation in input
            .annotations
            .iter()
            .filter(|annotation| !annotation.in_viewport)
        {
            let id = annotation.capture_id.as_ref();
            let Some(id) = id.filter(|id| !captures.contains_key(*id)) else {
                continue;
            };
            let name = format!("annotation-{}-{}.png", annotation.number, place.stamp);
            let target = self.parts.platform.join(&[&place.folder, &name]);
            match self.copy_capture(input, place, id, &target).await {
                Ok(()) => {
                    captures.insert(id.clone(), self.agent_path(place, &target));
                }
                Err(error) => {
                    self.report(&error, "annotation_capture_copy");
                    tracing::warn!(
                        "[browser] annotation {} capture missing {error}",
                        annotation.number
                    );
                }
            }
        }
        captures
    }

    async fn copy_capture(
        &self,
        input: &BrowserCaptureInput,
        place: &CapturePlace,
        id: &str,
        target: &str,
    ) -> Result<(), Failure> {
        let source = annotation_capture_path(Path::new(&place.project_root), &input.task_id, id)?;
        Ok(self.parts.files.copy(&source, target).await?)
    }

    async fn paste(&self, session_id: &str, payload: &str) -> Result<(), Failure> {
        let parts = &self.parts;
        let agent = parts.sessions.agent_name(session_id);
        let agent = agent.filter(|name| !name.is_empty());
        let options = PasteOptions {
            source: "browser-capture".to_owned(),
            signal: None,
            automated: false,
            is_from_person: true,
            bracketed: true,
            clearance_timeout_ms: None,
            without_second_enter: false,
            verifier: agent.and_then(|name| (parts.paste_verifier)(&name)),
            on_entered: None,
        };
        let pasted = parts.terminal.submit(session_id, payload, options).await;
        pasted.map_err(|error| match parts.paste_errors.sender_message(&*error) {
            Some(message) => RefusalError::with_cause(message, error.to_string()).into(),
            None => error,
        })
    }
}
