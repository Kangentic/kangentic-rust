//! Why a program of the app stops.

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum ProgramError {
    #[error(transparent)]
    Link(#[from] kangentic_core_link::LinkError),
    /// In the words of the core itself, which is another process.
    #[error("{0}")]
    Core(String),
    #[error(transparent)]
    Refused(#[from] kangentic_run_guard::RunRefused),
    #[error("cannot tell where to keep the port's data, because {variable} is not set")]
    NoDataHome { variable: &'static str },
    #[error("this program is not in a checkout of the repo, so there are no screens to build")]
    NoCheckout,
    #[error("{what}: {source}")]
    Io { what: String, source: io::Error },
}

impl ProgramError {
    /// For `map_err`: what was being done when it failed.
    pub fn io(what: impl Into<String>) -> impl FnOnce(io::Error) -> Self {
        let what = what.into();
        move |source| Self::Io { what, source }
    }
}
