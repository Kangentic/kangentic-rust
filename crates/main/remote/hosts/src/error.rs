//! The error of this crate: what a JavaScript `Error` carries here, because callers tell these errors apart
//! by name and code, and people read the message.

use std::io;

use kangentic_config::disk::errno_name;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::host_installer::{
    HostArch, HostInstallError, HostInstallErrorCode, HostInstallStep, InstallHostError,
};
use kangentic_remote_link::link::host_unreachable::{
    HOST_UNREACHABLE_ERROR_NAME, HostUnreachableError,
};
use kangentic_remote_link::node_error::{file_error, text_of};
use kangentic_shared_domain::file_call::system_error;

use crate::files::host_assets::HostProgramProblem;

pub const HOST_PROGRAM_MISSING_ERROR_NAME: &str = "HostProgramMissingError";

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
    /// The kind of CPU of a host for which no archive was there, when it is one the app has a program for.
    pub host_arch: Option<HostArch>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{}", .error.message)]
pub struct HostError {
    /// The name, the message, the code and the cause.
    pub error: Box<RemoteError>,
    pub kind: ErrorKind,
    pub install: Option<InstallFailure>,
    /// What the look at this app's host program found wrong, when it is the program that is missing.
    pub program_problem: Option<HostProgramProblem>,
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

    /// `new HostProgramMissingError(problem)`
    #[must_use]
    pub fn program_missing(problem: Option<HostProgramProblem>) -> Self {
        Self {
            program_problem: problem,
            ..Self::named(
                HOST_PROGRAM_MISSING_ERROR_NAME,
                "This build of Kangentic does not include the program to install on a host. A development build makes it with npm run build:host.",
            )
        }
    }

    /// A failed look at this computer's disk, in Node's words.
    #[must_use]
    pub fn file(error: &io::Error, call: &str, path: &str) -> Self {
        Self::of_call(error, call, &format!("{call} '{path}'"))
    }

    /// A failed call on a file that is open already, for which Node names no path. A folder that is read as a
    /// file fails here too, because Node can open it.
    #[must_use]
    pub fn open_file(error: &io::Error, call: &str) -> Self {
        Self::of_call(error, call, call)
    }

    /// A failed `rename`, in Node's words.
    #[must_use]
    pub fn rename(error: &io::Error, from: &str, to: &str) -> Self {
        Self::of_call(error, "rename", &format!("rename '{from}' -> '{to}'"))
    }

    fn of_call(error: &io::Error, call: &str, what: &str) -> Self {
        // Windows has more numbers than Rust has kinds, and a refused call is EPERM to Node there.
        let error = if cfg!(windows) && system_error(error).raw_os_error().is_some() {
            let code = errno_name(error);
            let words = text_of(code).unwrap_or("unknown error");
            RemoteError::new(format!("{code}: {words}, {what}")).with_code(code)
        } else {
            file_error(error, what, None)
        };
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
            program_problem: None,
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
                    host_arch: refused.host_arch,
                }),
                ..RemoteError::named(HostInstallError::NAME, refused.message)
                    .with_code(refused.code.as_str())
                    .into()
            },
            InstallHostError::Other(error) => error.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By these the app tells a damaged upload from a host it cannot use, and it shows the host's own words.
    #[test]
    fn a_refused_install_keeps_where_and_why_it_failed() {
        let refused = HostInstallError {
            code: HostInstallErrorCode::Checksum,
            message: "The upload is damaged".to_owned(),
            step: HostInstallStep::Install,
            exit_code: Some(65),
            host_arch: Some(HostArch::Arm64),
        };
        let error = HostError::from(InstallHostError::Refused(refused));
        assert_eq!(
            (error.name(), error.message(), error.code()),
            (
                "HostInstallError",
                "The upload is damaged",
                Some("checksum")
            )
        );
        let failure = InstallFailure {
            code: HostInstallErrorCode::Checksum,
            step: HostInstallStep::Install,
            exit_code: Some(65),
            host_arch: Some(HostArch::Arm64),
        };
        assert_eq!(error.install, Some(failure));

        let not_started = RemoteError::new("spawn ssh ENOENT").with_code("ENOENT");
        let error = HostError::from(InstallHostError::Other(not_started.clone()));
        assert_eq!((*error.error, error.install), (not_started, None));
    }

    /// What Node 24 says for the same refusals.
    #[test]
    fn a_refusal_of_the_system_has_nodes_code() {
        let cases = if cfg!(windows) {
            [
                (5, "EPERM: operation not permitted"),
                (32, "EBUSY: resource busy or locked"),
                (59, "UNKNOWN: unknown error"),
            ]
        } else {
            [
                (1, "EPERM: operation not permitted"),
                (13, "EACCES: permission denied"),
                (16, "EBUSY: resource busy or locked"),
            ]
        };
        for (number, words) in cases {
            let refused = io::Error::from_raw_os_error(number);
            let error = HostError::file(&refused, "open", "a");
            assert_eq!(error.message(), format!("{words}, open 'a'"));
            assert_eq!(error.code(), words.split(':').next());
            let error = HostError::rename(&refused, "a", "b");
            assert_eq!(error.message(), format!("{words}, rename 'a' -> 'b'"));
            assert_eq!(error.syscall.as_deref(), Some("rename"));
            let error = HostError::open_file(&refused, "write");
            assert_eq!(error.message(), format!("{words}, write"));
            // The disk words its errors, and the number stays the one of the system.
            let worded = kangentic_shared_domain::file_call::with_text(refused, "w".to_owned());
            let error = HostError::file(&worded, "open", "a");
            assert_eq!(error.message(), format!("{words}, open 'a'"));
        }
    }
}
