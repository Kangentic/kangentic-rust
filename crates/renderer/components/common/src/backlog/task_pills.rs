use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;

use super::priority_badge::{PriorityBadge, PriorityBadgeVariant};
use crate::badges::pill::{LabelPillSize, label_pill_items};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskPillsSize {
    #[default]
    Default,
    Card,
}

/// A task's priority and its labels in one row that wraps, or nothing when it has neither.
#[component]
pub fn TaskPills(
    #[props(default)] priority: i64,
    labels: Vec<String>,
    /// Shared by the parts of a card. Each card copies the map out of the settings.
    #[props(into)]
    label_colors: Rc<IndexMap<String, String>>,
    #[props(default)] size: TaskPillsSize,
    #[props(default)] class: String,
) -> Element {
    if priority == 0 && labels.is_empty() {
        return VNode::empty();
    }
    let (gap, size) = match size {
        TaskPillsSize::Card => ("gap-1.5", LabelPillSize::Card),
        TaskPillsSize::Default => ("gap-1", LabelPillSize::Sm),
    };
    rsx! {
        div { class: "flex flex-wrap {gap} {class}", "data-testid": "task-pills",
            if priority != 0 {
                PriorityBadge { priority, variant: PriorityBadgeVariant::Bare }
            }
            {label_pill_items(labels, &label_colors, size)}
        }
    }
}
