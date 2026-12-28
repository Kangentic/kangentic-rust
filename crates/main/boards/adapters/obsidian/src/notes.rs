//! Turns a whole note into an item: `note-mapper.ts`.

use std::path::Path;
use std::sync::LazyLock;

use kangentic_shared_domain::js::trim_end;
use regex::Regex;

use super::embeds::{VaultIndex, collect_embedded_files};
use super::frontmatter::{
    NoteProperty, PropertyValue, is_kanban_board, property_list, property_text, split_note,
};
use super::js_pattern;
use super::markdown_text::{body_tags, note_name, unique_tags};
use super::reader::VaultItem;
use super::vault::{VaultFiles, VaultNote};
use crate::js::trim;

/// The properties an item has a field for, or that only say how Obsidian shows the note.
const CONSUMED_PROPERTIES: [&str; 9] = [
    "title",
    "tags",
    "tag",
    "priority",
    "status",
    "aliases",
    "alias",
    "cssclasses",
    "cssclass",
];
const CLOSED_STATUSES: [&str; 6] = [
    "done",
    "complete",
    "completed",
    "closed",
    "cancelled",
    "canceled",
];

/// `mapNote`. `None` for a Kanban board, whose cards are checkboxes.
pub(super) fn map_note(
    files: &dyn VaultFiles,
    note: &VaultNote,
    index: &mut VaultIndex,
    vault_root: &Path,
) -> Option<VaultItem> {
    let (properties, body) = split_note(&note.text);
    if is_kanban_board(&properties) {
        return None;
    }
    let status = property_text(&properties, "status");
    let tags = ["tags", "tag"]
        .into_iter()
        .flat_map(|key| property_list(&properties, key));
    let (embedded_files, skipped_embed_count) =
        collect_embedded_files(files, body, &note.vault_path, index, vault_root);
    Some(VaultItem {
        external_id: note.vault_path.clone(),
        title: property_text(&properties, "title")
            .unwrap_or_else(|| note_name(&note.vault_path))
            .to_owned(),
        body: describe_note(body, &properties),
        labels: unique_tags(tags.map(str::to_owned).chain(body_tags(body))),
        priority_name: property_text(&properties, "priority").map(str::to_owned),
        state: status.unwrap_or("No status").to_owned(),
        state_order: None,
        closed: status
            .is_some_and(|status| CLOSED_STATUSES.contains(&status.to_lowercase().as_str())),
        note_vault_path: note.vault_path.clone(),
        display_text: note
            .vault_path
            .rsplit_once('/')
            .map_or_else(String::new, |(folder, _)| format!("{folder}/")),
        embedded_files,
        skipped_embed_count,
        created_at: note.created_at.clone(),
        updated_at: note.updated_at.clone(),
    })
}

/// `describeNote`: the text, then the properties an item has no field for.
fn describe_note(body: &str, properties: &[NoteProperty]) -> String {
    static BLANK_START: LazyLock<Regex> = LazyLock::new(|| js_pattern(r"^\s*\n"));
    let remaining: Vec<String> = properties
        .iter()
        .filter(|property| !CONSUMED_PROPERTIES.contains(&property.key.to_lowercase().as_str()))
        .filter_map(|property| {
            let text = match &property.value {
                PropertyValue::Text(text) => text.clone(),
                PropertyValue::List(entries) => entries.join(", "),
            };
            (!trim(&text).is_empty()).then(|| format!("- **{}**: {text}", property.key))
        })
        .collect();
    let text = trim_end(&body[BLANK_START.find(body).map_or(0, |blank| blank.end())..]);
    if remaining.is_empty() {
        return text.to_owned();
    }
    let section = format!("## Obsidian\n\n{}", remaining.join("\n"));
    if text.is_empty() {
        section
    } else {
        format!("{text}\n\n{section}")
    }
}
