//! What can go wrong with a file with names.

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SymbolsError {
    #[error("{path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("{path} cannot be read: {why}")]
    Unreadable { path: PathBuf, why: String },
    #[error("{path} has no number that ties it to its program")]
    NoNumber { path: PathBuf },
    #[error("{program} did its work and said no: {code:?}")]
    ToolFailed { program: String, code: Option<i32> },
    #[error("{}", .0.join("\n"))]
    NotWhole(Vec<String>),
    #[error("this is no report: {0}")]
    NoReport(String),
}

pub fn of_file(path: &Path) -> impl FnOnce(io::Error) -> SymbolsError + use<> {
    let path = path.to_path_buf();
    move |source| SymbolsError::File { path, source }
}

pub fn unreadable(path: &Path, why: impl ToString) -> SymbolsError {
    SymbolsError::Unreadable {
        path: path.to_path_buf(),
        why: why.to_string(),
    }
}
