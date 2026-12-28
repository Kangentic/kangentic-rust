//! Turns the checkboxes of a note into items: `checklist-mapper.ts`. It reads the marks of the Tasks plugin
//! and the lanes of the Kanban plugin.

use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use kangentic_shared_domain::js::join_spaces;
use regex::Regex;

use super::embeds::{VaultIndex, collect_embedded_files};
use super::frontmatter::{is_kanban_board, split_note};
use super::js_pattern;
use super::markdown_text::{
    code_line_mask, inline_tags, lines_of, note_name, strip_inline_tags, unique_tags,
};
use super::reader::VaultItem;
use super::vault::{VaultFiles, VaultNote};
use crate::js::trim;

static BLOCK_ID: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"\s\^([A-Za-z0-9\-]+)\s*$"));

const PRIORITY_MARKERS: [(char, &str); 5] = [
    ('🔺', "Urgent"),
    ('⏫', "High"),
    ('🔼', "Medium"),
    ('🔽', "Low"),
    ('⏬', "Low"),
];

/// `taskTitle`: the words of a task, without its tags and what the Tasks plugin wrote.
pub(super) fn task_title(text: &str) -> String {
    static FIELDS: LazyLock<[Regex; 5]> = LazyLock::new(|| {
        [
            r"(?:📅|⏳|🛫|➕|✅|❌)\u{FE0F}?\s*[0-9]{4}-[0-9]{2}-[0-9]{2}",
            r"🔁\u{FE0F}?[^📅⏳🛫➕✅❌🔺⏫🔼🔽⏬🆔⛔🏁#\^\n]*",
            r"(?:🆔|⛔)\u{FE0F}?\s*[A-Za-z0-9_,\-]+",
            r"🏁\u{FE0F}?\s*[A-Za-z0-9_]+",
            r"[🔺⏫🔼🔽⏬]\u{FE0F}?",
        ]
        .map(js_pattern)
    });
    let mut text = BLOCK_ID.replace(text, "").into_owned();
    for field in &*FIELDS {
        text = field.replace_all(&text, " ").into_owned();
    }
    trim(&join_spaces(&strip_inline_tags(&text))).to_owned()
}

/// `taskPriorityName`
pub(super) fn task_priority_name(text: &str) -> Option<&'static str> {
    PRIORITY_MARKERS
        .iter()
        .find(|(marker, _)| text.contains(*marker))
        .map(|(_, name)| *name)
}

/// What a checkbox says: its place among the states, its name, and whether that closes the task.
fn checkbox_state(mark: &str) -> (usize, &'static str, bool) {
    match mark {
        "/" => (1, "In progress", false),
        "x" | "X" => (2, "Done", true),
        "-" => (3, "Cancelled", true),
        _ => (0, "To do", false),
    }
}

/// A lane of a Kanban board.
struct Lane<'note> {
    name: &'note str,
    place: usize,
    /// Whether the lane says that its cards are done.
    is_complete: bool,
}

/// `mapChecklistItems`
pub(super) fn map_checklist(
    files: &dyn VaultFiles,
    note: &VaultNote,
    index: &mut VaultIndex,
    vault_root: &Path,
) -> Vec<VaultItem> {
    // The mark is one UTF-16 unit, so an emoji is none.
    static TASK_LINE: LazyLock<Regex> = LazyLock::new(|| {
        js_pattern(r"^\s*(?:[-*+]|[0-9]+[.)])\s+\[([\x00-\u{FFFF}&&ANY])\]\s+(ANY*)$")
    });
    static HEADING: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"^(#{1,6})\s+(ANY*?)\s*#*\s*$"));
    let (properties, body) = split_note(&note.text);
    let is_kanban = is_kanban_board(&properties);
    let lines: Vec<&str> = lines_of(body).collect();
    let name = note_name(&note.vault_path);
    let mut items = Vec::new();
    let mut repeats: HashMap<String, usize> = HashMap::new();
    let mut heading = "";
    let mut lane: Option<Lane<'_>> = None;
    let mut awaits_lane_marker = false;
    for (line, in_code) in lines.iter().copied().zip(code_line_mask(&lines)) {
        if in_code {
            continue;
        }
        let trimmed = trim(line);
        if is_kanban && trimmed == "***" {
            // The archive comes after this.
            break;
        }
        if let Some(found) = HEADING.captures(line) {
            heading = found.get(2).map_or("", |heading| heading.as_str());
            if is_kanban && &found[1] == "##" {
                lane = Some(Lane {
                    name: heading,
                    place: lane.map_or(0, |lane| lane.place + 1),
                    is_complete: false,
                });
                awaits_lane_marker = true;
            }
            continue;
        }
        if awaits_lane_marker && !trimmed.is_empty() {
            awaits_lane_marker = false;
            if let Some(lane) = lane.as_mut().filter(|_| trimmed == "**Complete**") {
                lane.is_complete = true;
                continue;
            }
        }
        let Some(task) = TASK_LINE.captures(line) else {
            continue;
        };
        let text = &task[2];
        let title = task_title(text);
        if title.is_empty() {
            continue;
        }
        let external_id = if let Some(block) = BLOCK_ID.captures(text) {
            format!("{}#^{}", note.vault_path, &block[1])
        } else {
            let words = title.to_lowercase();
            let id = format!("{}#{words}", note.vault_path);
            let seen = repeats.entry(words).or_default();
            *seen += 1;
            if *seen == 1 {
                id
            } else {
                format!("{id}~{seen}")
            }
        };
        let (place, state, is_closed) = checkbox_state(&task[1]);
        let (embedded_files, skipped_embed_count) =
            collect_embedded_files(files, text, &note.vault_path, index, vault_root);
        let origin = if heading.is_empty() {
            format!("From {name}.")
        } else {
            format!("From {name}, under {heading}.")
        };
        items.push(VaultItem {
            external_id,
            title,
            body: format!("{trimmed}\n\n{origin}"),
            labels: unique_tags(inline_tags(text)),
            priority_name: task_priority_name(text).map(str::to_owned),
            state: lane.as_ref().map_or(state, |lane| lane.name).to_owned(),
            state_order: Some(lane.as_ref().map_or(place, |lane| lane.place)),
            closed: is_closed || lane.as_ref().is_some_and(|lane| lane.is_complete),
            note_vault_path: note.vault_path.clone(),
            display_text: name.to_owned(),
            embedded_files,
            skipped_embed_count,
            created_at: note.created_at.clone(),
            updated_at: note.updated_at.clone(),
        });
    }
    items
}
