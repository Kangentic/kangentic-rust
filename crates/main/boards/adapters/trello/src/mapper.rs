//! Turns Trello's cards into the app's issues.

use std::collections::{HashMap, HashSet};

use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{
    ExternalIssue, ExternalIssueStateCategory, ExternalSource, FileAttachmentRef, Number,
};
use serde_json::Value;

use crate::answer::{filled, number, text};
use crate::js::{is_space, length, to_iso_string, trim};
use crate::shared::mapping::extract_inline_image_urls;

/// `Number.MAX_SAFE_INTEGER`: a card whose list is not known comes last.
const AFTER_EVERY_LIST: f64 = 9_007_199_254_740_991.0;

/// The text of a field without the spaces around it. `None` when nothing is left.
fn trimmed(value: &Value) -> Option<&str> {
    value.as_str().map(trim).filter(|text| !text.is_empty())
}

/// The rows of a field, none when it is missing.
fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// Rows by their `pos`.
fn by_position(rows: &[Value]) -> Vec<&Value> {
    let mut sorted: Vec<&Value> = rows.iter().collect();
    let position = |row: &Value| row["pos"].as_f64().unwrap_or_default();
    sorted.sort_by(|left, right| position(left).total_cmp(&position(right)));
    sorted
}

/// `mapTrelloCards`. `now` names an image that has no name of its own.
pub(super) fn map_cards(
    cards: &[Value],
    lists: &[Value],
    already_imported: &HashSet<String>,
    now: i64,
) -> Vec<ExternalIssue> {
    let places: HashMap<String, usize> = by_position(lists)
        .into_iter()
        .enumerate()
        .map(|(place, list)| (text(&list["id"]), place))
        .collect();
    // Of two lists with one id, the name comes from the last one Trello sent, and the place from the last
    // one on the board.
    let lists: HashMap<String, (&Value, usize)> = lists
        .iter()
        .map(|list| {
            let id = text(&list["id"]);
            let place = places.get(&id).copied().unwrap_or_default();
            (id, (list, place))
        })
        .collect();
    cards
        .iter()
        .map(|card| map_card(card, &lists, already_imported, now))
        .collect()
}

fn map_card(
    card: &Value,
    lists: &HashMap<String, (&Value, usize)>,
    already_imported: &HashSet<String>,
    now: i64,
) -> ExternalIssue {
    let id = text(&card["id"]);
    let list = filled(&card["idList"]).and_then(|list| lists.get(list));
    let list_name = list
        .and_then(|(list, _)| trimmed(&list["name"]))
        .unwrap_or("No list");
    let is_closed = card["closed"] == true || list.is_some_and(|(list, _)| list["closed"] == true);
    let description = trim(card["desc"].as_str().unwrap_or_default());
    let inline_images = extract_inline_image_urls(description, now);
    let (uploads, links): (Vec<&Value>, Vec<&Value>) = rows(&card["attachments"])
        .iter()
        .filter(|attachment| trimmed(&attachment["url"]).is_some())
        .partition(|attachment| attachment["isUpload"] == true);
    let files: Vec<FileAttachmentRef> = uploads
        .into_iter()
        .filter(|upload| {
            !inline_images
                .iter()
                .any(|image| upload["url"] == image.url.as_str())
        })
        .map(|upload| FileAttachmentRef {
            url: text(&upload["url"]),
            filename: trimmed(&upload["name"]).map_or_else(|| text(&upload["id"]), str::to_owned),
            size_bytes: number(&upload["bytes"]).unwrap_or(Number::ZERO),
            external_ref: Some(text(&upload["id"])),
        })
        .collect();
    let parts = [
        description.to_owned(),
        checklists_block(rows(&card["checklists"])),
        trello_section(card, list_name, &links),
    ];
    let body = parts.into_iter().filter(|part| !part.is_empty());
    let created_at = created_at(&id);
    ExternalIssue {
        already_imported: already_imported.contains(&id),
        external_source: ExternalSource::Trello.into(),
        external_url: card["shortUrl"]
            .as_str()
            .map_or_else(|| format!("https://trello.com/c/{id}"), str::to_owned),
        title: trimmed(&card["name"]).unwrap_or("(untitled)").to_owned(),
        body: body.collect::<Vec<_>>().join("\n\n"),
        labels: label_names(rows(&card["labels"])),
        assignee: card["members"][0]["username"].as_str().map(str::to_owned),
        state: list_name.to_owned(),
        state_category: if is_closed {
            ExternalIssueStateCategory::Closed.into()
        } else {
            ExternalIssueStateCategory::Open.into()
        },
        work_item_type: None,
        display_id: Some(
            number(&card["idShort"]).map_or_else(String::new, |number| format!("#{number}")),
        ),
        priority: None,
        due_date: None,
        state_order: Some(Number::new(
            list.map_or(AFTER_EVERY_LIST, |(_, place)| *place as f64),
        )),
        updated_at: card["dateLastActivity"]
            .as_str()
            .map_or_else(|| created_at.clone(), str::to_owned),
        created_at,
        attachment_count: Number::new((files.len() + inline_images.len()) as f64),
        file_attachments: Some(files).filter(|files| !files.is_empty()),
        external_id: id,
    }
}

