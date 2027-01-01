//! Why an agent works or waits, as an icon and a text.

use dioxus::prelude::*;
use kangentic_shared_types::{ActivityReason, ActivityState};
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{IconData, ORBIT, TERMINAL, WRENCH};

use crate::activity::activity_reason_text::format_activity_reason_text;
use crate::activity::agent_wait::{agent_activity_mark, wait_mark_for_reason};
use crate::board_page::use_board_page;

enum Glyph {
    Mark(ActivityMarkName),
    Icon(IconData),
}

impl Glyph {
    /// The glyph of a reason, and its color beside the text.
    fn of(reason: &ActivityReason) -> (Self, &'static str) {
        match reason {
            ActivityReason::Idle { .. } => {
                let mark = agent_activity_mark(Some(ActivityState::Idle), Some(reason));
                (Self::Mark(mark), "text-attention")
            }
            ActivityReason::Permission { wait_kind, .. } => {
                let mark = wait_mark_for_reason(wait_kind.as_ref());
                (Self::Mark(mark), "text-attention")
            }
            ActivityReason::Tool { .. } => (Self::Icon(WRENCH), "text-blue-400"),
            ActivityReason::Subagent { .. } => (Self::Icon(ORBIT), "text-purple-400"),
            ActivityReason::BackgroundShell { .. } => (Self::Icon(TERMINAL), "text-active"),
            ActivityReason::TurnActive => {
                (Self::Mark(ActivityMarkName::AgentWorking), "text-active")
            }
        }
    }

    fn draw(self, class: &'static str) -> Element {
        match self {
            Self::Mark(mark) => rsx! {
                ActivityMark { mark, size: 12.0, class }
            },
            Self::Icon(icon) => rsx! {
                Icon { icon, size: 12.0, class }
            },
        }
    }
}

/// `activityReasonIcon`
pub fn activity_reason_icon(reason: &ActivityReason) -> Element {
    Glyph::of(reason).0.draw("")
}

#[component]
pub fn ActivityReasonTooltip(
    reason: ActivityReason,
    /// In milliseconds.
    now: f64,
) -> Element {
    let mut time = use_board_page().others.local_time();
    time.now = now;
    let label = format_activity_reason_text(&reason, &time);
    let (glyph, tone) = Glyph::of(&reason);
    rsx! {
        span { class: "inline-flex items-center gap-1.5 text-xs text-fg-faint",
            {glyph.draw(tone)}
            span { {label} }
        }
    }
}
