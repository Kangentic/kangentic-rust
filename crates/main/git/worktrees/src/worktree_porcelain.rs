//! `worktree-porcelain.ts`: what `git worktree list --porcelain` printed.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use serde::Serialize;

static BLANK_LINE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\r?\n\r?\n", ""));

/// `PorcelainWorktree`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PorcelainWorktree {
    /// Its folder.
    pub path: String,
    /// The commit it is on.
    pub head: Option<String>,
    /// The branch, or `None` on a commit without one.
    pub branch: Option<String>,
    /// Git may not remove it.
    pub locked: bool,
}

/// The lines of a text, whichever way they end: `split(/\r?\n/)`.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut parts = text.split('\n').peekable();
    std::iter::from_fn(move || {
        let part = parts.next()?;
        // The `\r` belongs to the line end only when a `\n` follows it.
        let ends = parts.peek().is_some();
        Some(if ends {
            part.strip_suffix('\r').unwrap_or(part)
        } else {
            part
        })
    })
}

/// `parseWorktreePorcelain(output)`
#[must_use]
pub fn parse_worktree_porcelain(output: &str) -> Vec<PorcelainWorktree> {
    let blocks = BLANK_LINE.split(output);
    blocks
        .into_iter()
        .map(js::trim)
        .filter_map(parse_block)
        .collect()
}

fn parse_block(block: &str) -> Option<PorcelainWorktree> {
    let mut worktree = PorcelainWorktree {
        path: String::new(),
        head: None,
        branch: None,
        locked: false,
    };
    for line in lines(block) {
        if let Some(path) = line.strip_prefix("worktree ") {
            path.clone_into(&mut worktree.path);
        } else if let Some(head) = line.strip_prefix("HEAD ") {
            worktree.head = Some(head.to_owned());
        } else if let Some(branch) = line.strip_prefix("branch ") {
            worktree.branch = Some(
                branch
                    .strip_prefix("refs/heads/")
                    .unwrap_or(branch)
                    .to_owned(),
            );
        } else if line == "locked" || line.starts_with("locked ") {
            worktree.locked = true;
        }
    }
    (!worktree.path.is_empty()).then_some(worktree)
}

/// `parseWorktreeBranches(porcelain)` of `worktree-manager.ts`: each branch, and the worktree it is in.
#[must_use]
pub fn parse_worktree_branches(porcelain: &str) -> IndexMap<String, String> {
    parse_worktree_porcelain(porcelain)
        .into_iter()
        .filter_map(|worktree| {
            Some((
                worktree.branch.filter(|branch| !branch.is_empty())?,
                worktree.path,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_the_list_the_same() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "worktree-porcelain") {
            case.assert_returns(&parse_worktree_porcelain(&case.argument::<String>(0)));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "worktree-branches") {
            case.assert_returns(&parse_worktree_branches(&case.argument::<String>(0)));
        }
    }
}
