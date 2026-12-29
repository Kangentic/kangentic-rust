//! What can go wrong in a command that reads the checkout.

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ToolError {
    #[error("{path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("{path} cannot be read: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{0} did not start or said no")]
    Program(String),
    #[error("{0}")]
    Refused(String),
}

pub fn of_file(path: &Path) -> impl FnOnce(io::Error) -> ToolError + use<> {
    let path = path.to_path_buf();
    move |source| ToolError::File { path, source }
}

pub fn of_json(path: &Path) -> impl FnOnce(serde_json::Error) -> ToolError + use<> {
    let path = path.to_path_buf();
    move |source| ToolError::Json { path, source }
}
