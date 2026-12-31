//! The file edits and plans in a tool call, told by the shape of its input and not by the tool's name.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::js;
use kangentic_shared_types::text_enum;

text_enum! {
    pub enum DiffLineType {
        Add = "add",
        Remove = "remove",
        Context = "context",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DiffLine<'a> {
    #[serde(rename = "type")]
    pub kind: DiffLineType,
    pub text: &'a str,
}

/// One place an edit changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEditHunk {
    pub old_text: String,
    pub new_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEdit {
    pub file_path: Option<String>,
    pub hunks: Vec<FileEditHunk>,
}

fn text<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key)?.as_str()
}

fn replacement(record: &Map<String, Value>) -> Option<FileEditHunk> {
    Some(FileEditHunk {
        old_text: text(record, "old_string")?.to_owned(),
        new_text: text(record, "new_string")?.to_owned(),
    })
}

/// The edit in a tool call's input: one replacement, a list of them, or a whole file.
#[must_use]
pub fn parse_file_edit_tool(input: &Value) -> Option<FileEdit> {
    let record = input.as_object()?;
    let file_path = text(record, "file_path");
    let hunks: Vec<FileEditHunk> = if let Some(hunk) = replacement(record) {
        vec![hunk]
    } else if let Some(edits) = record.get("edits").and_then(Value::as_array) {
        edits
            .iter()
            .filter_map(|edit| replacement(edit.as_object()?))
            .collect()
    } else {
        file_path.filter(|path| !path.is_empty())?;
        vec![FileEditHunk {
            old_text: String::new(),
            new_text: text(record, "content")?.to_owned(),
        }]
    };
    (!hunks.is_empty()).then(|| FileEdit {
        file_path: file_path.map(str::to_owned),
        hunks,
    })
}

/// The plan in a tool call's input.
#[must_use]
pub fn parse_plan_tool(input: &Value) -> Option<&str> {
    let plan = text(input.as_object()?, "plan").filter(|plan| !js::trim(plan).is_empty())?;
    parse_file_edit_tool(input).is_none().then_some(plan)
}

fn lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').collect()
    }
}

/// The lines of both texts, by the longest run of lines they share. What is removed comes first.
#[must_use]
pub fn compute_line_diff<'a>(old_text: &'a str, new_text: &'a str) -> Vec<DiffLine<'a>> {
    let (old_lines, new_lines) = (lines(old_text), lines(new_text));
    let width = new_lines.len() + 1;
    // How many lines the rests from here on share, a row for each old line.
    let mut shared = vec![0_u32; (old_lines.len() + 1) * width];
    for (row, old_line) in old_lines.iter().enumerate().rev() {
        for (column, new_line) in new_lines.iter().enumerate().rev() {
            let here = row * width + column;
            shared[here] = if old_line == new_line {
                shared[here + width + 1] + 1
            } else {
                shared[here + width].max(shared[here + 1])
            };
        }
    }
    let line = |kind, text| DiffLine { kind, text };
    let mut diff = Vec::with_capacity(old_lines.len().max(new_lines.len()));
    let (mut row, mut column) = (0, 0);
    while let (Some(old_line), Some(new_line)) = (old_lines.get(row), new_lines.get(column)) {
        let here = row * width + column;
        if old_line == new_line {
            diff.push(line(DiffLineType::Context, *old_line));
            row += 1;
            column += 1;
        } else if shared[here + width] >= shared[here + 1] {
            diff.push(line(DiffLineType::Remove, *old_line));
            row += 1;
        } else {
            diff.push(line(DiffLineType::Add, *new_line));
            column += 1;
        }
    }
    diff.extend(
        old_lines[row..]
            .iter()
            .map(|text| line(DiffLineType::Remove, *text)),
    );
    diff.extend(
        new_lines[column..]
            .iter()
            .map(|text| line(DiffLineType::Add, *text)),
    );
    diff
}

/// How many lines an edit adds and removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct DiffStats {
    pub added: usize,
    pub removed: usize,
}

#[must_use]
pub fn diff_stats(hunks: &[FileEditHunk]) -> DiffStats {
    let mut stats = DiffStats::default();
    for hunk in hunks {
        for line in compute_line_diff(&hunk.old_text, &hunk.new_text) {
            match line.kind {
                DiffLineType::Add => stats.added += 1,
                DiffLineType::Remove => stats.removed += 1,
                DiffLineType::Context => {}
            }
        }
    }
    stats
}
