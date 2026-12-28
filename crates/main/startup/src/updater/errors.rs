//! What an error of the update engine means. The engine says most of it in the error's text alone.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};

macro_rules! pattern {
    ($name:ident, $source:expr) => {
        pattern!($name, $source, "");
    };
    ($name:ident, $source:expr, $flags:expr) => {
        static $name: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new($source, $flags));
    };
}

pattern!(URL_QUERY, r#"(\bhttps?:\/\/[^\s"'?#]*)[?#][^\s"']*"#, "i");
pattern!(TRANSIENT_HTTP_CODE, r"^HTTP_ERROR_(5\d\d|408|429|618)$");
pattern!(CHROMIUM_NETWORK, "net::ERR_");
pattern!(
    ABORTED_BY_SERVER,
    "Request has been aborted by the server",
    "i"
);
pattern!(CANNOT_PIPE, r#"Cannot pipe ".*":"#, "i");
pattern!(
    TRANSIENT_DOWNLOAD_STATUS,
    r#"Cannot download ".*", status (5\d\d|408|429|618):"#
);
pattern!(
    FEED_WRAPPER,
    "Cannot parse releases feed|Unable to find latest version on GitHub"
);
pattern!(
    TRANSIENT_CAUSE,
    r"HttpError: (408|429|50\d)\b|\b(ECONNRESET|ETIMEDOUT|ENOTFOUND|EAI_AGAIN|ENETUNREACH|ECONNREFUSED)\b"
);
pattern!(
    ELEVATION_DENIED,
    r"\bCommand (?:pkexec|gksudo|kdesudo|beesu|sudo) exited with code 12[67]\b"
);
pattern!(AUTHORIZATION_DENIED, r"\bOSStatus error -60005(?!\d)");
pattern!(AUTHORIZATION_CANCELED, r"\bOSStatus error -60006(?!\d)");
pattern!(SHIPIT_STAGING_FOLDER, r"\bupdate\.[A-Za-z0-9]+(?=\/)");
pattern!(
    SUDO_FALLBACK_FAILURE,
    r"\bCommand sudo exited with code 1\b"
);
pattern!(PRERELEASE_VERSION, r"^\d+\.\d+\.\d+-");

fn message(error: &Caught) -> &str {
    &error.error().message
}

fn code(error: &Caught) -> Option<&str> {
    match &error.error().code {
        Some(ErrorCode::Text(code)) => Some(code),
        _ => None,
    }
}

/// `stripUrlQueries(text)`. The query of a download's address holds its signature.
#[must_use]
pub fn strip_url_queries(text: &str) -> String {
    URL_QUERY.replace_all_with(text, |found| {
        found
            .get(1)
            .map_or_else(String::new, |url| url.as_str().to_owned())
    })
}

/// One line the engine logs, as the app's log has it (`updaterLogger`).
#[must_use]
pub fn engine_log_line(message: &str) -> String {
    format!("[electron-updater] {}", strip_url_queries(message))
}

/// The same error with another text and stack. It is another error, so nobody has reported it yet.
fn copy_of(error: &Caught, message: String, stack: Option<String>) -> Caught {
    let error = error.error();
    let copy = CaughtError {
        name: error.name.clone(),
        message,
        code: error.code.clone(),
        stack,
        ..CaughtError::default()
    };
    Caught::new(
        Facts {
            error: copy,
            ..Facts::default()
        },
        None,
    )
}

/// `withoutUrlQueries(error)`: the error itself when it has none.
#[must_use]
pub fn without_url_queries(error: &Caught) -> Caught {
    let text = strip_url_queries(message(error));
    let stack = error.error().stack.as_deref().map(strip_url_queries);
    if text == message(error) && stack == error.error().stack {
        return error.clone();
    }
    copy_of(error, text, stack)
}

/// `isTransientUpdaterError(error)`: the network failed, and the next check may do.
#[must_use]
pub fn is_transient_updater_error(error: &Caught) -> bool {
    let is_transient_code = |code: &str| {
        matches!(
            code,
            "ECONNRESET" | "ETIMEDOUT" | "EAI_AGAIN" | "ENOTFOUND" | "ENETUNREACH" | "EPIPE"
        ) || TRANSIENT_HTTP_CODE.is_match(code)
    };
    code(error).is_some_and(is_transient_code)
        || [
            &CHROMIUM_NETWORK,
            &ABORTED_BY_SERVER,
            &CANNOT_PIPE,
            &TRANSIENT_DOWNLOAD_STATUS,
        ]
        .iter()
        .any(|pattern| pattern.is_match(message(error)))
}

/// `hasTransientNetworkCause(error)`: the engine calls it a broken feed, and its text says the network failed.
#[must_use]
pub fn has_transient_network_cause(error: &Caught) -> bool {
    let is_wrapper_code = matches!(
        code(error),
        Some("ERR_UPDATER_INVALID_RELEASE_FEED" | "ERR_UPDATER_LATEST_VERSION_NOT_FOUND")
    );
    (is_wrapper_code || FEED_WRAPPER.is_match(message(error)))
        && TRANSIENT_CAUSE.is_match(message(error))
}

/// `isElevationDeniedError(error)`: the user closed the password prompt of Linux.
#[must_use]
pub fn is_elevation_denied_error(error: &Caught) -> bool {
    ELEVATION_DENIED.is_match(message(error))
}

/// `isAuthorizationRefusedError(error)`: macOS did not get an administrator's password.
#[must_use]
pub fn is_authorization_refused_error(error: &Caught) -> bool {
    AUTHORIZATION_DENIED.is_match(message(error)) || is_authorization_canceled_error(error)
}

/// `isAuthorizationCanceledError(error)`: because the user pressed Cancel.
#[must_use]
pub fn is_authorization_canceled_error(error: &Caught) -> bool {
    AUTHORIZATION_CANCELED.is_match(message(error))
}

/// `isReadOnlyVolumeError(error)`: macOS runs an app that was never moved out of its download from such a place.
#[must_use]
pub fn is_read_only_volume_error(error: &Caught) -> bool {
    message(error).contains("Cannot update while running on a read-only volume")
}

/// `isNoSpaceError(error)`
#[must_use]
pub fn is_no_space_error(error: &Caught) -> bool {
    code(error) == Some("ENOSPC") || message(error).contains("No space left on device")
}

/// `isSignatureRequirementError(error)`: macOS found another signer on the update than on the copy that runs.
#[must_use]
pub fn is_signature_requirement_error(error: &Caught) -> bool {
    message(error).contains("code failed to satisfy specified code requirement")
}

/// What reports of [`is_signature_requirement_error`] are grouped by.
pub const SIGNATURE_REQUIREMENT_FINGERPRINT: [&str; 2] = ["updater", "signature-requirement"];

/// `signatureRequirementReport(error)`, whose fingerprint is [`SIGNATURE_REQUIREMENT_FINGERPRINT`]: without the name
/// of the folder the update was unpacked in, which is another one each time.
#[must_use]
pub fn signature_requirement_report(error: &Caught) -> Caught {
    let scrub = |text: &str| SHIPIT_STAGING_FOLDER.replace_all(text, "update.<staging>");
    let error = without_url_queries(error);
    let stack = error.error().stack.as_deref().map(scrub);
    copy_of(&error, scrub(message(&error)), stack)
}

/// `isPackageManagerMissingError(error)`
#[must_use]
pub fn is_package_manager_missing_error(error: &Caught) -> bool {
    message(error).contains("Neither dpkg nor apt command found")
}

/// `isSudoFallbackFailure(error)`: the system has no program that asks for the password in a window, so the engine
/// tried `sudo`, which can only ask in a terminal.
#[must_use]
pub fn is_sudo_fallback_failure(error: &Caught) -> bool {
    SUDO_FALLBACK_FAILURE.is_match(message(error))
}

/// `isResourceUnavailableError(error)`
#[must_use]
pub fn is_resource_unavailable_error(error: &Caught) -> bool {
    message(error).contains("Resource temporarily unavailable")
}

/// `isPrereleaseWithNoMatchingRelease(error, currentVersion)`: a trial version finds no release of its own kind.
#[must_use]
pub fn is_prerelease_with_no_matching_release(error: &Caught, current_version: &str) -> bool {
    PRERELEASE_VERSION.is_match(current_version)
        && (code(error) == Some("ERR_UPDATER_NO_PUBLISHED_VERSIONS")
            || message(error).contains("No published versions on GitHub"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};

    /// The parts of an error a report has.
    pub(super) fn described(error: &Caught) -> Value {
        let error = error.error();
        json!([error.name, error.message, error.code, error.stack])
    }

    #[test]
    fn tells_errors_apart_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "updater-errors") {
            let error: CaughtError = case.argument(0);
            let error = Caught::new(
                Facts {
                    error,
                    ..Facts::default()
                },
                None,
            );
            let version: String = case.argument(1);
            let without_queries = without_url_queries(&error);
            case.assert_returns(&json!({
                "transient": is_transient_updater_error(&error),
                "transientCause": has_transient_network_cause(&error),
                "elevationDenied": is_elevation_denied_error(&error),
                "authorizationRefused": is_authorization_refused_error(&error),
                "authorizationCanceled": is_authorization_canceled_error(&error),
                "readOnlyVolume": is_read_only_volume_error(&error),
                "noSpace": is_no_space_error(&error),
                "signatureRequirement": is_signature_requirement_error(&error),
                "packageManagerMissing": is_package_manager_missing_error(&error),
                "sudoFallback": is_sudo_fallback_failure(&error),
                "resourceUnavailable": is_resource_unavailable_error(&error),
                "prerelease": is_prerelease_with_no_matching_release(&error, &version),
                "withoutQueries": described(&without_queries),
                "sameError": without_queries.is_same(&error),
                "signatureReport": [described(&signature_requirement_report(&error)), SIGNATURE_REQUIREMENT_FINGERPRINT],
            }));
        }
    }

    #[test]
    fn strips_the_queries_the_original_strips() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "updater-log-line") {
            case.assert_returns(&engine_log_line(&case.argument::<String>(0)));
        }
    }
}
