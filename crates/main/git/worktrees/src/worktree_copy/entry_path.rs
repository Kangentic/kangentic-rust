//! `entry-path.ts`: the entries of the settings that name what a worktree gets a copy of, or a link to.

use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

/// `PRUNED_FOLDER_NAMES`: folders a copy of many files never enters.
pub const PRUNED_FOLDER_NAMES: [&str; 3] = [".git", ".kangentic", "node_modules"];

static GLOB_MAGIC: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"[*?[{]|[!+@]\(", ""));
static LEADING_DOTS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^(?:\.\/+)+", ""));

/// `absolutePath(root, relative)`
pub(crate) fn absolute_path(platform: Platform, root: &str, relative: &str) -> String {
    let parts: Vec<&str> = std::iter::once(root).chain(relative.split('/')).collect();
    platform.join(&parts)
}

/// `normalizeEntry(entry)`: the entry with `/` between its parts, or `None` when it could leave the project or
/// reach git's and this app's own folders.
#[must_use]
pub fn normalize_entry(entry: &str) -> Option<String> {
    let slashed = js::trim(entry).replace('\\', "/");
    let slashed = LEADING_DOTS.replace(&slashed, "");
    let slashed = slashed.trim_end_matches('/');
    let bytes = slashed.as_bytes();
    let has_drive =
        bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':');
    if slashed.is_empty() || slashed.starts_with('/') || has_drive {
        return None;
    }
    let is_refused = |segment: &str| {
        // Windows opens a folder whose name is followed by dots and spaces too.
        let name = segment.to_lowercase();
        matches!(segment, "" | "." | "..")
            || matches!(name.trim_end_matches(['.', ' ']), ".git" | ".kangentic")
    };
    (!slashed.split('/').any(is_refused)).then(|| slashed.to_owned())
}

/// `hasGlobMagic(entry)`
#[must_use]
pub fn has_glob_magic(entry: &str) -> bool {
    GLOB_MAGIC.is_match(entry)
}

/// `globBaseSegments(glob)`: the folders before the first part with a pattern.
pub(crate) fn glob_base_segments(glob: &str) -> Vec<&str> {
    glob.split('/')
        .take_while(|segment| !has_glob_magic(segment))
        .collect()
}

/// `globMaxDepth(glob)`: how deep a match can be, or `None` for any depth.
pub(crate) fn glob_max_depth(glob: &str) -> Option<usize> {
    (!glob.contains("**")).then(|| glob.split('/').count())
}

/// `isAtOrUnder(relative, folder)`
#[must_use]
pub fn is_at_or_under(relative: &str, folder: &str) -> bool {
    let relative = relative.to_lowercase();
    let folder = folder.to_lowercase();
    relative
        .strip_prefix(&folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `isClaudePath(relative)`
#[must_use]
pub fn is_claude_path(relative: &str) -> bool {
    is_at_or_under(relative, ".claude")
}

/// `linkedFoldersOf(setup)`
#[must_use]
pub fn linked_folders_of(
    link_node_modules: Option<bool>,
    link_folders: Option<&[String]>,
) -> Vec<String> {
    let node_modules = link_node_modules
        .unwrap_or(true)
        .then(|| "node_modules".to_owned());
    let folders = link_folders.unwrap_or_default().iter();
    node_modules
        .into_iter()
        .chain(folders.filter_map(|entry| normalize_entry(entry)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    #[test]
    fn reads_an_entry_the_same() {
        for (fixture, platform) in [
            ("entry-path-win32", Platform::Windows),
            ("entry-path-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let entry: String = case.argument(0);
                case.assert_returns(&json!({
                    "normalized": normalize_entry(&entry),
                    "hasGlobMagic": has_glob_magic(&entry),
                    "baseSegments": glob_base_segments(&entry),
                    "maxDepth": glob_max_depth(&entry),
                    "isClaude": is_claude_path(&entry),
                    "underDist": is_at_or_under(&entry, "Dist"),
                    "absolute": absolute_path(platform, "/repo", &entry),
                }));
            }
        }
    }

    #[test]
    fn names_the_linked_folders_the_same() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "linked-folders") {
            let folders: Option<Vec<String>> = case.argument(1);
            case.assert_returns(&linked_folders_of(case.argument(0), folders.as_deref()));
        }
    }
}
