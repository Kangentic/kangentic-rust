//! Which addresses an agent may open, and one navigation with its time limit.

use std::net::Ipv6Addr;
use std::sync::Arc;
use std::time::Duration;

use kangentic_browser_cdp::CommandError;
use url::Url;

use crate::cookies::loopback::{ipv4_parts, is_loopback_host, without_brackets};
use crate::drive::pane_driver::{BodyError, DriveRefusal, SETTINGS_HINT};
use crate::registry::guests::Guest;
use kangentic_shared_domain::browser::ResolvedBrowserAutomationConfig;

/// How long a page has to load, also one that starts again after a crash.
pub const NAVIGATE_TIMEOUT: Duration = Duration::from_secs(20);

/// The page was asked whether it may be left, and the answer was no.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "The page stayed open because its beforeunload dialog was dismissed, so {url} did not load. Call \
     kangentic_browser_handle_dialog with accept true, then navigate again."
)]
pub struct NavigationRefusedByPageError {
    pub url: String,
}

/// Loads an address in the page.
///
/// # Errors
/// With the page's own error, when it takes over 20 seconds, or when the page asked to stay.
pub async fn navigate_guest(guest: &Arc<Guest>, url: &str) -> Result<(), BodyError> {
    let started_at = guest.now();
    let may_leave = guest
        .driver
        .dialog_response()
        .is_some_and(|response| response.accept);
    // The browser asks the app too, beside the dialog the driver answers.
    let _allowed = may_leave.then(|| guest.page.allow_unload());
    let loaded = tokio::time::timeout(NAVIGATE_TIMEOUT, guest.page.load(url)).await;
    let failure = match loaded {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(error)) => error,
        Err(_) => CommandError::new(format!(
            "Navigation to {url} did not complete within {}s. The dev server may be starting, unreachable, or hung.",
            NAVIGATE_TIMEOUT.as_secs()
        )),
    };
    if guest.driver.dismissed_beforeunload_since(started_at) {
        return Err(NavigationRefusedByPageError {
            url: url.to_owned(),
        }
        .into());
    }
    Err(BodyError::Driver(failure.into()))
}

/// The address as the browser writes it.
///
/// # Errors
/// When it is no web page, or the settings keep agents on this computer and its network.
pub fn validate_navigation_url(
    raw: &str,
    config: &ResolvedBrowserAutomationConfig,
) -> Result<String, DriveRefusal> {
    let Ok(parsed) = Url::parse(raw) else {
        return Err(DriveRefusal::new(
            "invalid-url",
            format!("Not a valid URL: {raw}."),
        ));
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(DriveRefusal::new(
            "invalid-url",
            format!("Only http(s) URLs are allowed (got {}:).", parsed.scheme()),
        ));
    }
    let host = parsed.host_str().unwrap_or_default();
    if config.restrict_navigation_to_localhost && !is_loopback_or_private_host(host) {
        return Err(DriveRefusal::new(
            "navigation-host-blocked",
            format!(
                "Navigation is restricted to localhost / private hosts; \"{host}\" is blocked. Turn off \"Restrict \
                 navigation to localhost\" in {SETTINGS_HINT} to allow public origins."
            ),
        ));
    }
    Ok(parsed.into())
}

fn is_loopback_or_private_host(hostname: &str) -> bool {
    let host = without_brackets(hostname).to_lowercase();
    if is_loopback_host(hostname) || host == "0.0.0.0" {
        return true;
    }
    if host.ends_with(".local") {
        return true;
    }
    if let Some(parts) = ipv4_parts(&host) {
        return matches!(
            parts,
            [10, ..] | [192, 168, ..] | [172, 16..=31, ..] | [169, 254, ..]
        );
    }
    if let Ok(address) = host.parse::<Ipv6Addr>() {
        return address.is_unique_local();
    }
    // A name with no dot is one of the local network.
    !host.contains('.')
}
