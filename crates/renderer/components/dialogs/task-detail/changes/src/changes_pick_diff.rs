//! The lines a person picked in a diff, as text for the agent: `changes-pick-diff.ts`.

use kangentic_diff_editor::page::Side;
use kangentic_diff_editor::ranges::{Change, LineRange};
use serde::Deserialize;

/// One change as `getLineChanges()` tells it. An end of 0 says that the side has no line, and the start is then the
/// line above the place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickLineChange {
    pub original_start_line_number: usize,
    pub original_end_line_number: usize,
    pub modified_start_line_number: usize,
    pub modified_end_line_number: usize,
}

impl From<&Change> for PickLineChange {
    fn from(change: &Change) -> Self {
        let numbers = |lines: LineRange| {
            if lines.start == lines.end {
                (lines.start.saturating_sub(1), 0)
            } else {
                (lines.start, lines.end - 1)
            }
        };
        let (original_start_line_number, original_end_line_number) = numbers(change.original);
        let (modified_start_line_number, modified_end_line_number) = numbers(change.modified);
        Self {
            original_start_line_number,
            original_end_line_number,
            modified_start_line_number,
            modified_end_line_number,
        }
    }
}

/// Lines of one side, the last one too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinePick {
    pub side: Side,
    pub start: usize,
    pub end: usize,
}

/// A line of the two texts laid out as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlignedLine<'a> {
    /// `' '`, `'-'` or `'+'`
    pub kind: char,
    pub original_line: Option<usize>,
    pub modified_line: Option<usize>,
    pub text: &'a str,
}

fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

/// The line with this number, which counts from 1. One that is not there is empty.
fn line_at<'a>(lines: &[&'a str], number: usize) -> &'a str {
    number
        .checked_sub(1)
        .and_then(|index| lines.get(index))
        .copied()
        .unwrap_or_default()
}

/// Both texts as one list, a removed line above what stands in its place.
#[must_use]
pub fn align_diff_lines<'a>(
    original: &'a str,
    modified: &'a str,
    changes: &[PickLineChange],
) -> Vec<AlignedLine<'a>> {
    let original_lines = split_lines(original);
    let modified_lines = split_lines(modified);
    let mut aligned = Vec::new();
    let (mut original_at, mut modified_at) = (1, 1);
    let push_unchanged =
        |aligned: &mut Vec<AlignedLine<'a>>, from: (usize, usize), until: (usize, usize)| {
            let (mut original_at, mut modified_at) = from;
            while original_at <= until.0 && modified_at <= until.1 {
                aligned.push(AlignedLine {
                    kind: ' ',
                    original_line: Some(original_at),
                    modified_line: Some(modified_at),
                    text: line_at(&modified_lines, modified_at),
                });
                original_at += 1;
                modified_at += 1;
            }
            (original_at, modified_at)
        };
    let mut sorted = changes.to_vec();
    sorted.sort_by_key(|change| {
        (
            change.modified_start_line_number,
            change.original_start_line_number,
        )
    });
    for change in sorted {
        let has_original = change.original_end_line_number > 0;
        let has_modified = change.modified_end_line_number > 0;
        let above = |start: usize, has_lines: bool| {
            if has_lines {
                start.saturating_sub(1)
            } else {
                start
            }
        };
        let until = (
            above(change.original_start_line_number, has_original),
            above(change.modified_start_line_number, has_modified),
        );
        push_unchanged(&mut aligned, (original_at, modified_at), until);
        if has_original {
            for line in change.original_start_line_number..=change.original_end_line_number {
                aligned.push(AlignedLine {
                    kind: '-',
                    original_line: Some(line),
                    modified_line: None,
                    text: line_at(&original_lines, line),
                });
            }
            original_at = change.original_end_line_number + 1;
        } else {
            original_at = change.original_start_line_number + 1;
        }
        if has_modified {
            for line in change.modified_start_line_number..=change.modified_end_line_number {
                aligned.push(AlignedLine {
                    kind: '+',
                    original_line: None,
                    modified_line: Some(line),
                    text: line_at(&modified_lines, line),
                });
            }
            modified_at = change.modified_end_line_number + 1;
        } else {
            modified_at = change.modified_start_line_number + 1;
        }
    }
    push_unchanged(
        &mut aligned,
        (original_at, modified_at),
        (original_lines.len(), modified_lines.len()),
    );
    aligned
}

/// The lines of a pick in a few characters, such as `old 3-5`.
#[must_use]
pub fn pick_label(pick: LinePick) -> String {
    let range = if pick.start == pick.end {
        pick.start.to_string()
    } else {
        format!("{}-{}", pick.start, pick.end)
    };
    match pick.side {
        Side::Original => format!("old {range}"),
        Side::Modified => range,
    }
}

/// The picked lines as a diff, with the removed lines among them. Empty for a pick past the end.
#[must_use]
pub fn build_pick_diff(
    original: &str,
    modified: &str,
    changes: &[PickLineChange],
    pick: LinePick,
) -> String {
    let aligned = align_diff_lines(original, modified, changes);
    let is_picked = |entry: &AlignedLine| {
        let line = match pick.side {
            Side::Original => entry.original_line,
            Side::Modified => entry.modified_line,
        };
        line.is_some_and(|line| (pick.start..=pick.end).contains(&line))
    };
    let Some(mut first) = aligned.iter().position(is_picked) else {
        return String::new();
    };
    let last = aligned.iter().rposition(is_picked).unwrap_or(first);
    if pick.side == Side::Modified && aligned[first].kind == '+' {
        while first > 0 && aligned[first - 1].kind == '-' {
            first -= 1;
        }
    }
    let lines: Vec<String> = aligned[first..=last]
        .iter()
        .map(|entry| format!("{}{}", entry.kind, entry.text))
        .collect();
    lines.join("\n")
}
