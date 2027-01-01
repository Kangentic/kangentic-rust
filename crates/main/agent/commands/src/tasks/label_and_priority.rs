//! The labels and the priority a tool is given: `label-and-priority.ts`.

use indexmap::IndexMap;
use kangentic_agent_common::shared::priority_scale::priority_scale_from;
use kangentic_shared_content::board::label_palette::is_hex_label_color;
use kangentic_shared_domain::js::in_property_order;
use kangentic_shared_types::{AppConfigBacklogPriority, Number};
use serde_json::{Map, Value};

use crate::context::CommandContext;
use crate::error::{Result, decline};

pub(crate) const LABELS_NOT_A_LIST: &str =
    "labels must be a list of names or { name, color } entries.";

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LabelEntries {
    pub(crate) names: Vec<String>,
    /// The labels that came with a color.
    pub(crate) colors: IndexMap<String, String>,
}

/// `isLabelListOrAbsent`, and the list. `None` when there is none.
pub(crate) fn label_list(raw: Option<&Value>) -> Result<Option<&[Value]>> {
    match raw {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(entries)) => Ok(Some(entries)),
        Some(_) => decline(LABELS_NOT_A_LIST),
    }
}

/// `splitLabelEntries`. An entry that is neither a name nor has one is left out.
pub(crate) fn split_label_entries(entries: &[Value]) -> LabelEntries {
    let mut split = LabelEntries::default();
    for entry in entries {
        if let Value::String(name) = entry {
            split.names.push(name.clone());
            continue;
        }
        let Some(name) = entry
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        split.names.push(name.to_owned());
        if let Some(color) = entry
            .get("color")
            .and_then(Value::as_str)
            .filter(|color| is_hex_label_color(color))
        {
            split.colors.insert(name.to_owned(), color.to_owned());
        }
    }
    split
}

/// Keeps the colors that labels came with, in the order an object of the original has them: a label named `7` is
/// first.
pub(crate) fn keep_label_colors(context: &CommandContext, colors: IndexMap<String, String>) {
    if colors.is_empty() {
        return;
    }
    let colors: Map<String, Value> = colors
        .into_iter()
        .map(|(name, color)| (name, color.into()))
        .collect();
    let in_order = in_property_order(&colors).into_iter();
    let in_order =
        in_order.filter_map(|(name, color)| Some((name.clone(), color.as_str()?.to_owned())));
    context
        .app
        .task_changes
        .label_colors_changed(&in_order.collect());
}

/// `priorityScaleOf`: the project's priorities, or the ones a new project has.
pub(crate) fn priority_scale_of(context: &CommandContext) -> Vec<AppConfigBacklogPriority> {
    let display = context.app.settings.backlog_display();
    priority_scale_from(Some(&display.priorities)).into_owned()
}

/// `labelColorsOf`
pub(crate) fn label_colors_of(context: &CommandContext) -> IndexMap<String, String> {
    context.app.settings.backlog_display().label_colors
}

/// `priorityName`
pub(crate) fn priority_name(index: Number, scale: &[AppConfigBacklogPriority]) -> String {
    let entry = index
        .as_i64()
        .and_then(|index| scale.get(usize::try_from(index).ok()?));
    entry.map_or_else(|| format!("P{index}"), |entry| entry.label.clone())
}

/// `describePriorityScale`: `0 None, 1 Low`
pub(crate) fn describe_priority_scale(scale: &[AppConfigBacklogPriority]) -> String {
    let entries = scale.iter().enumerate();
    let described: Vec<String> = entries
        .map(|(index, entry)| format!("{index} {}", entry.label))
        .collect();
    described.join(", ")
}

/// `priorityScaleError`, and the priority when there is none.
pub(crate) fn checked_priority(
    priority: Option<&Value>,
    scale: &[AppConfigBacklogPriority],
) -> Result<Number> {
    let given = priority.and_then(Value::as_f64).map(Number::new);
    let on_scale = |number: &Number| {
        number
            .as_i64()
            .and_then(|index| usize::try_from(index).ok())
            .is_some_and(|index| index < scale.len())
    };
    match given.filter(on_scale) {
        Some(number) => Ok(number),
        None => decline(format!(
            "Priority must be 0-{} on this project's scale: {}.",
            scale.len() - 1,
            describe_priority_scale(scale)
        )),
    }
}
