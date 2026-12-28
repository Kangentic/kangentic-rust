use kangentic_i18n::t;
use kangentic_shared_types::{Number, SessionSummary};

const SHOWN_TOOLS: usize = 5;

/// The five tools a task used most, or only how many calls there were when nothing was kept of each tool.
#[must_use]
pub fn build_tools_tooltip(summary: &SessionSummary) -> String {
    if summary.tool_breakdown.is_empty() {
        return t!(
            "{toolCallCount, plural, one {# tool call} other {# tool calls}}",
            toolCallCount = summary.tool_call_count.get()
        );
    }
    let mut tools: Vec<(&str, f64)> = summary
        .tool_breakdown
        .iter()
        .map(|tool| {
            let calls = tool.call_count.get() + tool.interrupted_count.get();
            (tool.tool_name.as_str(), calls)
        })
        .collect();
    tools.sort_by(|(_, one), (_, other)| other.total_cmp(one));
    let shown = tools
        .iter()
        .take(SHOWN_TOOLS)
        .map(|(name, calls)| format!("{name} {}", Number::new(*calls)));
    shown.collect::<Vec<_>>().join(", ")
}
