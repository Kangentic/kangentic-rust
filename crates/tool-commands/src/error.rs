//! What a command can fail with.

use std::error::Error;

use kangentic_artifact_store::error::ArtifactError;
use kangentic_db_repositories::RepositoryError;
use kangentic_remote_hosts::host_transfer::HOST_TRANSFER_ERROR_NAME;
use kangentic_workflow_core::WorkflowError;

/// Why a command did not end in an answer. The text is the one the agent reads.
#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    /// The command said no. [`run`](crate::run) turns it into an answer with `success: false`, so its callers
    /// never see it. Callers of the crate's other functions do.
    #[error("{0}")]
    Declined(String),
    /// The original's `RefusalError`, which is never reported as a defect.
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Repository(RepositoryError),
    #[error(transparent)]
    Workflow(WorkflowError),
    /// Another part of the app failed.
    #[error("{0}")]
    App(Box<dyn Error>),
}

pub(crate) type Result<T, E = CommandError> = std::result::Result<T, E>;

impl CommandError {
    pub(crate) fn declined(message: impl Into<String>) -> Self {
        Self::Declined(message.into())
    }
}

/// Ends a command with an answer that says no.
pub(crate) fn decline<T>(message: impl Into<String>) -> Result<T> {
    Err(CommandError::declined(message))
}

impl From<RepositoryError> for CommandError {
    fn from(error: RepositoryError) -> Self {
        match error {
            RepositoryError::Refused(message) => Self::Refused(message),
            other => Self::Repository(other),
        }
    }
}

impl From<rusqlite::Error> for CommandError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Repository(error.into())
    }
}

impl From<WorkflowError> for CommandError {
    fn from(error: WorkflowError) -> Self {
        match error {
            WorkflowError::Refused(message) => Self::Refused(message),
            WorkflowError::Repository(error) => error.into(),
            other => Self::Workflow(other),
        }
    }
}

/// `isRefusal`: what an artifact command says instead of failing, which is also that the host did not do its part.
pub(crate) fn artifact_refusal(error: &ArtifactError) -> Option<String> {
    match error {
        ArtifactError::Refused(message) => Some(message.clone()),
        ArtifactError::Failed(caught) => {
            let is_host = caught.facts().error.name.as_deref() == Some(HOST_TRANSFER_ERROR_NAME);
            is_host.then(|| caught.to_string())
        }
    }
}

/// As `answering` has it.
impl From<ArtifactError> for CommandError {
    fn from(error: ArtifactError) -> Self {
        match artifact_refusal(&error) {
            Some(message) => Self::Declined(message),
            None => Self::App(Box::new(error)),
        }
    }
}
