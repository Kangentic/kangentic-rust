//! `status-parser.ts`: the status Claude hands its status line, and what its session-start hook reports.
//!
//! `ClaudeStatusParser.parseEvent` is `parse_bridge_event_line` of `kangentic-agent-common`.
//!
//! The original hands a status field of a wrong type on as it is. Claude writes none, and the port reads one as 0
//! or an empty text.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_domain::json_view::{JsonView, RecordView, read_json};
use kangentic_shared_types::{
    Number, RateLimitWindow, RateLimitWindowIconKind, SessionStartReport, SessionUsage,
    SessionUsageContextWindow, SessionUsageCost, SessionUsageModel,
};

use crate::json;

/// One of the two spans Claude limits usage in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RateLimitWindowShape {
    /// Its name in the status.
    pub key: &'static str,
    pub id: &'static str,
    pub label: &'static str,
    pub icon_kind: RateLimitWindowIconKind,
    pub window_duration_seconds: u32,
}

/// `RATE_LIMIT_WINDOWS`
pub const RATE_LIMIT_WINDOWS: [RateLimitWindowShape; 2] = [
    RateLimitWindowShape {
        key: "five_hour",
        id: "five-hour",
        label: "5h session",
        icon_kind: RateLimitWindowIconKind::Session,
        window_duration_seconds: 5 * 60 * 60,
    },
    RateLimitWindowShape {
        key: "seven_day",
        id: "seven-day",
        label: "7d weekly",
        icon_kind: RateLimitWindowIconKind::Period,
        window_duration_seconds: 7 * 24 * 60 * 60,
    },
];

impl RateLimitWindowShape {
    /// This window with what was used of it.
    #[must_use]
    pub fn used(&self, used_percentage: Number, resets_at: Number) -> RateLimitWindow {
        RateLimitWindow {
            id: self.id.to_owned(),
            label: self.label.to_owned(),
            icon_kind: self.icon_kind.into(),
            used_percentage,
            resets_at,
            agent: None,
            account_id: None,
            window_duration_seconds: Some(self.window_duration_seconds.into()),
            generation: None,
        }
    }
}

/// A percentage held between 0 and 100.
fn percentage(value: f64) -> Number {
    Number::new(value.clamp(0.0, 100.0))
}

/// The status, with the values the adapter compares between two of them.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusWithMeta {
    pub usage: SessionUsage,
    pub model_id: String,
    pub raw_used_percentage: Number,
}

#[must_use]
pub fn parse_status(raw: &str) -> Option<SessionUsage> {
    parse_status_with_meta(raw).map(|status| status.usage)
}

/// `None` for a text that is no JSON, and for `null`. Any other value gives a status full of zeros.
#[must_use]
pub fn parse_status_with_meta(raw: &str) -> Option<StatusWithMeta> {
    read_json(raw, |parsed| {
        (*parsed != JsonView::Null).then(|| status_of(parsed))
    })?
}

fn status_of(parsed: &JsonView<'_>) -> StatusWithMeta {
    let empty = RecordView::default();
    let data = parsed.as_object().unwrap_or(&empty);
    let part = |key| data.object(key).unwrap_or(&empty);
    let number_or_zero =
        |record: &RecordView<'_>, key| Number::new(record.number(key).unwrap_or(0.0));
    let (context, cost, model) = (part("context_window"), part("cost"), part("model"));

    let window_size = number_or_zero(context, "context_window_size");
    let raw_used_percentage = number_or_zero(context, "used_percentage");
    let (used_tokens, cache_tokens) = match context.get("current_usage") {
        Some(current) if is_truthy(current) => {
            let current = current.as_object().unwrap_or(&empty);
            let tokens = |key| number_or_zero(current, key);
            let cache_tokens =
                tokens("cache_creation_input_tokens") + tokens("cache_read_input_tokens");
            (
                tokens("input_tokens") + tokens("output_tokens") + cache_tokens,
                cache_tokens,
            )
        }
        _ if raw_used_percentage > 0.0 && window_size > 0.0 => {
            let used = js::round(raw_used_percentage.get() / 100.0 * window_size.get());
            (Number::new(used), Number::new(used))
        }
        _ => (Number::ZERO, Number::ZERO),
    };

    let limits = part("rate_limits");
    let window = |shape: &RateLimitWindowShape| {
        let reported = limits.object(shape.key)?;
        Some(shape.used(
            percentage(number_or_zero(reported, "used_percentage").get()),
            number_or_zero(reported, "resets_at"),
        ))
    };
    let rate_limits: Vec<RateLimitWindow> = RATE_LIMIT_WINDOWS.iter().filter_map(window).collect();
    let owned = |record: &RecordView<'_>, key| record.text(key).map(str::to_owned);
    let model_id = owned(model, "id").unwrap_or_default();
    StatusWithMeta {
        usage: SessionUsage {
            context_window: SessionUsageContextWindow {
                used_percentage: percentage(raw_used_percentage.get()),
                used_tokens,
                cache_tokens,
                total_input_tokens: number_or_zero(context, "total_input_tokens"),
                total_output_tokens: number_or_zero(context, "total_output_tokens"),
                context_window_size: window_size,
            },
            cost: SessionUsageCost {
                total_cost_usd: number_or_zero(cost, "total_cost_usd"),
                total_duration_ms: number_or_zero(cost, "total_duration_ms"),
            },
            model: SessionUsageModel {
                id: model_id.clone(),
                display_name: owned(model, "display_name").unwrap_or_default(),
                effort: owned(part("effort"), "level"),
                reported_by_agent: Some(true),
            },
            session_id: owned(data, "session_id"),
            transcript_path: owned(data, "transcript_path"),
            rate_limits: (!rate_limits.is_empty()).then_some(rate_limits),
            tool_call_count: None,
            first_capture_session_id: None,
        },
        model_id,
        raw_used_percentage,
    }
}

/// `Boolean(value)`
fn is_truthy(value: &JsonView<'_>) -> bool {
    match value {
        JsonView::Null => false,
        JsonView::Bool(is_true) => *is_true,
        JsonView::Number(number) => number.as_f64() != Some(0.0),
        JsonView::Text(text) => !text.is_empty(),
        JsonView::List(_) | JsonView::Object(_) => true,
    }
}

/// How a conversation starts when Kangentic launches it.
const LAUNCH_SOURCE: &str = "startup";
/// How one starts that Claude moved to the background.
const BACKGROUND_SOURCE: &str = "fork";

/// The conversation a session-start hook reports. A report that was cut is no JSON, and its first fields are read
/// all the same.
#[must_use]
pub fn parse_session_start(hook_context: &str) -> Option<SessionStartReport> {
    static SESSION_ID: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#""session_id"\s*:\s*"([^"\\]+)""#, ""));
    static SOURCE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r#""source"\s*:\s*"([^"\\]+)""#, ""));
    let (session_id, source, transcript_path) = match json::parse(hook_context) {
        Some(payload) => {
            let payload = payload.as_object()?;
            let owned = |key| json::filled_text(payload, key).map(str::to_owned);
            (
                owned("session_id"),
                owned("source"),
                owned("transcript_path"),
            )
        }
        None => {
            let found = |pattern: &JsRegex| pattern.group(hook_context, 1).map(str::to_owned);
            (found(&SESSION_ID), found(&SOURCE), None)
        }
    };
    Some(SessionStartReport {
        agent_session_id: session_id?,
        moves_conversation: source
            .as_deref()
            .is_some_and(|source| source != LAUNCH_SOURCE),
        in_background_session: source.as_deref() == Some(BACKGROUND_SOURCE),
        transcript_path,
    })
}
