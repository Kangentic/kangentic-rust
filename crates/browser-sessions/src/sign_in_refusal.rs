//! A sign-in provider that turned the pane away, as Google does with browsers inside an app.

use serde::Serialize;
use url::Url;

struct Signature {
    provider: &'static str,
    host: &'static str,
    path_includes: &'static str,
}

const REFUSALS: [Signature; 1] = [Signature {
    provider: "Google",
    host: "accounts.google.com",
    path_includes: "/signin/oauth/error",
}];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedSignInRefusal {
    pub provider: &'static str,
    /// Where the sign-in began, for the user to open in a browser of their own.
    pub sign_in_url: String,
}

/// Reads the address only. The reason stands in the page, so this means "the provider reported an error".
#[must_use]
pub fn detect_embedded_sign_in_refusal(
    navigated_url: &str,
    sign_in_url: &str,
) -> Option<EmbeddedSignInRefusal> {
    let url = Url::parse(navigated_url).ok()?;
    // The original compares the host with its port, so another port is another host.
    if url.port().is_some() {
        return None;
    }
    let host = url.host_str()?.to_lowercase();
    let path = url.path().to_lowercase();
    REFUSALS
        .iter()
        .find(|refusal| host == refusal.host && path.contains(refusal.path_includes))
        .map(|refusal| EmbeddedSignInRefusal {
            provider: refusal.provider,
            sign_in_url: sign_in_url.to_owned(),
        })
}
