//! How much of a usage window an account has used, and when it starts over.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js::round;
use kangentic_shared_types::{Number, OrUnknown, RateLimitWindow, RateLimitWindowIconKind};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::icon::{CALENDAR, CLOCK};
use kangentic_ui_utils_board::format::format_session::format_duration;
use kangentic_ui_utils_text::look::progress_color::progress_color;
use kangentic_ui_utils_text::rate_limit_window::window_elapsed_percentage;

const MINUTE_MS: f64 = 60_000.0;
const HOUR_MS: f64 = 60.0 * MINUTE_MS;
const DAY_MS: f64 = 24.0 * HOUR_MS;

/// The original has no icon for a kind it does not know, and cannot draw such a window.
#[must_use]
pub fn rate_limit_icon(kind: &OrUnknown<RateLimitWindowIconKind>) -> IconData {
    match kind {
        OrUnknown::Known(RateLimitWindowIconKind::Period) => CALENDAR,
        _ => CLOCK,
    }
}

/// `Resets in 2h 5m`, or nothing for a window with no end.
#[must_use]
pub fn format_reset_time(epoch_seconds: f64, time: &LocalTime) -> String {
    if epoch_seconds <= 0.0 {
        return String::new();
    }
    let left = epoch_seconds * 1000.0 - time.now;
    if left <= 0.0 {
        return t!("Resets now");
    }
    if left < DAY_MS {
        return t!("Resets in {duration}", duration = format_duration(left));
    }
    let reset_moment = time.format_month_day_time(epoch_seconds * 1000.0);
    t!("Resets {resetMoment}", resetMoment = reset_moment)
}

/// How long until then in few letters: `4m`, `2h 5m`, `3d 1h`.
#[must_use]
pub fn format_reset_moment(epoch_seconds: f64, now_ms: f64) -> String {
    let left = epoch_seconds * 1000.0 - now_ms;
    if left <= 0.0 {
        return t!("now", context: "when a usage window resets");
    }
    if left < HOUR_MS {
        let minutes = (left / MINUTE_MS).floor().max(1.0);
        return t!("{minutes}m", minutes = Number::new(minutes).to_string());
    }
    if left < DAY_MS {
        return format_duration((left / MINUTE_MS).floor() * MINUTE_MS);
    }
    let days = Number::new((left / DAY_MS).floor()).to_string();
    let hours = ((left % DAY_MS) / HOUR_MS).floor();
    if hours > 0.0 {
        t!(
            "{days}d {hours}h",
            days = days,
            hours = Number::new(hours).to_string()
        )
    } else {
        t!("{days}d", days = days)
    }
}

/// The bar of one window, with a mark at how much of its time has passed.
#[component]
pub fn RateLimitTrack(
    limit_window: Option<RateLimitWindow>,
    /// In milliseconds.
    now: f64,
    #[props(default = "flex-1 min-w-[40px]")] class: &'static str,
) -> Element {
    let window = limit_window.as_ref();
    let used = window.map_or(0.0, |window| round(window.used_percentage.get()));
    let marker = window.and_then(|window| {
        let duration = window.window_duration_seconds?.get();
        window_elapsed_percentage(window.resets_at.get(), duration, now).map(Number::new)
    });
    let width = Number::new(used.min(100.0));
    rsx! {
        span { class: "relative h-1.5 bg-surface-hover rounded-full {class}", "data-meter-track": "",
            span {
                class: "block h-full rounded-full transition-[width,background-color] duration-300",
                width: "{width}%",
                min_width: (used > 0.0).then_some("2px"),
                background_color: progress_color(used),
            }
            if let Some(marker) = marker {
                span {
                    "data-testid": "rate-limit-time-marker",
                    "aria-hidden": "true",
                    class: "absolute inset-y-0 w-px -translate-x-1/2 bg-fg/70",
                    left: "{marker}%",
                    span {
                        "aria-hidden": "true",
                        class: "absolute -top-1 left-1/2 -translate-x-1/2 w-1.5 h-1 bg-fg/70",
                        clip_path: "polygon(50% 100%, 0 0, 100% 0)",
                    }
                }
            }
        }
    }
}
