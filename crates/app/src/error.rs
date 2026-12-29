//! Why the program stops.

use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Link(#[from] kangentic_core_link::LinkError),
    /// In the words of the core itself, which is another process.
    #[error("{0}")]
    Core(String),
    #[error(transparent)]
    Refused(#[from] kangentic_run_guard::RunRefused),
    #[error(transparent)]
    MayNotStart(#[from] crate::core::MayNotStart),
    #[error("cannot tell where to keep the port's data, because {variable} is not set")]
    NoDataHome { variable: &'static str },
    #[error(
        "unknown argument {argument}. Use nothing, `--cwd=<folder>`, `--data-dir=<folder>`, `live [--pages <crate>]`, `preview [--fresh] [--real-agents] [--env KEY=VALUE] [--no-watch]`, `preview --stop [--port=N]`, `preview --wait --port=N`, `screens [--small | --names]`, `package [--without-runtime] [--built-screens]`, `clean [--dry-run] [--here]` or `stop`, and `--unfocused`"
    )]
    UnknownArgument { argument: String },
    /// Why there is no preview.
    #[error("{0}")]
    Preview(String),
    #[error("this program is not in a checkout of the repo, so there are no screens to build")]
    NoCheckout,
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
    #[error("{what}: {source}")]
    Io { what: String, source: io::Error },
    #[error("the window could not be opened: {0}")]
    Window(#[from] tauri::Error),
}

impl AppError {
    /// For `map_err`: what was being done when it failed.
    pub fn io(what: impl Into<String>) -> impl FnOnce(io::Error) -> Self {
        let what = what.into();
        move |source| Self::Io { what, source }
    }
}
