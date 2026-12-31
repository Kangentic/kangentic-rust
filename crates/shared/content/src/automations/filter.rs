//! `src/shared/automations/automation-filter.ts`: a row's Task lines, the priorities and labels a task has to
//! have or must not have.
//!
//! The database holds a priority as its number, and `kangentic.json` as the name of its level.

use kangentic_shared_types::{
    AppConfigBacklogPriority, AutomationTaskFilter, BoardAutomationFilter, BoardFilterList,
    BoardFilterListObject, DefaultPriority, Number, TaskFilterList,
};
use serde::Serialize;
use serde_json::Value;

use crate::js;
use kangentic_shared_types::text_enum;

/// One of the project's priority levels. Its number is its place in the list.
pub trait PriorityLevelName {
    fn label(&self) -> &str;
}

impl PriorityLevelName for DefaultPriority {
    fn label(&self) -> &str {
        self.label
    }
}

impl PriorityLevelName for AppConfigBacklogPriority {
    fn label(&self) -> &str {
        &self.label
    }
}

impl PriorityLevelName for &str {
    fn label(&self) -> &str {
        self
    }
}

/// The level with this number.
pub(crate) fn level_label<Level: PriorityLevelName>(
    priority_levels: &[Level],
    level: Number,
) -> Option<&str> {
    let index = usize::try_from(level.as_i64()?).ok()?;
    priority_levels.get(index).map(PriorityLevelName::label)
}

text_enum! {
    /// Whether a list names what a task has to have or what it must not have. `TASK_FILTER_MODES` is
    /// [`TaskFilterMode::ALL`].
    pub enum TaskFilterMode {
        With = "with",
        Without = "without",
    }
}

/// `emptyFilterList`.
#[must_use]
pub const fn empty_filter_list<Entry>() -> TaskFilterList<Entry> {
    TaskFilterList {
        with: Vec::new(),
        without: Vec::new(),
    }
}

/// Whole levels from zero up, each once, the lowest first.
fn normalize_levels(values: impl Iterator<Item = f64>) -> Vec<Number> {
    let mut levels: Vec<Number> = Vec::new();
    for level in values {
        // An infinity has no whole part of its own, so it is no whole number here either. `parse_json` reads
        // one as `f64::MAX`.
        let is_whole = level.fract() == 0.0 && level != f64::MAX;
        if is_whole && level >= 0.0 && !levels.contains(&level.into()) {
            levels.push(level.into());
        }
    }
    levels.sort_by(|first, second| first.get().total_cmp(&second.get()));
    levels
}

/// Trimmed labels, each once, in their order.
fn normalize_labels<'labels>(values: impl Iterator<Item = &'labels str>) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for label in values.map(js::trim) {
        if !label.is_empty() && !labels.iter().any(|kept| kept == label) {
            labels.push(label.to_owned());
        }
    }
    labels
}

fn unless_empty(filter: AutomationTaskFilter) -> Option<AutomationTaskFilter> {
    let AutomationTaskFilter { priorities, labels } = &filter;
    let has_lines = !(priorities.with.is_empty()
        && priorities.without.is_empty()
        && labels.with.is_empty()
        && labels.without.is_empty());
    has_lines.then_some(filter)
}

/// The filter with its lists cleaned, or `None` when it asks for nothing.
#[must_use]
pub fn normalize_task_filter(
    filter: Option<&AutomationTaskFilter>,
) -> Option<AutomationTaskFilter> {
    let AutomationTaskFilter { priorities, labels } = filter?;
    let levels = |list: &[Number]| normalize_levels(list.iter().map(|level| level.get()));
    let names = |list: &[String]| normalize_labels(list.iter().map(String::as_str));
    unless_empty(AutomationTaskFilter {
        priorities: TaskFilterList {
            with: levels(&priorities.with),
            without: levels(&priorities.without),
        },
        labels: TaskFilterList {
            with: names(&labels.with),
            without: names(&labels.without),
        },
    })
}

