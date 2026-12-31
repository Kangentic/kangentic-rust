//! Why the program stops.

use std::io;
use std::path::PathBuf;

use kangentic_core_link::LinkError;
use kangentic_program::ProgramError;
use kangentic_run_guard::RunRefused;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// What each program of the app can fail with.
    #[error(transparent)]
    Program(#[from] ProgramError),
    #[error(transparent)]
    MayNotStart(#[from] kangentic_core::MayNotStart),
    #[error(
        "unknown argument {argument}. Use nothing, `--cwd=<folder>`, `--data-dir=<folder>`, `live [--pages <crate>]`, `preview [--fresh] [--real-agents] [--env KEY=VALUE] [--no-watch]`, `preview --stop [--port=N]`, `preview --wait --port=N`, `screens [--small | --names]`, `package [--without-runtime] [--built-screens] [--signed]`, `clean [--dry-run] [--here]` or `stop`, and `--unfocused`"
    )]
    UnknownArgument { argument: String },
    /// Why there is no preview.
    #[error("{0}")]
    Preview(String),
    #[error("{} is missing. {how}", .path.display())]
    NoTool { path: PathBuf, how: String },
    #[error("{program} did not finish well")]
    ToolFailed { program: &'static str },
    #[error("the package is not whole: {0}")]
    NotWhole(String),
    #[error(
        "the C++ runtime on this computer is {found}, and the libraries need {wanted}. Install a newer Visual Studio, or build a package for this computer only with `--without-runtime`"
    )]
    OldRuntime { found: String, wanted: String },
    #[error("the window could not be opened: {0}")]
    Window(#[from] tauri::Error),
}

impl AppError {
    /// For `map_err`: what was being done when it failed.
    pub fn io(what: impl Into<String>) -> impl FnOnce(io::Error) -> Self {
        let failed = ProgramError::io(what);
        move |source| Self::Program(failed(source))
    }
}

impl From<LinkError> for AppError {
    fn from(error: LinkError) -> Self {
        Self::Program(error.into())
    }
}

impl From<RunRefused> for AppError {
    fn from(error: RunRefused) -> Self {
        Self::Program(error.into())
    }
}
