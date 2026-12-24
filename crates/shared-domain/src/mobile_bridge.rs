//! The relay a paired phone reaches the computer through.
//!
//! A phone's permission levels are in the phone link's own crate, which `mobile-permission-levels.ts` of the
//! original only exports again.

use kangentic_i18n::{Text, text};
use kangentic_shared_types::{AppConfigMobileBridge, AppConfigMobileBridgeRelayMode, OrUnknown};
use url::Url;

use crate::js;

pub const KANGENTIC_HOSTED_RELAY_URL: &str = "wss://relay.kangentic.com";
/// A relay on the same computer, for a development build.
pub const LOCAL_DEV_RELAY_URL: &str = "ws://127.0.0.1:8080";

/// What the phone link's own crate knows about a relay's address, which its messages carry.
#[derive(Debug, Clone, Copy)]
pub struct RelayAddressRules {
    /// The most bytes one can have: `MAX_RELAY_ADDRESS_LENGTH`.
    pub max_length: usize,
    /// Whether a phone will use it: `isSecureRelayAddress`.
    pub is_secure: fn(&str) -> bool,
}

/// The address to use, or why it cannot be one.
///
/// # Errors
///
/// A sentence for the user about what is wrong with the address.
pub fn validate_relay_url(raw: &str, rules: RelayAddressRules) -> Result<String, Text> {
    let too_long = || {
        text!(
            "Relay address is too long (max {maxBytes} bytes).",
            maxBytes = rules.max_length as f64
        )
    };
    if raw.contains('\\') {
        return Err(text!("Relay address cannot contain a backslash."));
    }
    if raw.len() > rules.max_length {
        return Err(too_long());
    }
    let url = Url::parse(js::trim(raw))
        .map_err(|_| text!("Enter a full relay URL, e.g. wss://relay.example.com."))?;
    if url.fragment().is_some_and(|fragment| !fragment.is_empty()) {
        return Err(text!(
            "Relay address cannot include a #fragment; the pairing slot is carried in the query string."
        ));
    }
    if !url.username().is_empty() || url.password().is_some_and(|password| !password.is_empty()) {
        return Err(text!("Relay address cannot include a username or password."));
    }
    let normalized = String::from(url);
    if normalized.len() > rules.max_length {
        return Err(too_long());
    }
    if !(rules.is_secure)(&normalized) {
        return Err(text!(
            "Your phone will refuse to pair with a relay that is not using TLS. Use wss://, or ws:// only for localhost, 127.0.0.1, or [::1]."
        ));
    }
    Ok(normalized)
}

/// Which relay the settings name. Settings from before the choice existed name one by its address alone.
#[must_use]
pub fn infer_relay_mode(bridge: Option<&AppConfigMobileBridge>) -> OrUnknown<AppConfigMobileBridgeRelayMode> {
    let saved = bridge
        .and_then(|bridge| bridge.relay_mode.as_ref())
        .filter(|mode| !mode.as_str().is_empty());
    if let Some(mode) = saved {
        return mode.clone();
    }
    let has_address = bridge
        .and_then(|bridge| bridge.relay_url.as_deref())
        .is_some_and(|url| !url.is_empty());
    OrUnknown::Known(if has_address {
        AppConfigMobileBridgeRelayMode::Custom
    } else {
        AppConfigMobileBridgeRelayMode::Hosted
    })
}

/// Which relay to use. Only a development build has the local one.
#[must_use]
pub fn resolve_relay_mode(
    bridge: Option<&AppConfigMobileBridge>,
    is_dev_build: bool,
) -> OrUnknown<AppConfigMobileBridgeRelayMode> {
    let saved = infer_relay_mode(bridge);
    if saved == AppConfigMobileBridgeRelayMode::Local && !is_dev_build {
        OrUnknown::Known(AppConfigMobileBridgeRelayMode::Hosted)
    } else {
        saved
    }
}

/// The relay's address. The hosted one for a mode this version does not know, or an address that is no good.
#[must_use]
pub fn resolve_relay_url(
    bridge: Option<&AppConfigMobileBridge>,
    is_dev_build: bool,
    rules: RelayAddressRules,
) -> String {
    match resolve_relay_mode(bridge, is_dev_build).known() {
        Some(AppConfigMobileBridgeRelayMode::Local) => LOCAL_DEV_RELAY_URL.to_owned(),
        Some(AppConfigMobileBridgeRelayMode::Custom) => {
            let saved = bridge
                .and_then(|bridge| bridge.relay_url.as_deref())
                .unwrap_or_default();
            validate_relay_url(saved, rules).unwrap_or_else(|_| KANGENTIC_HOSTED_RELAY_URL.to_owned())
        }
        Some(AppConfigMobileBridgeRelayMode::Hosted) | None => KANGENTIC_HOSTED_RELAY_URL.to_owned(),
    }
}

/// Where the relay says whether it is up. `None` for a text that is no address, where the original throws.
#[must_use]
pub fn relay_health_url(relay_url: &str) -> Option<String> {
    let mut url = Url::parse(relay_url).ok()?;
    let scheme = if url.scheme() == "wss" { "https" } else { "http" };
    // Refused for an address that is not a web one, which keeps its scheme in the original too.
    let _ = url.set_scheme(scheme);
    if !url.cannot_be_a_base() {
        url.set_path("/healthz");
    }
    url.set_fragment(None);
    Some(url.into())
}
