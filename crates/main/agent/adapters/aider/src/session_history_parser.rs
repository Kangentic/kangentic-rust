//! `session-history-parser.ts`: tokens, cost and model of a running session, from its history file.

use kangentic_agent_launch::disk::Disk;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, SessionUsageCost, SessionUsageModel, SessionUsagePatch, SessionUsagePatchContextWindow,
};

use super::chat_history_markdown::{aider_model_display_name, summarize_aider_history};
use super::history_paths::aider_history_path;
use crate::Machine;
use crate::launch::HistoryParse;

/// `AiderSessionHistoryParser.locate(...)`: the session's history file, once it is there. Reads the disk.
#[must_use]
pub fn locate_aider_history(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
) -> Option<String> {
    let path = aider_history_path(cwd, Some(agent_session_id), machine.platform);
    let disk: &dyn Disk = &*machine.disk;
    disk.exists(&path).then_some(path)
}

/// `AiderSessionHistoryParser.parse(content, mode)`. The file is read whole each time, so the mode says nothing.
#[must_use]
pub fn parse_aider_history(content: &str) -> HistoryParse {
    if js::trim(content).is_empty() {
        return HistoryParse::default();
    }
    let summary = summarize_aider_history(content);
    let has_usage = summary.report_count > 0 || summary.total_cost_usd.is_some();
    if !has_usage && summary.model.is_none() {
        return HistoryParse::default();
    }

    let mut patch = SessionUsagePatch::default();
    if has_usage {
        let last_tokens = summary.last_tokens.unwrap_or_default();
        let tokens = |value: f64| Some(Number::new(value));
        patch.context_window = Some(SessionUsagePatchContextWindow {
            used_percentage: tokens(0.0),
            used_tokens: tokens(last_tokens.sent),
            cache_tokens: tokens(last_tokens.cache_write + last_tokens.cache_hit),
            total_input_tokens: tokens(summary.totals.sent),
            total_output_tokens: tokens(summary.totals.received),
            context_window_size: tokens(0.0),
        });
        patch.cost = Some(SessionUsageCost {
            total_cost_usd: Number::new(summary.total_cost_usd.unwrap_or(0.0)),
            total_duration_ms: Number::ZERO,
        });
    }
    patch.model = summary.model.map(|model| SessionUsageModel {
        display_name: aider_model_display_name(&model),
        id: model,
        effort: None,
        reported_by_agent: Some(true),
    });
    HistoryParse {
        usage: Some(patch),
        ..HistoryParse::default()
    }
}
