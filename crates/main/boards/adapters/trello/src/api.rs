//! Trello's addresses, and what it takes to sign a request: `constants.ts`.

use std::sync::LazyLock;

use kangentic_shared_types::{DOCS_BASE_URL, Secret};
use regex::Regex;
use url::{Url, form_urlencoded};

use crate::error::BoardError;
use crate::js::{encode_uri_component, pattern};

pub(super) const API_BASE: &str = "https://api.trello.com/1";
/// The app's own key. Trello has every program publish its key, and only a token is a secret.
pub(super) const API_KEY: &str = "97e54a62dab01a06d65eb2c8c63d7af7";
pub(super) const CARD_FIELDS: &str =
    "name,desc,closed,idList,idShort,shortUrl,labels,due,dueComplete,start,dateLastActivity";
pub(super) const CARD_PAGE_LIMIT: usize = 1000;

/// `buildTrelloReturnUrl`
fn return_url(state: &str) -> Result<String, BoardError> {
    Url::parse_with_params(
        &format!("{DOCS_BASE_URL}/oauth/trello/return"),
        [("state", state)],
    )
    .map(String::from)
    .map_err(|error| BoardError::Other(error.to_string()))
}

/// `buildAuthorizeUrl`. With a state Trello sends the browser on to the app's website, and without one it
/// shows the token for the user to copy.
pub(super) fn authorize_url(
    api_key: &str,
    return_state: Option<&str>,
) -> Result<String, BoardError> {
    let mut parameters = form_urlencoded::Serializer::new(String::new());
    parameters.extend_pairs([
        ("key", api_key),
        ("name", "Kangentic"),
        ("scope", "read"),
        ("expiration", "never"),
        ("response_type", "token"),
    ]);
    if let Some(state) = return_state {
        parameters.append_pair("return_url", &return_url(state)?);
        parameters.append_pair("callback_method", "fragment");
    }
    Ok(format!(
        "https://trello.com/1/authorize?{}",
        parameters.finish()
    ))
}

/// `trelloAuthorizationHeader`
pub(super) fn authorization(api_key: &Secret, token: &Secret) -> String {
    let [api_key, token] = [api_key, token].map(|part| encode_uri_component(&part.0));
    format!("OAuth oauth_consumer_key=\"{api_key}\", oauth_token=\"{token}\"")
}

/// `isTrelloAuthedDownloadUrl`: whether this is a file on Trello itself, the only place that gets the
/// sign-in.
pub(super) fn is_authed_download_url(url: &str) -> bool {
    static PATH: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^(?i-u)/1/cards/[0-9a-f]+/attachments/[0-9a-f]+/download/"));
    Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url.port().is_none()
            && matches!(url.host_str(), Some("trello.com" | "api.trello.com"))
            && PATH.is_match(url.path())
    })
}
