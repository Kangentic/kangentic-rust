//! `status-parser.ts`: what agy reports on its status line.

use kangentic_activity_tracking::background_shell::BACKGROUND_HOLD_ID;
use kangentic_shared_domain::js::round;
use kangentic_shared_types::{
    EventType, IdleReason, Number, PermissionWaitKind, RateLimitWindow, RateLimitWindowIconKind,
    SessionEvent, SessionUsage, SessionUsageContextWindow, SessionUsageCost, SessionUsageModel,
};
use serde_json::{Map, Value};

use crate::js;

type Members = Map<String, Value>;

const QUOTA_WINDOW_PREFIX: &str = "antigravity-quota-";

fn finite_or_zero(members: Option<&Members>, name: &str) -> f64 {
    js::number(members.and_then(|members| members.get(name))).unwrap_or(0.0)
}

/// A text with more than spaces in it, as it is.
fn non_empty<'a>(members: Option<&'a Members>, name: &str) -> Option<&'a str> {
    let text = members?.get(name)?.as_str()?;
    (!js::trim(text).is_empty()).then_some(text)
}

fn object<'a>(members: Option<&'a Members>, name: &str) -> Option<&'a Members> {
    members?.get(name)?.as_object()
}

/// `Math.min(100, Math.max(0, value))`
const fn percentage(value: f64) -> Number {
    Number::new(value.max(0.0).min(100.0))
}

/// Each quota bucket with a share left. The id names agy, because its buckets are no other agent's windows.
fn quota_windows(quota: Option<&Members>) -> Option<Vec<RateLimitWindow>> {
    let mut windows = Vec::new();
    for (bucket_id, bucket) in js::in_property_order(quota?) {
        let Some(bucket) = bucket.as_object() else {
            continue;
        };
        if bucket.get("disabled") == Some(&Value::Bool(true)) {
            continue;
        }
        let Some(remaining) = js::number(bucket.get("remaining_fraction")) else {
            continue;
        };
        let reset_ms = bucket
            .get("reset_time")
            .and_then(Value::as_str)
            .and_then(js::parse_date);
        windows.push(RateLimitWindow {
            id: format!("{QUOTA_WINDOW_PREFIX}{bucket_id}"),
            label: bucket_id.clone(),
            icon_kind: RateLimitWindowIconKind::Period.into(),
            used_percentage: percentage((1.0 - remaining) * 100.0),
            resets_at: Number::new(reset_ms.map_or(0.0, |reset| (reset / 1000.0).floor())),
            agent: None,
            account_id: None,
            window_duration_seconds: None,
            generation: None,
        });
    }
    (!windows.is_empty()).then_some(windows)
}

/// `AntigravityStatusParser.parseStatus(raw)`. `None` before a model is selected.
#[must_use]
pub fn parse_status(raw: &str) -> Option<SessionUsage> {
    let data = js::parse_object(raw)?;
    let data = Some(&data);
    let model = object(data, "model");
    let model_id = non_empty(model, "id")?;
    let display_name = non_empty(model, "display_name").unwrap_or(model_id);
    let context_window = object(data, "context_window");
    let window_size = finite_or_zero(context_window, "context_window_size");
    let used_percentage = percentage(finite_or_zero(context_window, "used_percentage"));
    let (mut used_tokens, mut cache_tokens) = (0.0, 0.0);
    if let Some(usage) = object(context_window, "current_usage") {
        let count = |name| finite_or_zero(Some(usage), name);
        cache_tokens = count("cache_creation_input_tokens") + count("cache_read_input_tokens");
        used_tokens = count("input_tokens") + count("output_tokens") + cache_tokens;
    } else if used_percentage > 0.0 && window_size > 0.0 {
        used_tokens = round((used_percentage.get() / 100.0) * window_size);
    }
    Some(SessionUsage {
        context_window: SessionUsageContextWindow {
            used_percentage,
            used_tokens: Number::new(used_tokens),
            cache_tokens: Number::new(cache_tokens),
            total_input_tokens: Number::new(finite_or_zero(context_window, "total_input_tokens")),
            total_output_tokens: Number::new(finite_or_zero(context_window, "total_output_tokens")),
            context_window_size: Number::new(window_size),
        },
        cost: SessionUsageCost {
            total_cost_usd: Number::new(finite_or_zero(object(data, "cost"), "total_usd")),
            total_duration_ms: Number::ZERO,
        },
        model: SessionUsageModel {
            id: model_id.to_owned(),
            display_name: display_name.to_owned(),
            effort: non_empty(model, "effort").map(str::to_owned),
            reported_by_agent: Some(true),
        },
        // The conversation's id is a first capture only. The app would follow every change of a session id.
        session_id: None,
        transcript_path: None,
        rate_limits: quota_windows(object(data, "quota")),
        tool_call_count: None,
        first_capture_session_id: non_empty(data, "conversation_id").map(str::to_owned),
    })
}

