//! `app-server-rpc.ts`: a conversation with `codex app-server`, one line of JSON for each message.

use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_print::parse_json_line;
use kangentic_agent_common::agent::cli::cli_target::CliRunError;
use kangentic_agent_common::process::{ChildEvent, NodeError};
use kangentic_agent_common::utility_process::off_main_cli::OffMainChild;
use kangentic_shared_domain::js;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::json::{Record, is_truthy};

/// Why the app-server gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum AppServerError {
    #[error("timed out")]
    TimedOut,
    #[error("initialize failed")]
    InitializeFailed,
    /// It answered this request with an error.
    #[error("{0} failed")]
    RequestFailed(&'static str),
    #[error("app-server exited before answering")]
    Exited,
    #[error(transparent)]
    Failed(#[from] NodeError),
    #[error(transparent)]
    NotStarted(#[from] CliRunError),
    /// The folder it was to run in could not be made.
    #[error(transparent)]
    Folder(#[from] std::io::Error),
}

/// The first message of a conversation.
pub(super) fn initialize_request() -> Value {
    let client = json!({ "name": "kangentic", "title": "Kangentic", "version": "0" });
    request(1, "initialize", json!({ "clientInfo": client }))
}

/// What follows the answer to it.
pub(super) fn initialized_notification() -> Value {
    json!({ "jsonrpc": "2.0", "method": "initialized" })
}

pub(super) fn request(id: u32, method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
}

/// A message as it is sent.
pub(super) fn line_of(message: &Value) -> String {
    format!("{}\n", js::stringify(message))
}

/// `converseWithAppServer(...)`: a running app-server that said it is ready. Whoever started it stops it.
pub(super) struct AppServer<'run> {
    run: &'run mut OffMainChild,
    unread: String,
    /// The whole conversation ends by then.
    deadline: Instant,
}

impl<'run> AppServer<'run> {
    pub(super) async fn initialize(
        run: &'run mut OffMainChild,
        timeout: Duration,
    ) -> Result<Self, AppServerError> {
        let mut server = Self {
            run,
            unread: String::new(),
            deadline: Instant::now() + timeout,
        };
        if is_truthy(server.ask(1, &initialize_request()).await?.get("error")) {
            return Err(AppServerError::InitializeFailed);
        }
        server.send(&initialized_notification());
        Ok(server)
    }

    /// Sends a request, and reads on until the answer to it. A notification, an answer to something else and a
    /// line that is not JSON are skipped.
    pub(super) async fn ask(&mut self, id: u32, request: &Value) -> Result<Record, AppServerError> {
        self.send(request);
        loop {
            while let Some((line, rest)) = self.unread.split_once('\n') {
                let message = parse_json_line(line);
                self.unread = rest.to_owned();
                if let Some(message) = message
                    && message.get("id").and_then(Value::as_f64) == Some(f64::from(id))
                {
                    return Ok(message);
                }
            }
            let event = tokio::time::timeout_at(self.deadline, self.run.child.events.recv()).await;
            match event {
                Err(_) => return Err(AppServerError::TimedOut),
                Ok(Some(ChildEvent::Stdout(chunk))) => {
                    self.unread.push_str(&String::from_utf8_lossy(&chunk));
                }
                Ok(Some(ChildEvent::Failed(error))) => return Err(error.into()),
                Ok(Some(ChildEvent::Exit(_) | ChildEvent::Close(_)) | None) => {
                    return Err(AppServerError::Exited);
                }
                Ok(Some(
                    ChildEvent::Spawned | ChildEvent::Stderr(_) | ChildEvent::StdinFailed(_),
                )) => {}
            }
        }
    }

    fn send(&self, message: &Value) {
        self.run
            .child
            .handle
            .write_stdin(line_of(message).as_bytes());
    }
}
