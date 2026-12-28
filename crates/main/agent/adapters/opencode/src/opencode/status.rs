//! `status-parser.ts`: the file in which the activity plugin keeps a session's model, tokens and cost.

use kangentic_shared_types::{
    Number, SessionUsage, SessionUsageContextWindow, SessionUsageCost, SessionUsageModel,
};
use serde_json::{Map, Value};

use crate::js;

struct StatusTokens {
    input: f64,
    output: f64,
    reasoning: f64,
    cache_read: f64,
    cache_write: f64,
}

fn read_tokens(status: &Map<String, Value>, name: &str) -> StatusTokens {
    let tokens = js::record(status, name);
    let count = |name| js::positive_number(tokens.get(name));
    StatusTokens {
        input: count("input"),
        output: count("output"),
        reasoning: count("reasoning"),
        cache_read: count("cacheRead"),
        cache_write: count("cacheWrite"),
    }
}

/// `parseOpenCodeStatus(raw)`. It names no session id, so a subagent can never read as another conversation.
#[must_use]
pub fn parse_open_code_status(raw: &str) -> Option<SessionUsage> {
    let parsed = js::parse_json(raw)?;
    let status = parsed.as_object()?;
    if js::number(status.get("kangenticOpenCodeStatus")) != Some(Number::new(1.0)) {
        return None;
    }
    let model = js::record(status, "model");
    let text = |name| {
        js::full_text(model.get(name))
            .map(js::trim)
            .filter(|text| !text.is_empty())
    };
    let id = text("id")?;
    let context = read_tokens(status, "context");
    let totals = read_tokens(status, "totals");
    let context_window_size = js::positive_number(status.get("contextLimit"));
    let cache_tokens = context.cache_read + context.cache_write;
    let used_tokens = context.input + cache_tokens;
    let used_percentage = if context_window_size > 0.0 {
        (used_tokens / context_window_size * 100.0).min(100.0)
    } else {
        0.0
    };
    Some(SessionUsage {
        context_window: SessionUsageContextWindow {
            used_percentage: Number::new(used_percentage),
            used_tokens: Number::new(used_tokens),
            cache_tokens: Number::new(cache_tokens),
            total_input_tokens: Number::new(totals.input + totals.cache_read + totals.cache_write),
            total_output_tokens: Number::new(totals.output + totals.reasoning),
            context_window_size: Number::new(context_window_size),
        },
        cost: SessionUsageCost {
            total_cost_usd: Number::new(js::positive_number(status.get("costUsd"))),
            total_duration_ms: Number::ZERO,
        },
        model: SessionUsageModel {
            id: id.to_owned(),
            display_name: text("name").unwrap_or(id).to_owned(),
            effort: None,
            reported_by_agent: Some(true),
        },
        session_id: None,
        transcript_path: None,
        rate_limits: None,
        tool_call_count: None,
        first_capture_session_id: None,
    })
}
