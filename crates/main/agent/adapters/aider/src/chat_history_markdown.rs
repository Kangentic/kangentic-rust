//! `chat-history-markdown.ts`: the lines Aider writes into its history file about itself.

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::agent::humanize_model_id;
use kangentic_shared_domain::js;
use serde::Serialize;

use crate::shared::{js_regex, lines_of};

/// The time in the line that starts a run of Aider: `AIDER_SESSION_HEADER`.
#[must_use]
pub fn aider_session_start(line: &str) -> Option<&str> {
    // Most lines are not one, and this is the cheap way to see it.
    if !line.starts_with("# aider") {
        return None;
    }
    js_regex!(r"^# aider chat started at (.+?)\s*$").group(line, 1)
}

/// `AiderTokenCounts`: what one report says was sent and received.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiderTokenCounts {
    pub sent: f64,
    pub received: f64,
    pub cache_write: f64,
    pub cache_hit: f64,
}

/// `AiderCostReport`
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiderCostReport {
    pub message_usd: f64,
    pub session_usd: f64,
}

/// `stripBlockquote(line)`: what a line that starts with `>` holds. Aider quotes its own output this way.
#[must_use]
pub fn strip_blockquote(line: &str) -> Option<&str> {
    if !line.starts_with('>') {
        return None;
    }
    js_regex!(r"^>\s?(.*)$").group(line, 1)
}

/// `parseModelAnnouncement(text)`: the model Aider says it starts with.
#[must_use]
pub fn parse_model_announcement(text: &str) -> Option<&str> {
    js_regex!(r"^(?:Main )?[Mm]odels?: (\S.*?) with \S+ edit format\b").group(js::trim(text), 1)
}

/// `parseFloat` of digits, commas and dots, which is all the patterns below let through. It stops at a second
/// dot, and more digits than a number holds are no number here.
fn figure(text: &str) -> Option<f64> {
    let text = text.replace(',', "");
    let end = text
        .match_indices('.')
        .nth(1)
        .map_or(text.len(), |(at, _)| at);
    let value: f64 = text[..end].parse().ok()?;
    value.is_finite().then_some(value)
}

/// A bug kept from the original: the pattern takes `K` and `m` too, and only `k` and `M` multiply.
fn token_value(report: &str, pattern: &JsRegex) -> f64 {
    let Some(found) = pattern.captures(report) else {
        return 0.0;
    };
    let value = found.get(1).and_then(|digits| figure(digits.as_str()));
    let scale = match found.get(2).map(|scale| scale.as_str()) {
        Some("k") => 1000.0,
        Some("M") => 1_000_000.0,
        _ => 1.0,
    };
    value.map_or(0.0, |value| js::round(value * scale))
}

/// `parseTokensReport(text)`
#[must_use]
pub fn parse_tokens_report(text: &str) -> Option<AiderTokenCounts> {
    let report = js::trim(text);
    if !report.starts_with("Tokens:") {
        return None;
    }
    let report = js_regex!(r"^Tokens:\s*(.+)$").group(report, 1)?;
    let counts = AiderTokenCounts {
        sent: token_value(report, js_regex!(r"([0-9][0-9,.]*)\s*(k|M)?\s+sent", "i")),
        received: token_value(
            report,
            js_regex!(r"([0-9][0-9,.]*)\s*(k|M)?\s+received", "i"),
        ),
        cache_write: token_value(
            report,
            js_regex!(r"([0-9][0-9,.]*)\s*(k|M)?\s+cache write", "i"),
        ),
        cache_hit: token_value(
            report,
            js_regex!(r"([0-9][0-9,.]*)\s*(k|M)?\s+cache hit", "i"),
        ),
    };
    (counts.sent != 0.0 || counts.received != 0.0).then_some(counts)
}

