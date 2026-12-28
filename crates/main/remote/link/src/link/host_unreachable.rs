//! The error of an action that needs a host nobody can reach now.

use crate::error::RemoteError;

pub const HOST_NOT_CONNECTED_SENTENCE: &str = "This host is not connected.";
pub const HOST_UNREACHABLE_ERROR_NAME: &str = "HostUnreachableError";

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct HostUnreachableError {
    pub host_id: String,
    pub message: String,
    #[source]
    pub cause: Option<RemoteError>,
}

impl HostUnreachableError {
    #[must_use]
    pub fn new(
        host_id: impl Into<String>,
        message: impl Into<String>,
        cause: Option<RemoteError>,
    ) -> Self {
        Self {
            host_id: host_id.into(),
            message: message.into(),
            cause,
        }
    }
}

/// The error as another process sees it, which is told by its name. The host's id stays here.
impl From<HostUnreachableError> for RemoteError {
    fn from(error: HostUnreachableError) -> Self {
        let mut remote = Self::named(HOST_UNREACHABLE_ERROR_NAME, error.message);
        remote.cause = error.cause.map(Box::new);
        remote
    }
}
