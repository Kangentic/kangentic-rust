//! The error of this crate: what a JavaScript `Error` carries here, because callers tell these errors apart
//! by name and code, and people read the message.

use std::io;

use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::host_installer::{
    HostInstallError, HostInstallErrorCode, HostInstallStep, InstallHostError,
};
use kangentic_remote_link::link::host_unreachable::{HOST_UNREACHABLE_ERROR_NAME, HostUnreachableError};
use kangentic_remote_link::node_error::{file_error, two_file_error};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_content::error_reporting::user_configuration_error::UserConfigurationError;

use crate::live_spawn_refusal::LiveRefusalSettlement;

/// What a report makes of an error.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ErrorKind {
    #[default]
    Plain,
    /// A `RefusalError`: the app said no on purpose. Never reported.
    Refusal,
    /// A `UserConfigurationError`: the user's own setup has to change. Never reported.
    UserConfiguration,
}

/// What a failed install of the host program adds to its error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallFailure {
    pub code: HostInstallErrorCode,
    pub step: HostInstallStep,
    pub exit_code: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{}", .error.message)]
pub struct HostError {
    /// The name, the message, the code and the cause.
    pub error: Box<RemoteError>,
    pub kind: ErrorKind,
    pub install: Option<InstallFailure>,
    /// `noteLiveRefusal`: for a start a host refused, what became of the terminal it was refused for.
    pub live_refusal: Option<Box<LiveRefusalSettlement>>,
    /// `error.syscall`: the file call that failed.
    pub syscall: Option<String>,
}

pub type Result<T> = std::result::Result<T, HostError>;

impl HostError {
    /// `new Error(message)`
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        RemoteError::new(message).into()
    }

    /// A subclass of `Error`.
    #[must_use]
    pub fn named(name: &str, message: impl Into<String>) -> Self {
        RemoteError::named(name, message).into()
    }

    /// `new Error(message, { cause })`
    #[must_use]
    pub fn with_cause(mut self, cause: Self) -> Self {
        self.error.cause = Some(cause.error);
        self
    }

    /// `new RefusalError(message)`
    #[must_use]
    pub fn refusal(message: impl Into<String>) -> Self {
        Self::refusal_named(RefusalError::NAME, message)
    }

    /// A subclass of `RefusalError`.
    #[must_use]
    pub fn refusal_named(name: &str, message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Refusal,
            ..RemoteError::named(name, message).into()
        }
    }

    /// `new UserConfigurationError(message)`
    #[must_use]
    pub fn user_configuration(message: impl Into<String>) -> Self {
        Self::user_configuration_named(UserConfigurationError::NAME, message)
    }

    /// A subclass of `UserConfigurationError`.
    #[must_use]
    pub fn user_configuration_named(name: &str, message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::UserConfiguration,
            ..RemoteError::named(name, message).into()
        }
    }

    /// A failed look at this computer's disk, in Node's words.
    #[must_use]
    pub fn file(error: &io::Error, call: &str, path: &str) -> Self {
        Self::of_call(call, file_error(error, call, Some(path)))
    }

    /// A failed `rename`, in Node's words.
    #[must_use]
    pub fn rename(error: &io::Error, from: &str, to: &str) -> Self {
        Self::of_call("rename", two_file_error(error, "rename", from, to))
    }

    fn of_call(call: &str, error: RemoteError) -> Self {
        Self {
            syscall: Some(call.to_owned()),
            ..error.into()
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.error.name
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.error.message
    }

    /// `error.code`
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        self.error.code.as_deref()
    }

    #[must_use]
    pub fn is_refusal(&self) -> bool {
        self.kind == ErrorKind::Refusal
    }
}

impl From<RemoteError> for HostError {
    fn from(error: RemoteError) -> Self {
        Self {
            error: Box::new(error),
            kind: ErrorKind::Plain,
            install: None,
            live_refusal: None,
            syscall: None,
        }
    }
}

impl From<HostUnreachableError> for HostError {
    fn from(error: HostUnreachableError) -> Self {
        let mut unreachable = RemoteError::named(HOST_UNREACHABLE_ERROR_NAME, error.message);
        unreachable.cause = error.cause.map(Box::new);
        unreachable.into()
    }
}

impl From<InstallHostError> for HostError {
    fn from(error: InstallHostError) -> Self {
        match error {
            InstallHostError::Refused(refused) => Self {
                install: Some(InstallFailure {
                    code: refused.code,
                    step: refused.step,
                    exit_code: refused.exit_code,
                }),
                ..RemoteError::named(HostInstallError::NAME, refused.message)
                    .with_code(refused.code.as_str())
                    .into()
            },
            InstallHostError::Other(error) => error.into(),
        }
    }
}
