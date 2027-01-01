//! What a session does, in one cell of a table.

use dioxus::prelude::*;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CLOCK};
use kangentic_ui_utils_board::format::format_session::format_coarse_duration;

use crate::activity::activity_line::{
    ActivityLine, ActivityLineMark, activity_line_mark_class, activity_line_text_class,
};

/// A tip that says more than the whole text.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityCellTip {
    pub label: String,
    pub rows: Vec<TooltipRow>,
}

#[component]
pub fn ActivityCellContent(
    line: ActivityLine,
    /// In milliseconds.
    now: f64,
    tip: Option<ActivityCellTip>,
    test_id: Option<String>,
    #[props(default = true)] show_mark: bool,
) -> Element {
    let text_element = use_element_ref();
    let mut is_cut = use_signal(|| false);
    let measure = use_callback({
        let text_element = text_element.clone();
        move |()| {
            let cut = text_element
                .get()
                .map(|text| text.scroll_width() > text.client_width());
            if let Some(cut) = cut.filter(|cut| *cut != *is_cut.peek()) {
                is_cut.set(cut);
            }
        }
    });
    let chip = line
        .wait_since
        .and_then(|since| format_coarse_duration(now - since));
    let opens = tip.is_some() || is_cut() || line.tip_text != line.text;
    let (label, rows) = match tip {
        Some(tip) => (tip.label, tip.rows),
        None => (line.tip_text.clone(), Vec::new()),
    };
    rsx! {
        Tooltip {
            label,
            rows,
            enabled: opens,
            draw: move |tip: Vec<Attribute>| {
                let text_element = text_element.clone();
                let text_class = activity_line_text_class(line.tone);
                let glyph = match line.mark {
                    ActivityLineMark::Finished => rsx! {
                        Icon { icon: CHECK, size: 14.0, class: "text-fg-disabled", label: line.text.clone() }
                    },
                    ActivityLineMark::Mark(mark) => rsx! {
                        ActivityMark {
                            mark,
                            size: 16.0,
                            class: activity_line_mark_class(line.tone),
                            label: line.text.clone(),
                        }
                    },
                };
                // The original measures on `pointerenter`, which the tip already listens to on this element.
                rsx! {
                    span {
                        class: "flex min-w-0 items-center gap-1.5",
                        "data-testid": test_id.clone(),
                        "data-activity-state": line.state.as_str(),
                        onmouseover: move |_| measure.call(()),
                        onfocus: move |_| measure.call(()),
                        ..tip,
                        if show_mark {
                            IconSlot { size: 16.0, class: "shrink-0", {glyph} }
                        }
                        span {
                            class: "min-w-0 truncate select-text {text_class}",
                            onmounted: move |event| text_element.keep(&event),
                            {line.text.clone()}
                        }
                        if let Some(chip) = chip.clone() {
                            span {
                                class: "inline-flex h-5 shrink-0 items-center gap-1 rounded-full border px-1.5 text-xs tabular-nums text-attention",
                                border_color: "color-mix(in srgb, currentColor 40%, transparent)",
                                "data-testid": "activity-wait-chip",
                                Icon { icon: CLOCK, size: 12.0 }
                                {chip}
                            }
                        }
                    }
                }
            },
        }
    }
}
