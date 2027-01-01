//! What stands in for turns that are not loaded: `ConversationSkeleton.tsx`.

use dioxus::prelude::*;
use kangentic_ui_hooks::format::datetime::LocalTime;

use crate::page::tallest_window;

const ROW_HEIGHTS: [f64; 7] = [72.0, 120.0, 56.0, 96.0, 144.0, 64.0, 88.0];
const ROW_GAP_PX: f64 = 12.0;

/// As many rows as cover this height.
#[must_use]
pub fn skeleton_row_heights(cover: f64) -> Vec<f64> {
    let mut covered = 0.0;
    let heights = ROW_HEIGHTS.iter().copied().cycle();
    let still_short = |height: &f64| {
        let is_short = covered < cover;
        covered += height + ROW_GAP_PX;
        is_short
    };
    heights.take_while(still_short).collect()
}

#[component]
pub fn ConversationSkeleton(
    /// The time it stands for, in milliseconds since 1970.
    label_ts: Option<f64>,
    #[props(default)] class: String,
    style: Option<String>,
) -> Element {
    rsx! {
        div {
            class: "flex flex-col gap-3 overflow-hidden bg-surface p-3 {class}",
            style,
            "data-testid": "conversation-skeleton",
            if let Some(label_ts) = label_ts {
                div {
                    class: "self-center rounded-md border border-edge bg-surface-raised px-2 py-1 text-[11px] text-fg",
                    "data-testid": "conversation-skeleton-label",
                    {LocalTime::now().format_month_day_time(label_ts)}
                }
            }
            for height in skeleton_row_heights(tallest_window()) {
                div {
                    class: "flex-shrink-0 rounded-lg border border-edge bg-fg/[0.05]",
                    style: "height:{height}px",
                }
            }
        }
    }
}
