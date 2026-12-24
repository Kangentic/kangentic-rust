//! `rate-limits.ts`: how much of the plan is used, from the `rate_limits` of a rollout's `token_count` record.

use kangentic_shared_types::{Number, RateLimitWindow, RateLimitWindowIconKind};
use serde_json::{Map, Value};

const DAY_MINUTES: f64 = 24.0 * 60.0;
const WEEK_MINUTES: f64 = 7.0 * DAY_MINUTES;

/// `parseCodexRateLimits(raw, recordTimeMs)`: `None` when no window is known, as for a login with an API key.
#[must_use]
pub fn parse_codex_rate_limits(raw: Option<&Value>, record_time_ms: Number) -> Option<Vec<RateLimitWindow>> {
    let raw = raw?.as_object()?;
    // Another limit than Codex's main one has ids of its own.
    let prefix = match raw.get("limit_id").and_then(Value::as_str) {
        Some(limit) if !limit.is_empty() && limit != "codex" => format!("codex-{limit}"),
        _ => "codex".to_owned(),
    };
    let windows: Vec<RateLimitWindow> = ["primary", "secondary"]
        .into_iter()
        .filter_map(|slot| {
            window_of(
                raw.get(slot)?.as_object()?,
                record_time_ms,
                format!("{prefix}-{slot}"),
            )
        })
        .collect();
    (!windows.is_empty()).then_some(windows)
}

fn number(raw: &Map<String, Value>, key: &str) -> Option<f64> {
    raw.get(key).and_then(Value::as_f64)
}

fn window_of(raw: &Map<String, Value>, record_time_ms: Number, id: String) -> Option<RateLimitWindow> {
    let used = number(raw, "used_percent")?;
    let minutes = number(raw, "window_minutes").filter(|minutes| *minutes > 0.0);
    let icon_kind = if minutes.is_some_and(|minutes| minutes > DAY_MINUTES) {
        RateLimitWindowIconKind::Period
    } else {
        RateLimitWindowIconKind::Session
    };
    Some(RateLimitWindow {
        id,
        label: label_for(minutes),
        icon_kind: icon_kind.into(),
        used_percentage: Number::new(used.clamp(0.0, 100.0)),
        resets_at: Number::new(resets_at_of(raw, record_time_ms)),
        agent: None,
        account_id: None,
        window_duration_seconds: minutes.map(|minutes| Number::new(minutes * 60.0)),
        generation: None,
    })
}

/// In seconds, or 0 when the window does not say.
fn resets_at_of(raw: &Map<String, Value>, record_time_ms: Number) -> f64 {
    if let Some(resets_at) = number(raw, "resets_at").filter(|resets_at| *resets_at > 0.0) {
        // One this large is in milliseconds.
        let seconds = if resets_at > 1e12 {
            resets_at / 1000.0
        } else {
            resets_at
        };
        return seconds.floor();
    }
    // What older builds wrote.
    number(raw, "resets_in_seconds")
        .filter(|seconds| *seconds >= 0.0)
        .map_or(0.0, |seconds| (record_time_ms.get() / 1000.0 + seconds).floor())
}

fn label_for(minutes: Option<f64>) -> String {
    let Some(minutes) = minutes else {
        return "Usage".to_owned();
    };
    let is_whole = |unit: f64| minutes % unit == 0.0;
    if minutes == WEEK_MINUTES {
        "7d weekly".to_owned()
    } else if is_whole(DAY_MINUTES) {
        format!("{}d", Number::new(minutes / DAY_MINUTES))
    } else if is_whole(60.0) {
        format!("{}h session", Number::new(minutes / 60.0))
    } else {
        format!("{}m session", Number::new(minutes))
    }
}
