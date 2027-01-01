use dioxus::prelude::*;
use kangentic_i18n::t;

use crate::backlog::priority_labels::display_priority_label;
use crate::backlog::priority_meter::{PriorityMeter, priority_meter_width};
use crate::fields::field::Field;
use crate::fields::label_input::LabelInput;
use crate::outside::use_outside;
use crate::pickers::glyph_picker::{GlyphPicker, GlyphPickerChoice};

/// The priority and the labels of a task, side by side in a form.
#[component]
pub fn PriorityLabelsRow(
    priority: i64,
    onprioritychange: EventHandler<i64>,
    labels: Vec<String>,
    onlabelschange: EventHandler<Vec<String>>,
    #[props(into)] test_id_prefix: String,
) -> Element {
    let outside = use_outside();
    let priorities = outside.priorities();
    let level_count = priorities.len();
    let choice = |(index, entry): (usize, &kangentic_shared_types::AppConfigBacklogPriority)| {
        let level = i64::try_from(index).unwrap_or_default();
        GlyphPickerChoice {
            value: index.to_string(),
            label: display_priority_label(&entry.label),
            glyph: rsx! { PriorityMeter { level, level_count, color: entry.color.clone() } },
            divider_after: false,
        }
    };
    let choices: Vec<GlyphPickerChoice> = priorities.iter().enumerate().map(choice).collect();
    rsx! {
        div { class: "flex gap-3",
            Field { label: rsx! { {t!("Priority")} }, class: "flex-1 min-w-0",
                GlyphPicker {
                    value: priority.to_string(),
                    choices,
                    onchange: move |next: String| {
                        if let Ok(next) = next.parse() {
                            onprioritychange.call(next);
                        }
                    },
                    test_id: "{test_id_prefix}priority",
                    aria_label: t!("Priority"),
                    glyph_slot_width: priority_meter_width(level_count, outside.device_pixel_ratio()),
                }
            }
            Field { label: rsx! { {t!("Labels")} }, class: "flex-1 min-w-0",
                LabelInput {
                    labels,
                    onchange: onlabelschange,
                    label_colors: outside.label_colors(),
                    all_existing_labels: outside.all_existing_labels(),
                    test_id: "{test_id_prefix}labels",
                }
            }
        }
    }
}
