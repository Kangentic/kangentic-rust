use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ARROW_RIGHT;

use crate::marks::swimlane_icons::{ColumnGlyph, ColumnIcon};
use crate::pickers::glyph_picker::{GlyphPicker, GlyphPickerChoice};

#[derive(Debug, Clone, PartialEq)]
pub struct ColumnPickerChoice {
    pub value: String,
    pub name: String,
    pub color: Option<String>,
    pub icon: ColumnIcon,
}

/// A first choice that is no column, over a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeadingOption {
    pub value: String,
    pub label: String,
}

const GLYPH_SIZE: f64 = 14.0;

/// Picks one of the board's columns.
#[component]
pub fn ColumnPicker(
    value: String,
    columns: Vec<ColumnPickerChoice>,
    onchange: EventHandler<String>,
    leading_option: Option<LeadingOption>,
    #[props(into)] test_id: String,
    #[props(into)] aria_label: String,
) -> Element {
    let leading = leading_option.map(|option| GlyphPickerChoice {
        value: option.value,
        label: option.label,
        glyph: rsx! {
            LeadingGlyph {}
        },
        divider_after: true,
    });
    let columns = columns.into_iter().map(|column| GlyphPickerChoice {
        value: column.value.clone(),
        label: column.name.clone(),
        glyph: rsx! {
            ColumnChoiceGlyph { column }
        },
        divider_after: false,
    });
    let mut choices: Vec<GlyphPickerChoice> = leading.into_iter().chain(columns).collect();
    if !choices.iter().any(|choice| choice.value == value) {
        choices.push(GlyphPickerChoice {
            value: value.clone(),
            label: t!("{value} (not on this board)", value = value.as_str()),
            glyph: VNode::empty(),
            divider_after: false,
        });
    }
    rsx! {
        GlyphPicker { value, choices, onchange, test_id, aria_label, glyph_slot_width: GLYPH_SIZE }
    }
}

#[component]
fn LeadingGlyph() -> Element {
    rsx! {
        span {
            "data-testid": "column-picker-leading-glyph",
            "aria-hidden": "true",
            class: "inline-flex shrink-0 text-fg-muted",
            Icon { icon: ARROW_RIGHT, size: GLYPH_SIZE }
        }
    }
}

#[component]
fn ColumnChoiceGlyph(column: ColumnPickerChoice) -> Element {
    let color = column.color.clone().unwrap_or_default();
    rsx! {
        span {
            "data-testid": "column-picker-glyph",
            "data-color": color,
            "aria-hidden": "true",
            class: "inline-flex shrink-0",
            ColumnGlyph { column: column.icon, size: GLYPH_SIZE, color: column.color }
        }
    }
}