/// `labelNames`: a label with no name goes by its color.
fn label_names(labels: &[Value]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for label in labels {
        let name = trimmed(&label["name"]).or_else(|| trimmed(&label["color"]));
        if let Some(name) = name.filter(|name| !names.iter().any(|known| known == name)) {
            names.push(name.to_owned());
        }
    }
    names
}

fn checklists_block(checklists: &[Value]) -> String {
    let mut blocks = Vec::new();
    for checklist in by_position(checklists) {
        let items: Vec<String> = by_position(rows(&checklist["checkItems"]))
            .into_iter()
            .filter_map(|item| {
                let mark = if item["state"] == "complete" {
                    'x'
                } else {
                    ' '
                };
                Some(format!("- [{mark}] {}", trimmed(&item["name"])?))
            })
            .collect();
        if !items.is_empty() {
            let heading = trimmed(&checklist["name"]).unwrap_or("Checklist");
            blocks.push(format!("### {heading}\n\n{}", items.join("\n")));
        }
    }
    blocks.join("\n\n")
}

/// `buildTrelloSection`: what the app has no field for, at the end of the text.
fn trello_section(card: &Value, list_name: &str, links: &[&Value]) -> String {
    let members: Vec<&str> = rows(&card["members"])
        .iter()
        .filter_map(|member| trimmed(&member["fullName"]).or_else(|| trimmed(&member["username"])))
        .collect();
    let mut lines = vec![format!("- **List**: {list_name}")];
    if !members.is_empty() {
        lines.push(format!("- **Members**: {}", members.join(", ")));
    }
    for (name, key) in [("Start", "start"), ("Due", "due")] {
        if let Some(date) = filled(&card[key]) {
            lines.push(format!("- **{name}**: {}", first_units(date, 10)));
        }
    }
    if !links.is_empty() {
        let urls: Vec<String> = links.iter().map(|link| text(&link["url"])).collect();
        lines.push(format!("- **Links**: {}", urls.join(", ")));
    }
    format!("## Trello\n\n{}", lines.join("\n"))
}

/// `createdAtFromId`: an id of Trello's begins with the second it was made in.
///
/// `Number.parseInt` also takes spaces, a sign and `0x` before the digits.
fn created_at(id: &str) -> String {
    let start = first_units(id, 8).trim_start_matches(is_space);
    let (sign, start) = match start.strip_prefix('-') {
        Some(start) => (-1, start),
        None => (1, start.strip_prefix('+').unwrap_or(start)),
    };
    let start = ["0x", "0X"]
        .iter()
        .find_map(|prefix| start.strip_prefix(prefix))
        .unwrap_or(start);
    let digits = start
        .find(|character: char| !character.is_ascii_hexdigit())
        .map_or(start, |end| &start[..end]);
    let seconds = i64::from_str_radix(digits, 16)
        .ok()
        .filter(|_| length(id) >= 8)
        .unwrap_or_default();
    to_iso_string(sign * seconds * 1000).unwrap_or_default()
}
