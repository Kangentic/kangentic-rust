//! The label a new source gets from the link or the folder somebody typed.

use kangentic_shared_domain::js;

/// Parts of a tracker's link that name no project.
const GENERIC_SEGMENTS: [&str; 21] = [
    "-",
    "_workitems",
    "_boards",
    "_backlogs",
    "b",
    "backlog",
    "board",
    "boards",
    "browse",
    "issues",
    "items",
    "list",
    "lists",
    "projects",
    "project",
    "software",
    "jira",
    "tasks",
    "team",
    "view",
    "views",
];

/// `example.com`: a link typed without its scheme starts with one.
fn looks_like_host(segment: &str) -> bool {
    let Some((name, ending)) = segment.rsplit_once('.') else {
        return false;
    };
    let is_name = !name.is_empty() && !name.starts_with('.') && !name.contains(js::is_space);
    is_name && ending.len() >= 2 && ending.bytes().all(|byte| byte.is_ascii_alphabetic())
}

/// `https://` and the like at the start.
fn has_scheme(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, _)| {
        let is_scheme_byte = |byte: u8| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte);
        scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme.bytes().all(is_scheme_byte)
    })
}

fn is_drive(segment: &str) -> bool {
    matches!(segment.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
}

fn without_git_ending(segment: &str) -> &str {
    let start = segment.len().saturating_sub(".git".len());
    match segment.get(start..) {
        Some(ending) if ending.eq_ignore_ascii_case(".git") => &segment[..start],
        _ => segment,
    }
}

/// The last part of a link or a path that names something, or nothing.
#[must_use]
pub fn label_from_source_text(text: &str) -> String {
    let without_query = js::trim(text).split(['?', '#']).next().unwrap_or_default();
    let segments: Vec<&str> = without_query
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect();
    let has_scheme = has_scheme(js::trim(without_query));
    let is_link = has_scheme || segments.first().is_some_and(|first| looks_like_host(first));
    let first_path_index = usize::from(is_link) + usize::from(has_scheme);
    let path = segments.iter().skip(first_path_index).rev();
    let mut names = path
        .map(|segment| without_git_ending(segment))
        .filter(|segment| {
            let is_generic = || {
                js::is_digits(segment)
                    || GENERIC_SEGMENTS.contains(&segment.to_lowercase().as_str())
            };
            !(segment.is_empty() || is_drive(segment) || (is_link && is_generic()))
        });
    names.next().unwrap_or_default().to_owned()
}
