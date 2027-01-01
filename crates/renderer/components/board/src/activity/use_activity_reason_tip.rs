//! The tip of the mark that shows what an agent does.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::ActivityReason;

use crate::activity::activity_reason_text::format_activity_reason_text;
use crate::activity::activity_reason_tooltip::activity_reason_icon;
use crate::activity::agent_wait::is_stopped_reason;
use crate::board_page::use_board_page;

/// How often the time of a wait moves on.
const WAIT_ELAPSED_TICK_MS: u32 = 1000;

#[derive(Clone, PartialEq)]
pub struct ActivityReasonTip {
    /// Empty when the mark says it all.
    pub tip_text: String,
    pub icon: Option<Element>,
    /// What a screen reader calls the mark.
    pub accessible_name: String,
}

#[must_use]
pub fn use_activity_reason_tip(
    reason: Option<&ActivityReason>,
    is_idle: bool,
    is_thinking: bool,
) -> ActivityReasonTip {
    let others = &use_board_page().others;
    let stopped = is_stopped_reason(reason);
    let now = others.use_now(
        WAIT_ELAPSED_TICK_MS,
        is_idle && reason.is_some() && !stopped,
    );
    let reason_text = reason.map_or_else(String::new, |reason| {
        let mut time = others.local_time();
        time.now = now;
        format_activity_reason_text(reason, &time)
    });
    let tip_text = if stopped {
        String::new()
    } else {
        reason_text.clone()
    };
    let accessible_name = if !reason_text.is_empty() {
        reason_text
    } else if is_thinking {
        t!("Thinking", context: "Agent status")
    } else {
        t!("Idle", context: "Agent status")
    };
    ActivityReasonTip {
        icon: reason
            .filter(|_| !tip_text.is_empty())
            .map(activity_reason_icon),
        tip_text,
        accessible_name,
    }
}
