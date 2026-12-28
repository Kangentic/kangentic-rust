//! `remote-url-path.ts`: takes the address of a git remote apart, and points it at another repository.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

static URL_FORM: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^([a-z][a-z0-9+.-]*:\/\/[^/\s]+\/)(\S+)$", "i"));
static SCP_FORM: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^((?:[^@\s/]+@)?[^/:@\s\\]{2,}:)(?![/\\])(\S+)$", ""));

/// `RemoteUrlParts`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteUrlParts {
    /// Everything in front of the path, with the `/` or `:` that ends it.
    pub prefix: String,
    /// The parts of the path.
    pub segments: Vec<String>,
    /// Whether the path ended in `.git`.
    pub git_suffix: bool,
}

/// `stripGitSuffix`
pub(crate) fn without_git_suffix(path: &str) -> &str {
    path.len()
        .checked_sub(4)
        .filter(|start| {
            path.get(*start..)
                .is_some_and(|end| end.eq_ignore_ascii_case(".git"))
        })
        .map_or(path, |end| &path[..end])
}

/// `splitRemoteUrl(url)`
#[must_use]
pub fn split_remote_url(url: &str) -> Option<RemoteUrlParts> {
    let trimmed = js::trim(url).trim_end_matches('/');
    let found = URL_FORM
        .captures(trimmed)
        .or_else(|| SCP_FORM.captures(trimmed))?;
    let (prefix, path) = (found.get(1)?.as_str(), found.get(2)?.as_str());
    let without_suffix = without_git_suffix(path);
    let segments: Vec<String> = without_suffix
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect();
    (!segments.is_empty()).then(|| RemoteUrlParts {
        prefix: prefix.to_owned(),
        segments,
        git_suffix: without_suffix.len() < path.len(),
    })
}

/// `joinRemoteUrl(parts)`
#[must_use]
pub fn join_remote_url(parts: &RemoteUrlParts) -> String {
    let suffix = if parts.git_suffix { ".git" } else { "" };
    format!("{}{}{suffix}", parts.prefix, parts.segments.join("/"))
}

/// `remoteUrlWithSegments`: the address with its last `replaced` parts swapped for others.
#[must_use]
pub fn remote_url_with_segments<Segment: AsRef<str>>(
    origin_url: &str,
    replaced: usize,
    replacement: &[Segment],
) -> Option<String> {
    let mut parts = split_remote_url(origin_url)?;
    let kept = parts.segments.len().checked_sub(replaced)?;
    let replacement: Vec<&str> = replacement.iter().map(AsRef::as_ref).collect();
    let is_unusable = |segment: &&str| {
        matches!(*segment, "" | "." | "..")
            || segment.contains(|character: char| {
                js::is_space(character) || matches!(character, '\\' | ':')
            })
    };
    if replacement.iter().any(is_unusable) {
        return None;
    }
    parts.segments.truncate(kept);
    parts
        .segments
        .extend(replacement.into_iter().map(str::to_owned));
    Some(join_remote_url(&parts))
}

/// `remoteUrlWithRepository`: the same, with a repository named `owner/name`.
#[must_use]
pub fn remote_url_with_repository(
    origin_url: &str,
    replaced: usize,
    repository: &str,
) -> Option<String> {
    remote_url_with_segments(
        origin_url,
        replaced,
        &repository.split('/').collect::<Vec<_>>(),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn splits_like_the_original() {
        for case in kangentic_port_fixtures::load(CRATE, "split-remote-url") {
            let parts = split_remote_url(&case.argument::<String>(0));
            case.assert_returns(&parts.map(|parts| {
                json!({ "prefix": parts.prefix, "segments": parts.segments, "gitSuffix": parts.git_suffix })
            }));
        }
    }

    #[test]
    fn replaces_like_the_original() {
        for case in kangentic_port_fixtures::load(CRATE, "remote-url-with-segments") {
            case.assert_returns(&remote_url_with_segments(
                &case.argument::<String>(0),
                case.argument(1),
                &case.argument::<Vec<String>>(2),
            ));
        }
        for case in kangentic_port_fixtures::load(CRATE, "remote-url-with-repository") {
            case.assert_returns(&remote_url_with_repository(
                &case.argument::<String>(0),
                case.argument(1),
                &case.argument::<String>(2),
            ));
        }
    }
}
