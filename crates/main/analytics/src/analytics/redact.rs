//! Takes a user's folders out of a report: their home, their projects, and the folder names the app makes
//! from a task's title.

use std::cmp::Reverse;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::event::ErrorEvent;
use crate::js;

pub const PROJECT_ROOT_PLACEHOLDER: &str = "[project]";
pub const WORKTREE_FOLDER_PLACEHOLDER: &str = "[worktree]";

/// How deep into an event the original looks.
const MAX_DEPTH: usize = 24;

/// Puts a replacement, as plain text, wherever one folder is in a text: `text.replace(pattern, replacement)`.
pub type ReplaceFolder = Box<dyn Fn(&str, &str) -> String + Send + Sync>;

/// `pathPattern(folder, caseInsensitive)`: how to find one folder in every way a program may spell it. `None`
/// for a path of nothing but separators.
pub type FolderPatterns = dyn Fn(&str, bool) -> Option<ReplaceFolder> + Send + Sync;

/// What to take out, on this computer.
#[derive(Debug, Clone, Default)]
pub struct UserFolders {
    pub home_directory: String,
    pub case_insensitive: bool,
    pub project_roots: Vec<String>,
}

/// The rewrites for one report, in order.
pub struct PathRedaction {
    folders: Vec<(ReplaceFolder, &'static str)>,
}

fn path_segments(path: &str) -> Vec<&str> {
    path.split(['\\', '/'])
        .filter(|part| !part.is_empty())
        .collect()
}

fn starts_with_segments(segments: &[&str], prefix: &[&str], case_insensitive: bool) -> bool {
    let same = |left: &str, right: &str| {
        left == right || (case_insensitive && left.to_lowercase() == right.to_lowercase())
    };
    prefix.len() <= segments.len()
        && prefix
            .iter()
            .zip(segments)
            .all(|(left, right)| same(left, right))
}

/// A whole drive, or a folder the home is in. Taking it out would rewrite every path under it.
fn is_unsafe_root(root: &str, home: &[&str], case_insensitive: bool) -> bool {
    let is_drive = !root.trim_end_matches(['\\', '/']).contains(['\\', '/']);
    is_drive || starts_with_segments(home, &path_segments(root), case_insensitive)
}

/// The names that say what a user works on, whichever project they are in.
static FOLDER_NAMES: LazyLock<[(Regex, String); 3]> = LazyLock::new(|| {
    const SEPARATOR: &str = r"(?:[\\/]|%2[Ff]|%5[Cc])+";
    // An encoded character, but for the two separators.
    const ENCODED: &str = "%(?:2[0-9A-Ea-e]|5[0-9ABDEFabdef]|[013-46-9A-Fa-f][0-9A-Fa-f])";
    let name = format!(r#"(?:{ENCODED}|[^\\/{}"'<>|*?:,;)\[\]%])+"#, js::SPACE);
    [
        (
            format!(r"\.(?i-u:kangentic){SEPARATOR}(?i-u:(?:removed-)?worktrees){SEPARATOR}"),
            WORKTREE_FOLDER_PLACEHOLDER,
        ),
        (
            format!(
                r"\.(?i-u:kangentic){SEPARATOR}(?i-u:set-aside){SEPARATOR}[A-Za-z]+{SEPARATOR}"
            ),
            WORKTREE_FOLDER_PLACEHOLDER,
        ),
        (
            format!(r"\.(?i-u:claude){SEPARATOR}(?i-u:projects){SEPARATOR}"),
            PROJECT_ROOT_PLACEHOLDER,
        ),
    ]
    .map(|(before, placeholder)| {
        #[expect(
            clippy::expect_used,
            reason = "the patterns are fixed, and a test runs each"
        )]
        let pattern = Regex::new(&format!("({before}){name}")).expect("a fixed pattern");
        (pattern, format!("${{1}}{placeholder}"))
    })
});

impl PathRedaction {
    #[must_use]
    pub fn new(user: &UserFolders, patterns: &FolderPatterns) -> Self {
        let find = |folder: &str| patterns(folder, user.case_insensitive);
        let home = path_segments(&user.home_directory);
        let mut roots: Vec<&str> = user.project_roots.iter().map(String::as_str).collect();
        roots.retain(|root| !is_unsafe_root(root, &home, user.case_insensitive));
        // The longest first, so a project inside another leaves nothing of the outer one.
        roots.sort_by_key(|root| Reverse(root.encode_utf16().count()));
        let mut folders = Vec::new();
        for root in roots {
            folders.extend(find(root).map(|replace| (replace, PROJECT_ROOT_PLACEHOLDER)));
            let segments = path_segments(root);
            if !home.is_empty() && starts_with_segments(&segments, &home, user.case_insensitive) {
                // A worker's output has the home taken out already.
                let from_home = std::iter::once(&"~").chain(&segments[home.len()..]);
                let from_home = from_home.copied().collect::<Vec<_>>().join("/");
                folders.extend(find(&from_home).map(|replace| (replace, PROJECT_ROOT_PLACEHOLDER)));
            }
        }
        folders.extend(find(&user.home_directory).map(|replace| (replace, "~")));
        Self { folders }
    }

    #[must_use]
    pub fn text(&self, text: &str) -> String {
        let mut redacted = text.to_owned();
        for (replace, placeholder) in &self.folders {
            redacted = replace(&redacted, placeholder);
        }
        for (name, replacement) in &*FOLDER_NAMES {
            redacted = name.replace_all(&redacted, replacement).into_owned();
        }
        redacted
    }

    /// Every text in the event, but not the names of its members.
    pub fn event(&self, event: &mut ErrorEvent) {
        for value in event.values_mut() {
            self.value(value, 1);
        }
    }

    fn value(&self, value: &mut Value, depth: usize) {
        match value {
            Value::String(text) => *text = self.text(text),
            Value::Array(values) if depth < MAX_DEPTH => {
                for value in values {
                    self.value(value, depth + 1);
                }
            }
            Value::Object(members) if depth < MAX_DEPTH => {
                for value in members.values_mut() {
                    self.value(value, depth + 1);
                }
            }
            _ => {}
        }
    }
}