/// [`normalize_task_filter`] for JSON of any shape. A bare list, which older builds stored, is a With list,
/// and an entry of the wrong type is dropped.
#[must_use]
pub fn normalize_task_filter_json(filter: &Value) -> Option<AutomationTaskFilter> {
    let lists_of = |kind: &str| -> [&[Value]; 2] {
        let list_at = |mode: &str| {
            let list = filter.get(kind).and_then(|lists| lists.get(mode));
            list.and_then(Value::as_array)
                .map_or(&[] as &[Value], Vec::as_slice)
        };
        match filter.get(kind) {
            Some(Value::Array(with)) => [with, &[]],
            _ => [list_at("with"), list_at("without")],
        }
    };
    let [with_levels, without_levels] =
        lists_of("priorities").map(|list| normalize_levels(list.iter().filter_map(Value::as_f64)));
    let [with_labels, without_labels] =
        lists_of("labels").map(|list| normalize_labels(list.iter().filter_map(Value::as_str)));
    unless_empty(AutomationTaskFilter {
        priorities: TaskFilterList {
            with: with_levels,
            without: without_levels,
        },
        labels: TaskFilterList {
            with: with_labels,
            without: without_labels,
        },
    })
}

/// Whether a row's filter asks for anything.
#[must_use]
pub fn has_task_filter(filter: Option<&AutomationTaskFilter>) -> bool {
    normalize_task_filter(filter).is_some()
}

/// Whether the row runs for a task with this priority and these labels.
#[must_use]
pub fn matches_task_filter(
    filter: Option<&AutomationTaskFilter>,
    priority: Number,
    task_labels: &[String],
) -> bool {
    let Some(AutomationTaskFilter { priorities, labels }) = normalize_task_filter(filter) else {
        return true;
    };
    let has_any = |wanted: &[String]| wanted.iter().any(|label| task_labels.contains(label));
    (priorities.with.is_empty() || priorities.with.contains(&priority))
        && !priorities.without.contains(&priority)
        && (labels.with.is_empty() || has_any(&labels.with))
        && !has_any(&labels.without)
}

/// The filter as the database stores it.
#[must_use]
pub fn task_filter_to_json(filter: Option<&AutomationTaskFilter>) -> Option<String> {
    serde_json::to_string(&normalize_task_filter(filter)?).ok()
}

/// The filter the database has. A text that is no filter reads as none.
#[must_use]
pub fn task_filter_from_json(json: Option<&str>) -> Option<AutomationTaskFilter> {
    normalize_task_filter_json(&js::parse_json(json?)?)
}

fn level_names<Level: PriorityLevelName>(
    levels: &[Number],
    priority_levels: &[Level],
) -> Vec<String> {
    levels
        .iter()
        .filter_map(|level| level_label(priority_levels, *level))
        .filter(|name| !js::trim(name).is_empty())
        .map(str::to_owned)
        .collect()
}

/// A list with only With values is written bare, which every format version reads.
fn board_list(with: Vec<String>, without: Vec<String>) -> Option<BoardFilterList> {
    let filled = |list: Vec<String>| (!list.is_empty()).then_some(list);
    if without.is_empty() {
        return filled(with).map(BoardFilterList::List);
    }
    Some(BoardFilterList::BoardFilterListObject(
        BoardFilterListObject {
            with: filled(with),
            without: Some(without),
        },
    ))
}

/// The filter as `kangentic.json` has it. A level the project does not have is left out.
#[must_use]
pub fn task_filter_to_board<Level: PriorityLevelName>(
    filter: Option<&AutomationTaskFilter>,
    priority_levels: &[Level],
) -> Option<BoardAutomationFilter> {
    let AutomationTaskFilter { priorities, labels } = normalize_task_filter(filter)?;
    let board = BoardAutomationFilter {
        priorities: board_list(
            level_names(&priorities.with, priority_levels),
            level_names(&priorities.without, priority_levels),
        ),
        labels: board_list(labels.with, labels.without),
    };
    (board.priorities.is_some() || board.labels.is_some()).then_some(board)
}

/// Whether a filter in the file is written with `with` and `without`, which needs a newer format version.
#[must_use]
pub fn board_filter_uses_modes(filter: &Value) -> bool {
    ["priorities", "labels"]
        .iter()
        .any(|kind| filter.get(kind).is_some_and(|list| !list.is_array()))
}

