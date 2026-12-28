//! What a look at an agent's server says, in the app's language.

use kangentic_i18n::t;
use kangentic_shared_types::{Is, RemoteServerStatus};

const fn not_reachable(reason: String) -> RemoteServerStatus {
    RemoteServerStatus::NotReachable {
        reachable: Is,
        reason,
    }
}

#[must_use]
pub fn no_server_url_status() -> RemoteServerStatus {
    not_reachable(t!("No server URL configured"))
}

#[must_use]
pub fn wrong_username_or_password_status() -> RemoteServerStatus {
    not_reachable(t!(
        "Authentication failed - check the username and password"
    ))
}

#[must_use]
pub fn wrong_password_status() -> RemoteServerStatus {
    not_reachable(t!("Authentication failed - check the password"))
}

#[must_use]
pub fn password_required_status() -> RemoteServerStatus {
    not_reachable(t!("The server requires a password"))
}

#[must_use]
pub fn server_http_error_status(http_status: u16) -> RemoteServerStatus {
    not_reachable(t!(
        "Server responded with HTTP {status}",
        status = http_status.to_string()
    ))
}

#[must_use]
pub fn unhealthy_server_status() -> RemoteServerStatus {
    not_reachable(t!("Server reported unhealthy"))
}

/// The error's own words, or a general line for a failure that has none.
#[must_use]
pub fn probe_failure_status(error_message: Option<&str>) -> RemoteServerStatus {
    not_reachable(error_message.map_or_else(|| t!("Unknown error"), str::to_owned))
}
