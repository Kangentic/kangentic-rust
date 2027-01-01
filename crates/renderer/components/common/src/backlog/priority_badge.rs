use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::AppConfigBacklogPriority;

use super::priority_labels::display_priority_label;
use super::priority_meter::PriorityMeter;
use crate::Tooltip;
use crate::badges::pill::{Pill, PillSize, tinted_pill_style};
use crate::outside::use_outside;

const PRIORITY_PILL_PADDING_X_PX: f64 = 8.0;
/// What a priority's pill has around its meter: the padding and the border on both sides.
pub const PRIORITY_PILL_CHROME_PX: f64 = 2.0 * (PRIORITY_PILL_PADDING_X_PX + 1.0);
const PRIORITY_MARK_GAP_PX: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PriorityBadgeVariant {
    #[default]
    Pill,
    /// The meter alone, as tall as the pills beside it.
    Bare,
    /// The meter alone, in a line of text.
    Inline,
}

/// The entry of a level, or a gray one for a level past the end of the scale.
fn entry_of(priorities: &[AppConfigBacklogPriority], priority: i64) -> AppConfigBacklogPriority {
    let entry = usize::try_from(priority)
        .ok()
        .and_then(|index| priorities.get(index));
    entry.cloned().unwrap_or_else(|| AppConfigBacklogPriority {
        label: format!("P{priority}"),
        color: "#6b7280".to_owned(),
    })
}

/// A priority. Nothing for "None", unless `show_none`.
#[component]
pub fn PriorityBadge(
    priority: i64,
    #[props(default)] show_none: bool,
    #[props(default)] variant: PriorityBadgeVariant,
) -> Element {
    let priorities = use_outside().priorities();
    if priority == 0 && !show_none {
        return VNode::empty();
    }
    let entry = entry_of(&priorities, priority);
    let label = display_priority_label(&entry.label);
    let accessible_name = t!("Priority: {label}", label = label.as_str());
    let level_count = priorities.len();
    rsx! {
        Tooltip {
            label,
            describe: false,
            trigger_name: accessible_name.clone(),
            draw: move |tip: Vec<Attribute>| {
                let meter = rsx! {
                    PriorityMeter { level: priority, level_count, color: entry.color.clone() }
                };
                if variant == PriorityBadgeVariant::Pill {
                    let color = tinted_pill_style(&entry.color);
                    return rsx! {
                        Pill {
                            size: PillSize::Sm,
                            class: "border",
                            role: "img",
                            "aria-label": accessible_name.clone(),
                            style: "{color};padding-left:{PRIORITY_PILL_PADDING_X_PX}px;padding-right:{PRIORITY_PILL_PADDING_X_PX}px",
                            "data-testid": "priority-pill",
                            attributes: tip,
                            {meter}
                        }
                    };
                }
                let is_bare = variant == PriorityBadgeVariant::Bare;
                let height = if is_bare { "min-h-6" } else { "" };
                rsx! {
                    span {
                        class: "inline-flex shrink-0 items-center {height}",
                        role: "img",
                        "aria-label": accessible_name.clone(),
                        style: if is_bare { "padding-right:{PRIORITY_MARK_GAP_PX}px" },
                        "data-testid": "priority-pill",
                        "data-variant": if is_bare { "bare" } else { "inline" },
                        ..tip,
                        {meter}
                    }
                }
            },
        }
    }
}