/// What reading a filter out of `kangentic.json` or a tool call gave.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardFilterReadResult {
    pub filter: Option<AutomationTaskFilter>,
    /// The names no level of the project has.
    pub unknown_priorities: Vec<String>,
    /// Whether it had another shape than [`BOARD_FILTER_SHAPE`].
    pub malformed: bool,
}

/// The shape a filter has in the file, for a warning.
pub const BOARD_FILTER_SHAPE: &str = r#"{ "priorities": [...], "labels": [...] }, each a list or { "with": [...], "without": [...] }"#;

/// What to tell an agent whose filter could not be read, or `None` when it could.
#[must_use]
pub fn task_filter_read_problem<Level: PriorityLevelName>(
    read: &BoardFilterReadResult,
    priority_levels: &[Level],
    field: &str,
) -> Option<String> {
    if read.malformed {
        return Some(format!(
            "{field} must be {{ \"priorities\": ..., \"labels\": ... }} (either may be left out), each a list (the \
             task has any of them) or {{ \"with\": [...], \"without\": [...] }} (without: it has none of them), or \
             null for every task."
        ));
    }
    if read.unknown_priorities.is_empty() {
        return None;
    }
    let unknown: Vec<String> = read
        .unknown_priorities
        .iter()
        .map(|name| Value::from(name.as_str()).to_string())
        .collect();
    let known: Vec<&str> = priority_levels
        .iter()
        .map(PriorityLevelName::label)
        .collect();
    Some(format!(
        "{field}.priorities has {}, which is not one of this project's priority levels ({}).",
        unknown.join(", "),
        known.join(", ")
    ))
}

fn string_list(value: &Value) -> Option<Vec<&str>> {
    value.as_array()?.iter().map(Value::as_str).collect()
}

/// The With and Without values of one kind, or `None` for another shape.
fn read_board_list(value: Option<&Value>) -> Option<[Vec<&str>; 2]> {
    let Some(value) = value else {
        return Some([Vec::new(), Vec::new()]);
    };
    if value.is_array() {
        return Some([string_list(value)?, Vec::new()]);
    }
    let lists = value.as_object()?;
    if lists.keys().any(|key| key != "with" && key != "without") {
        return None;
    }
    let list_at = |mode: &str| match lists.get(mode) {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(list) => string_list(list),
    };
    Some([list_at("with")?, list_at("without")?])
}

/// Reads a filter as `kangentic.json` has it. `None` is a missing one.
#[must_use]
pub fn task_filter_from_board<Level: PriorityLevelName>(
    value: Option<&Value>,
    priority_levels: &[Level],
) -> BoardFilterReadResult {
    let value = match value {
        None | Some(Value::Null) => return BoardFilterReadResult::default(),
        Some(value) => value,
    };
    let lists = value
        .as_object()
        .filter(|filter| {
            filter
                .keys()
                .all(|key| key == "priorities" || key == "labels")
        })
        .and_then(|filter| {
            let priorities = read_board_list(filter.get("priorities"))?;
            Some((priorities, read_board_list(filter.get("labels"))?))
        });
    let Some((priority_names, labels)) = lists else {
        return BoardFilterReadResult {
            malformed: true,
            ..BoardFilterReadResult::default()
        };
    };
    let mut unknown_priorities = Vec::new();
    let [with_levels, without_levels] = priority_names.map(|names| {
        let mut levels = Vec::new();
        for name in names {
            match priority_level_index(name, priority_levels) {
                Some(level) => levels.push(level as f64),
                None => unknown_priorities.push(name.to_owned()),
            }
        }
        normalize_levels(levels.into_iter())
    });
    let [with_labels, without_labels] = labels.map(|labels| normalize_labels(labels.into_iter()));
    BoardFilterReadResult {
        filter: unless_empty(AutomationTaskFilter {
            priorities: TaskFilterList {
                with: with_levels,
                without: without_levels,
            },
            labels: TaskFilterList {
                with: with_labels,
                without: without_labels,
            },
        }),
        unknown_priorities,
        malformed: false,
    }
}

/// The level with this name, in any case and with any spaces around it.
#[must_use]
pub fn priority_level_index<Level: PriorityLevelName>(
    name: &str,
    priority_levels: &[Level],
) -> Option<usize> {
    let key_of = |name: &str| js::trim(name).to_lowercase();
    let key = key_of(name);
    if key.is_empty() {
        return None;
    }
    priority_levels
        .iter()
        .position(|level| key_of(level.label()) == key)
}

