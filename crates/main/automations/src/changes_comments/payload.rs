//! `comment-payload.ts`: the text of a comment. Lengths are in UTF-16 units, as the original counts them.

use kangentic_agent_launch::prompt::escape_xml;
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_types::{ChangesCommentInput, ChangesCommentView};

use crate::js::first_units;

/// A longer diff goes in a file.
pub const PICKED_DIFF_INLINE_LIMIT: usize = 800;
pub const PICKED_DIFF_CUT_MARKER: &str = "[... cut to fit]";

/// `CommentPayloadOptions`
#[derive(Debug, Clone, Copy, Default)]
pub struct CommentPayloadOptions<'a> {
    pub branch: Option<&'a str>,
    /// The file that has the diff, instead of the message.
    pub diff_file: Option<&'a str>,
    /// How long the escaped diff may be.
    pub diff_budget: Option<usize>,
}

fn view_label(input: &ChangesCommentInput) -> String {
    match input.view {
        ChangesCommentView::Working => "unstaged changes".to_owned(),
        ChangesCommentView::Staged => "staged changes".to_owned(),
        ChangesCommentView::Branch => "all changes on the branch".to_owned(),
        ChangesCommentView::Commit => {
            let commit = input
                .commit
                .iter()
                .flatten()
                .find(|commit| !commit.is_empty());
            commit.map_or_else(
                || "a commit".to_owned(),
                |commit| format!("commit {commit}"),
            )
        }
    }
}

/// `cutDiff`: ends at a line's end, or else not inside an entity such as `&lt;`.
#[must_use]
pub fn cut_diff(escaped_diff: &str, budget: usize) -> String {
    if length(escaped_diff) <= budget {
        return escaped_diff.to_owned();
    }
    let marker = PICKED_DIFF_CUT_MARKER.len();
    if budget < marker {
        return String::new();
    }
    let room = budget - marker;
    if room <= 1 {
        return PICKED_DIFF_CUT_MARKER.to_owned();
    }
    let mut head = first_units(escaped_diff, room - 1);
    if let Some(last_break) = head.rfind('\n').filter(|last_break| *last_break > 0) {
        head.truncate(last_break);
    } else if let Some(last_ampersand) = head.rfind('&')
        && !head[last_ampersand..].contains(';')
    {
        head.truncate(last_ampersand);
    }
    format!("{head}\n{PICKED_DIFF_CUT_MARKER}")
}

/// `buildChangesCommentPayload`
#[must_use]
pub fn build_changes_comment_payload(
    input: &ChangesCommentInput,
    options: CommentPayloadOptions<'_>,
) -> String {
    let attributes = format!(
        "file=\"{}\" lines=\"{}\"",
        escape_xml(&input.file),
        escape_xml(&input.lines)
    );
    let mut lines = vec![trim(&input.comment).to_owned(), String::new()];
    lines.push("<changes_context>".to_owned());
    if let Some(branch) = options.branch.filter(|branch| !branch.is_empty()) {
        lines.push(format!("  <branch>{}</branch>", escape_xml(branch)));
    }
    lines.push(format!("  <view>{}</view>", escape_xml(&view_label(input))));
    let diff_file = options.diff_file.filter(|file| !file.is_empty());
    if let Some(file) = diff_file {
        lines.push(format!(
            "  <picked_lines {attributes} in_file=\"{}\" />",
            escape_xml(file)
        ));
    } else {
        let escaped = escape_xml(&input.diff);
        lines.push(format!("  <picked_lines {attributes}>"));
        lines.push(match options.diff_budget {
            Some(budget) => cut_diff(&escaped, budget),
            None => escaped,
        });
        lines.push("  </picked_lines>".to_owned());
    }
    lines.push("</changes_context>".to_owned());
    if let Some(file) = diff_file {
        lines.extend([String::new(), format!("@{file}")]);
    }
    lines.join("\n")
}