/// `parseCostReport(text)`
#[must_use]
pub fn parse_cost_report(text: &str) -> Option<AiderCostReport> {
    if !text.contains("Cost:") {
        return None;
    }
    let pattern = js_regex!(
        r"Cost:\s*\$([0-9][0-9,.]*)\s+(?:message|request),\s*\$([0-9][0-9,.]*)\s+session"
    );
    let found = pattern.captures(text)?;
    Some(AiderCostReport {
        message_usd: figure(found.get(1)?.as_str())?,
        session_usd: figure(found.get(2)?.as_str())?,
    })
}

/// `isBareCostLine(line)`: the cost half of a report, which some versions write on a line of its own with no `>`.
#[must_use]
pub fn is_bare_cost_line(line: &str) -> bool {
    let line = js::trim(line);
    line.starts_with("Cost:")
        && js_regex!(
            r"^Cost:\s*\$([0-9][0-9,.]*)\s+(?:message|request),\s*\$([0-9][0-9,.]*)\s+session\.?(?:\s*Use --no-stream for accurate caching costs\.)?$"
        )
        .is_match(line)
}

/// `isSplitTokensReport(quotedLine)`: whether the cost of this report is on the next line.
#[must_use]
pub fn is_split_tokens_report(quoted_line: &str) -> bool {
    parse_tokens_report(quoted_line).is_some() && parse_cost_report(quoted_line).is_none()
}

/// `AiderHistorySummary`
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiderHistorySummary {
    /// The model announced last.
    pub model: Option<String>,
    pub last_tokens: Option<AiderTokenCounts>,
    pub totals: AiderTokenCounts,
    pub report_count: u64,
    pub total_cost_usd: Option<f64>,
}

/// `summarizeAiderHistory(content)`. Aider counts the cost of a session from zero in each run, so the last cost of
/// every run is added up.
#[must_use]
pub fn summarize_aider_history(content: &str) -> AiderHistorySummary {
    let mut summary = AiderHistorySummary::default();
    let mut finished_runs_cost = 0.0;
    let mut current_run_cost: Option<f64> = None;
    let mut any_cost = false;
    let mut previous_was_tokens_report = false;

    for line in lines_of(content) {
        if aider_session_start(line).is_some() {
            finished_runs_cost += current_run_cost.take().unwrap_or(0.0);
            previous_was_tokens_report = false;
            continue;
        }
        let quoted = strip_blockquote(line);
        let cost_text = quoted.or_else(|| {
            let is_cost_half = previous_was_tokens_report && is_bare_cost_line(line);
            is_cost_half.then_some(line)
        });
        if let Some(cost) = cost_text.and_then(parse_cost_report) {
            current_run_cost = Some(cost.session_usd);
            any_cost = true;
        }
        let Some(quoted) = quoted else {
            previous_was_tokens_report = false;
            continue;
        };
        if let Some(model) = parse_model_announcement(quoted) {
            summary.model = Some(model.to_owned());
        }
        if let Some(tokens) = parse_tokens_report(quoted) {
            summary.last_tokens = Some(tokens);
            summary.totals.sent += tokens.sent;
            summary.totals.received += tokens.received;
            summary.totals.cache_write += tokens.cache_write;
            summary.totals.cache_hit += tokens.cache_hit;
            summary.report_count += 1;
        }
        previous_was_tokens_report = is_split_tokens_report(quoted);
    }

    finished_runs_cost += current_run_cost.unwrap_or(0.0);
    summary.total_cost_usd = any_cost.then_some(finished_runs_cost);
    summary
}

/// `aiderModelDisplayName(modelName)`: the name without its provider, and a Claude model by its short name.
#[must_use]
pub fn aider_model_display_name(model_name: &str) -> String {
    let trimmed = js::trim(model_name);
    let without_provider = trimmed.rsplit('/').next().unwrap_or(trimmed);
    if js_regex!("^claude-", "i").is_match(without_provider) {
        return humanize_model_id(without_provider).unwrap_or_else(|| without_provider.to_owned());
    }
    let name = if without_provider.is_empty() {
        model_name
    } else {
        without_provider
    };
    name.to_owned()
}