/// Whether a task or a subagent runs. `None` when the write does not say.
fn reports_running_work(payload: Option<&Members>) -> Option<bool> {
    let payload = payload?;
    if finite_or_zero(Some(payload), "task_count") > 0.0 {
        return Some(true);
    }
    let subagents = payload.get("subagents")?.as_array()?;
    let is_running =
        |subagent: &Value| subagent.get("status").and_then(Value::as_str) == Some("running");
    Some(subagents.iter().any(is_running))
}

fn event(now: f64, kind: EventType, detail: &str) -> SessionEvent {
    SessionEvent {
        ts: Number::new(now),
        r#type: kind.into(),
        tool: None,
        detail: Some(detail.to_owned()),
        tool_id: None,
        subagent_id: None,
        plan_mode: None,
        no_activity_hold: None,
        expires_after_ms: None,
        urls: None,
        urls_title: None,
        urls_missing: None,
        launches_subagent: None,
        detail_is_command: None,
        shell_output_path: None,
        wait_kind: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
    }
}

/// `AntigravityStatusParser.parseStatusEvents(raw, previousRaw, now)`: what changed between two writes. `None` for a
/// write that cannot be read, so the last whole one stays the one to compare with.
#[must_use]
pub fn parse_status_events(
    raw: &str,
    previous_raw: Option<&str>,
    now: f64,
) -> Option<Vec<SessionEvent>> {
    let current = js::parse_object(raw)?;
    let previous = previous_raw.and_then(js::parse_object);
    let text = |members: Option<&Members>, name: &str| {
        members
            .and_then(|members| members.get(name)?.as_str())
            .map(str::to_owned)
    };
    let is_set = |members: Option<&Members>, name: &str| {
        members.and_then(|members| members.get(name)) == Some(&Value::Bool(true))
    };
    let (current, previous) = (Some(&current), previous.as_ref());
    let mut events = Vec::new();

    let cycle_mode = text(current, "cycle_mode");
    let in_plan_mode = cycle_mode.as_deref() == Some("plan");
    if in_plan_mode != (text(previous, "cycle_mode").as_deref() == Some("plan")) {
        events.push(SessionEvent {
            plan_mode: Some(in_plan_mode),
            ..event(
                now,
                EventType::ConfigChange,
                cycle_mode.as_deref().unwrap_or("default"),
            )
        });
    }
    if is_set(current, "tool_confirmation_pending")
        && !is_set(previous, "tool_confirmation_pending")
    {
        events.push(SessionEvent {
            wait_kind: Some(PermissionWaitKind::Approval.into()),
            ..event(now, EventType::Idle, IdleReason::Permission.as_str())
        });
    }
    let running = reports_running_work(current);
    let was_idle = text(previous, "agent_state").as_deref() == Some("idle");
    let work_ended =
        reports_running_work(previous) == Some(true) || (running == Some(false) && !was_idle);
    if text(current, "agent_state").as_deref() == Some("idle")
        && running != Some(true)
        && work_ended
    {
        events.push(event(
            now,
            EventType::BackgroundShellEnd,
            BACKGROUND_HOLD_ID,
        ));
    }
    Some(events)
}

/// `AntigravityStatusParser.parseEvent(line)`. A line that is no event is `None`, where the original gives any JSON.
#[must_use]
pub fn parse_event(line: &str) -> Option<SessionEvent> {
    serde_json::from_value(js::parse_json(line)?).ok()
}