/// The filter after the project's levels changed. `new_level` gives the new number of an old one, or `None`
/// to keep it.
#[must_use]
pub fn remap_task_filter_priorities(
    filter: Option<&AutomationTaskFilter>,
    new_level: impl Fn(Number) -> Option<Number>,
) -> Option<AutomationTaskFilter> {
    let mut remapped = normalize_task_filter(filter)?;
    let lists = [
        &mut remapped.priorities.with,
        &mut remapped.priorities.without,
    ];
    for level in lists.into_iter().flatten() {
        *level = new_level(*level).unwrap_or(*level);
    }
    normalize_task_filter(Some(&remapped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use indexmap::IndexMap;
    use kangentic_port_fixtures::load;
    use kangentic_shared_types::DEFAULT_PRIORITY_CONFIG;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");
    const LEVELS: &[DefaultPriority] = &DEFAULT_PRIORITY_CONFIG;

    #[test]
    fn cleans_a_filter() {
        for case in load(CRATE, "normalize-task-filter") {
            let normalized = normalize_task_filter_json(&case.argument::<Value>(0));
            case.assert_returns(&(
                &normalized,
                task_filter_to_json(normalized.as_ref()),
                task_filter_to_board(normalized.as_ref(), LEVELS),
                has_task_filter(normalized.as_ref()),
            ));
            assert_eq!(normalize_task_filter(normalized.as_ref()), normalized);
        }
        assert_eq!(
            empty_filter_list::<Number>(),
            TaskFilterList {
                with: vec![],
                without: vec![]
            }
        );
    }

    #[test]
    fn matches_a_task() {
        for case in load(CRATE, "matches-task-filter") {
            let filter = normalize_task_filter_json(&case.argument::<Value>(0));
            let labels: Option<Vec<String>> = case.argument(2);
            let matched = matches_task_filter(
                filter.as_ref(),
                case.argument(1),
                labels.as_deref().unwrap_or_default(),
            );
            case.assert_returns(&matched);
        }
    }

    #[test]
    fn reads_a_stored_filter() {
        for case in load(CRATE, "task-filter-from-json") {
            let json: Option<String> = case.argument(0);
            case.assert_returns(&task_filter_from_json(json.as_deref()));
        }
    }

    #[test]
    fn reads_a_filter_in_the_file() {
        for case in load(CRATE, "task-filter-from-board") {
            let value: Value = case.argument(0);
            let read = task_filter_from_board(Some(&value), LEVELS);
            let problem = task_filter_read_problem(&read, LEVELS, "filter");
            case.assert_returns(&(read, problem, board_filter_uses_modes(&value)));
        }
        for case in load(CRATE, "missing-board-filter") {
            case.assert_returns(&task_filter_from_board(None, LEVELS));
        }
    }

    #[test]
    fn writes_a_filter_for_the_file() {
        for case in load(CRATE, "task-filter-to-board") {
            let filter: AutomationTaskFilter = case.argument(0);
            let labels: Vec<String> = case.argument(1);
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            case.assert_returns(&task_filter_to_board(Some(&filter), &labels));
        }
        for case in load(CRATE, "task-filter-modes") {
            case.assert_returns(&TaskFilterMode::ALL);
        }
    }

    #[test]
    fn names_a_level() {
        for case in load(CRATE, "priority-level-index") {
            let labels: Vec<String> = case.argument(1);
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            case.assert_returns(&priority_level_index(&case.argument::<String>(0), &labels));
        }
        for case in load(CRATE, "board-filter-shape") {
            case.assert_returns(&BOARD_FILTER_SHAPE);
        }
    }

    #[test]
    fn follows_the_levels() {
        for case in load(CRATE, "remap-task-filter") {
            let filter = normalize_task_filter_json(&case.argument::<Value>(0));
            let mapping: IndexMap<String, Number> = case.argument(1);
            let remapped = remap_task_filter_priorities(filter.as_ref(), |level| {
                mapping.get(&level.to_string()).copied()
            });
            case.assert_returns(&remapped);
        }
    }
}
