//! Where a link in a repository's markdown file goes: a web page, a heading, or another file.

use kangentic_shared_domain::browser::EXTERNAL_OPEN_SCHEMES;
use kangentic_shared_domain::js::{decode_uri_component, trim};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum MarkdownHrefTarget {
    External {
        url: String,
    },
    /// A heading of the same file.
    Anchor {
        anchor: String,
    },
    /// A path from the repository's root.
    File {
        path: String,
        anchor: Option<String>,
    },
    None,
}

/// `https:` of `https://a.example`, as written.
fn scheme_of(href: &str) -> Option<&str> {
    let colon = href.find(':')?;
    let is_scheme = href.starts_with(|first: char| first.is_ascii_alphabetic())
        && href[..colon]
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte));
    is_scheme.then(|| &href[..=colon])
}

/// Decoded, or as it is when it cannot be.
fn decode_part(part: &str) -> String {
    decode_uri_component(part).unwrap_or_else(|| part.to_owned())
}

/// `None` for a path that leaves the repository.
fn resolve_path(path: &str, base_file_path: &str) -> Option<String> {
    let path = decode_part(path).replace('\\', "/");
    let mut segments: Vec<&str> = if path.starts_with('/') {
        Vec::new()
    } else {
        let folder = base_file_path
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder);
        folder
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect()
    };
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            _ => segments.push(segment),
        }
    }
    Some(segments.join("/"))
}

/// The path without its query, and the fragment when it is not empty.
fn split_href(href: &str) -> (&str, Option<String>) {
    let (address, fragment) = href
        .split_once('#')
        .map_or((href, None), |(address, fragment)| {
            (address, Some(fragment))
        });
    let path = address.split_once('?').map_or(address, |(path, _)| path);
    let fragment = fragment.filter(|fragment| !fragment.is_empty());
    (path, fragment.map(decode_part))
}

#[must_use]
pub fn resolve_markdown_href(href: Option<&str>, base_file_path: &str) -> MarkdownHrefTarget {
    let href = trim(href.unwrap_or_default());
    if href.is_empty() {
        return MarkdownHrefTarget::None;
    }
    if href.starts_with("//") {
        return MarkdownHrefTarget::External {
            url: format!("https:{href}"),
        };
    }
    if let Some(scheme) = scheme_of(href) {
        let is_allowed = EXTERNAL_OPEN_SCHEMES
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(scheme));
        return if is_allowed {
            MarkdownHrefTarget::External {
                url: href.to_owned(),
            }
        } else {
            MarkdownHrefTarget::None
        };
    }
    let (path, anchor) = split_href(href);
    if path.is_empty() {
        return match anchor {
            Some(anchor) => MarkdownHrefTarget::Anchor { anchor },
            None => MarkdownHrefTarget::File {
                path: base_file_path.to_owned(),
                anchor: None,
            },
        };
    }
    match resolve_path(path, base_file_path) {
        Some(path) if !path.is_empty() => MarkdownHrefTarget::File { path, anchor },
        _ => MarkdownHrefTarget::None,
    }
}

/// The file an image in a markdown file shows, from the repository's root. `None` for one on the web.
#[must_use]
pub fn resolve_repo_asset_path(source: Option<&str>, base_file_path: &str) -> Option<String> {
    let source = trim(source.unwrap_or_default());
    if source.starts_with("//") || scheme_of(source).is_some() {
        return None;
    }
    let (path, _) = split_href(source);
    if path.is_empty() {
        return None;
    }
    resolve_path(path, base_file_path).filter(|path| !path.is_empty())
}

/// The ids a link to `anchor` can mean, best first. A document's own ids carry the sanitizer's prefix.
#[must_use]
pub fn anchor_element_ids(anchor: &str) -> Vec<String> {
    let mut ids = vec![format!("user-content-{anchor}"), anchor.to_owned()];
    let lowered = anchor.to_lowercase();
    if lowered != anchor {
        ids.push(format!("user-content-{lowered}"));
        ids.push(lowered);
    }
    ids
}
