//! Which list of a board an issue is in: `status.ts`.

use kangentic_i18n::compare_text;
use serde_json::Value;

use crate::answer::{filled, id_text, items, text};

/// `boardForSource`: the board a link named, or the one GitLab opens first.
pub(super) fn board_for_source<'boards>(
    boards: &'boards [Value],
    named: Option<&str>,
) -> Option<&'boards Value> {
    let named = named.filter(|named| !named.is_empty());
    if let Some(board) =
        named.and_then(|named| boards.iter().find(|board| id_text(&board["id"]) == named))
    {
        return Some(board);
    }
    let id = |board: &Value| board["id"].as_f64().unwrap_or_default();
    boards.iter().min_by(|first, second| {
        let name = |board: &Value| text(&board["name"]).to_lowercase();
        compare_text(&name(first), &name(second)).then(id(first).total_cmp(&id(second)))
    })
}

/// `labelListsInOrder`: the labels of a board's lists, from left to right.
pub(super) fn label_lists_in_order(board: Option<&Value>) -> Vec<String> {
    let lists = board.map_or(&[][..], |board| items(&board["lists"]));
    let label = |list: &Value| {
        let position = list["position"].as_f64().unwrap_or_default();
        Some((position, filled(&list["label"]["name"])?.to_owned()))
    };
    let mut lists: Vec<_> = lists.iter().filter_map(label).collect();
    lists.sort_by(|(first, _), (second, _)| first.total_cmp(second));
    lists.into_iter().map(|(_, label)| label).collect()
}

/// `statusFor`: the name of the list, and its place.
pub(super) fn status_for<'lists>(
    issue: &Value,
    label_lists: &'lists [String],
) -> (&'lists str, usize) {
    if issue["state"] == "closed" {
        return ("Closed", label_lists.len() + 1);
    }
    let labels = items(&issue["labels"]);
    let is_on = |list: &String| labels.iter().any(|label| label == list.as_str());
    label_lists
        .iter()
        .position(is_on)
        .map_or(("Open", 0), |place| (&label_lists[place], place + 1))
}
