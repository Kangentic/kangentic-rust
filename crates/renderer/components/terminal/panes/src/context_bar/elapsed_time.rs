use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_shared_domain::js::parse_date;
use kangentic_ui_utils_board::format::format_session::format_duration;

use crate::ticking::use_local_time_every;

/// How long it is since a session started. It moves every second.
#[component]
pub fn ElapsedTime(started_at: String, #[props(default)] class: String) -> Element {
    let time = use_local_time_every(1000);
    rsx! {
        span { class: "tabular-nums {class}",
            {format_duration(elapsed_ms(&started_at, time.now, &time.zone))}
        }
    }
}

/// 0 for a start that is no date, or that is still to come.
fn elapsed_ms(started_at: &str, now: f64, zone: &TimeZone) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a date is far below 2^53")]
    let started = parse_date(started_at, zone).map(|started| started as f64);
    started.map_or(0.0, |started| (now - started).max(0.0))
}
