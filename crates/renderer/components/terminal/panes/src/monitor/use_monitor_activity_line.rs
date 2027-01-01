//! What a row of the monitor says its session does. The table, the list and the tip of a card's mark all ask here.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{ActivityReason, MonitorSessionRow};
use kangentic_ui_board::activity::activity_line::{ActivityLine, activity_line};
use kangentic_ui_common::page::Timeout;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_followed;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_board::board::activity_reason_start::{
    REASON_SETTLE_MS, SettledReasonStarts,
};

use crate::monitor::monitor_view_model::monitor_line_input;
use crate::terminals_page::use_terminals_page;

/// Since when a session has its reason, and whether that is long enough to name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReasonStart {
    started_at: Option<i64>,
    settled: bool,
}

/// `useReasonStart`. The component is drawn once more when the reason has lasted long enough.
fn use_reason_start(session_id: &str, reason: Option<&ActivityReason>) -> ReasonStart {
    let page = use_terminals_page();
    let started_at = page.reasons().peek_reason_start(session_id, reason);
    let mut settled = use_signal(SettledReasonStarts::default);
    let screens = Screens::here();
    use_effect_on(started_at, move |started_at| {
        let started_at = (*started_at)?;
        let now = page.window.now();
        let wait = (started_at + REASON_SETTLE_MS - now).max(0);
        // A start in the future is one of a clock that was set back.
        let wait = i32::try_from(wait).unwrap_or(i32::MAX);
        Timeout::new(wait, move || {
            let _screens = screens.enter();
            if !settled.peek().has(started_at) {
                settled.write().settle(started_at);
            }
        })
    });
    ReasonStart {
        started_at,
        settled: started_at.is_some_and(|started_at| settled.read().has(started_at)),
    }
}

/// `useMinuteNow`: the start of this minute, with the zone and the language of the window. Everything that shows it
/// changes together, as the next minute begins.
pub(crate) fn use_minute_now() -> LocalTime {
    let page = use_terminals_page();
    let clock = Rc::clone(page.minutes());
    let read = Rc::clone(&clock);
    let now = use_followed(
        move |changed| {
            let place = RefCell::new(Some(clock.subscribe(move || changed())));
            vec![Subscription::new(move || drop(place.take()))]
        },
        move || read.minute_now(),
    );
    LocalTime {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a time of today is far below 2^53"
        )]
        now: now as f64,
        ..page.others.local_time()
    }
}

/// The line, and the time it was made for.
pub fn use_monitor_activity_line(row: &MonitorSessionRow) -> (ActivityLine, LocalTime) {
    let time = use_minute_now();
    let start = use_reason_start(&row.session_id, row.activity_reason.as_ref());
    #[expect(
        clippy::cast_precision_loss,
        reason = "a time of today is far below 2^53"
    )]
    let started_at = start.started_at.map(|started_at| started_at as f64);
    let line = activity_line(&monitor_line_input(row, started_at, start.settled), &time);
    (line, time)
}
