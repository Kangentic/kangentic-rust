//! Branches, worktrees, pull request links and what a checkout has to commit, push or open.

mod image_preview;
mod readiness_note;
mod work_state;
mod worktree_refusals;

use std::sync::LazyLock;

pub use image_preview::*;
use kangentic_shared_types::Number;
pub use readiness_note::*;
use regex::Regex;
pub use work_state::*;
pub use worktree_refusals::*;

use crate::js;

/// The oldest git the app works with.
pub const MINIMUM_GIT_VERSION: &str = "2.26.0";
/// The same, as the user reads it.
pub const MINIMUM_GIT_VERSION_DISPLAY: &str = "2.26";

/// How often the app fetches on its own.
pub const AUTO_FETCH_INTERVAL_MS: u64 = 5 * 60_000;
/// How often the app looks at the linked pull requests.
pub const PR_REFRESH_INTERVAL_MS: u64 = 2 * 60_000;

/// The original's check of a branch name. It lets through a few that git refuses, such as `@`.
#[must_use]
pub fn is_valid_git_branch_name(name: &str) -> bool {
    let forbidden = |character: char| {
        matches!(
            character,
            '\0'..=' ' | '\x7f' | '~' | '^' | ':' | '*' | '?' | '[' | '\\'
        )
    };
    !js::trim(name).is_empty()
        && !name.contains(forbidden)
        && !["..", "@{", "//"].iter().any(|part| name.contains(part))
        && !name.starts_with(['-', '/'])
        && !name.ends_with(['/', '.'])
        && !name.ends_with(".lock")
        && !name.split('/').any(|component| component.starts_with('.'))
}

const WORKTREE_MARKER: &str = ".kangentic/worktrees/";

/// Whether the folder is one of the app's worktrees: `<project>/.kangentic/worktrees/<name>`.
#[must_use]
pub fn is_worktree_path(project_path: &str) -> bool {
    let mut segments = project_path
        .rsplit(['/', '\\'])
        .filter(|segment| !segment.is_empty());
    segments.next().is_some()
        && segments.next() == Some("worktrees")
        && segments.next() == Some(".kangentic")
}

/// The project a worktree belongs to, and any other folder as it is.
#[must_use]
pub fn resolve_project_root(project_path: &str) -> &str {
    if !is_worktree_path(project_path) {
        return project_path;
    }
    let root = match project_path.replace('\\', "/").rfind(WORKTREE_MARKER) {
        Some(marker) => &project_path[..marker],
        // Kept from the original: a worktree path with a doubled slash inside the marker
        // (`.kangentic//worktrees/x`) only loses its last character.
        None => {
            let mut characters = project_path.chars();
            characters.next_back();
            characters.as_str()
        }
    };
    root.strip_suffix(['/', '\\']).unwrap_or(root)
}

/// The address up to a pull request's number, and the number.
fn pull_request_parts(pr_url: &str) -> Option<(&str, &str)> {
    static PR_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        js::pattern(concat!(
            r"^([^\n\r\u{2028}\u{2029}]*?",
            r"/(?:pull(?:request|-requests)?|(?:-/)?merge_requests)/([0-9]+))",
        ))
    });
    let (_, [url, number]) = PR_NUMBER.captures(pr_url)?.extract();
    Some((url, number))
}

/// The number in a pull request's address on any of the hosts.
#[must_use]
pub fn pr_number_from_url(pr_url: &str) -> Option<Number> {
    let (_, number) = pull_request_parts(pr_url)?;
    number.parse().ok().map(Number::new)
}

/// A pull request's address without what follows its number, such as `/files`.
#[must_use]
pub fn pull_request_url_without_suffix(pr_url: &str) -> &str {
    pull_request_parts(pr_url).map_or(pr_url, |(url, _)| url)
}

/// Whether a task gets a worktree. A task that does not say follows the project.
#[must_use]
pub fn task_uses_worktree(worktrees_enabled: bool, task_choice: Option<bool>) -> bool {
    worktrees_enabled && task_choice.unwrap_or(true)
}

/// `tasks.use_worktree` as a choice.
#[must_use]
pub fn stored_worktree_choice(use_worktree: Option<Number>) -> Option<bool> {
    use_worktree.map(|stored| stored.get() != 0.0 && !stored.get().is_nan())
}
