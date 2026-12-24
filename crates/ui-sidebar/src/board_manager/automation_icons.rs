use dioxus::prelude::*;
use kangentic_shared_content::automations::describe::{AutomationRowMark, AutomationRowMarkKind};
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    BELL, BOT, CLOCK, COLUMNS_3_COG, CORNER_DOWN_LEFT, FUNNEL, IconData, MESSAGE_SQUARE, REPEAT,
    SQUARE_ARROW_RIGHT, SQUARE_TERMINAL, WEBHOOK,
};

/// The icon the manifest names for a type or for an option of a field. One it does not know is that of the
/// automations.
#[must_use]
pub fn automation_icon(name: &str) -> IconData {
    match name {
        "message-square" => MESSAGE_SQUARE,
        "square-terminal" => SQUARE_TERMINAL,
        "webhook" => WEBHOOK,
        "bell" => BELL,
        "square-arrow-right" => SQUARE_ARROW_RIGHT,
        "bot" => BOT,
        "corner-down-left" => CORNER_DOWN_LEFT,
        "clock" => CLOCK,
        _ => COLUMNS_3_COG,
    }
}

#[component]
pub fn AutomationIcon(
    #[props(into)] name: String,
    #[props(default = 24.0)] size: f64,
    #[props(default = 2.0)] stroke_width: f64,
    #[props(default)] class: String,
) -> Element {
    rsx! {
        Icon {
            icon: automation_icon(&name),
            size,
            stroke_width,
            class,
        }
    }
}

const fn mark_icon(kind: AutomationRowMarkKind) -> IconData {
    match kind {
        AutomationRowMarkKind::Condition => FUNNEL,
        AutomationRowMarkKind::Frequency => REPEAT,
        AutomationRowMarkKind::Delivery => CLOCK,
        AutomationRowMarkKind::Message => MESSAGE_SQUARE,
    }
}

/// The options of a row that are on, after its name. The tip of each has its value.
#[component]
pub fn AutomationMarks(marks: Vec<AutomationRowMark>) -> Element {
    rsx! {
        for mark in marks {
            Tooltip {
                key: "{mark.kind.as_str()}",
                label: mark.label.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        "data-testid": "column-automation-{mark.kind.as_str()}-mark",
                        role: "img",
                        "aria-label": mark.label.clone(),
                        class: "flex shrink-0 items-center gap-0.5 text-fg-muted",
                        ..tip,
                        Icon { icon: mark_icon(mark.kind), size: 12.0 }
                        if let Some(count) = mark.count {
                            span {
                                "data-testid": "column-automation-frequency-count",
                                class: "text-xs tabular-nums",
                                "{count}"
                            }
                        }
                    }
                },
            }
        }
    }
}
