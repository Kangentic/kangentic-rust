//! Which Jira an address belongs to: `site.ts`.

use std::time::Duration;

use kangentic_boards_github_linear::error::BoardError;
use kangentic_boards_github_linear::outside::{Http, HttpRequest, fetch};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::JiraDeployment;
use url::Url;

use crate::answer::field;
use crate::service::host_of;

/// Where Jira's own part of a path starts, whatever folder it is installed in.
const ROOT_SEGMENTS: [&str; 7] = [
    "/browse/",
    "/secure/",
    "/issues/",
    "/projects/",
    "/plugins/",
    "/rest/",
    "/login.jsp",
];
const DETECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether a text starts with `http://` or `https://`.
pub(super) fn has_scheme(text: &str) -> bool {
    ["http://", "https://"].iter().any(|scheme| {
        text.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    })
}

fn is_cloud(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    host.ends_with(".atlassian.net") || host.ends_with(".jira.com")
}

fn origin(url: &Url) -> String {
    let scheme = if is_cloud(url) { "https" } else { url.scheme() };
    format!("{scheme}://{}", host_of(url))
}

fn root_index(path: &str) -> Option<usize> {
    ROOT_SEGMENTS
        .iter()
        .filter_map(|segment| path.find(segment))
        .min()
}

/// `siteBaseFromUrl`: the address of the Jira a link leads to.
pub(super) fn base_of(url: &Url) -> String {
    let origin = origin(url);
    if is_cloud(url) {
        return origin;
    }
    let folder = &url.path()[..root_index(url.path()).unwrap_or(0)];
    format!("{origin}{}", folder.trim_end_matches('/'))
}

/// `normalizeSiteBase`: the same for what the user typed.
pub(super) fn normalize(input: &str) -> Result<String, BoardError> {
    let input = trim(input);
    if input.is_empty() {
        return Err(BoardError::refusal("Enter your Jira site."));
    }
    let with_scheme = if has_scheme(input) {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url =
        Url::parse(&with_scheme).map_err(|_| BoardError::refusal(format!("Not a Jira site: {input}")))?;
    if is_cloud(&url) {
        return Ok(origin(&url));
    }
    if root_index(url.path()).is_some() {
        return Ok(base_of(&url));
    }
    Ok(format!("{}{}", origin(&url), url.path().trim_end_matches('/')))
}

/// `siteLabel`: the address as the user reads it.
pub(super) fn label(base: &str) -> &str {
    const SCHEME: &str = "https://";
    match base.get(..SCHEME.len()) {
        Some(start) if start.eq_ignore_ascii_case(SCHEME) => &base[SCHEME.len()..],
        _ => base,
    }
}

/// `detectDeployment`: asks the site what it is. When it does not say, its name decides.
pub(super) async fn detect_deployment(http: &dyn Http, base: &str) -> Result<JiraDeployment, BoardError> {
    let url = Url::parse(base).map_err(|_| BoardError::unexpected_shape("Invalid URL"))?;
    let asked = async {
        let request =
            HttpRequest::get(format!("{base}/rest/api/2/serverInfo")).header("accept", "application/json");
        let answer = fetch(http, request, DETECT_TIMEOUT).await.ok()?;
        let info = answer.is_ok().then(|| answer.json().ok())??;
        let kind = field(&info, "deploymentType").ok()?.as_str()?;
        Some(kind == "Cloud")
    };
    Ok(if asked.await.unwrap_or_else(|| is_cloud(&url)) {
        JiraDeployment::Cloud
    } else {
        JiraDeployment::Datacenter
    })
}
