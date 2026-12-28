//! What the tasks' Design agents spent, by agent, model and effort.

use indexmap::IndexMap;
use kangentic_shared_types::{
    DesignAgentModelEffortUsage, DesignAgentUsage, DesignAgentUsageTotals, Number,
};

use super::bucketing::{base_id, most_first};
use super::project_usage_reader::DesignAgentGroupRow;

/// Adds up the groups, most cost first. A missing text and an empty one are the same.
#[must_use]
pub fn fold_design_agent_usage(groups: &[DesignAgentGroupRow]) -> DesignAgentUsage {
    let mut totals = DesignAgentUsageTotals {
        cost_usd: Number::ZERO,
        tool_call_count: Number::ZERO,
        input_tokens: Number::ZERO,
        output_tokens: Number::ZERO,
        session_count: Number::ZERO,
    };
    let mut by_key: IndexMap<[String; 3], DesignAgentModelEffortUsage> = IndexMap::new();
    for group in groups {
        totals.cost_usd += group.cost_usd;
        totals.tool_call_count += group.tool_call_count;
        totals.input_tokens += group.input_tokens;
        totals.output_tokens += group.output_tokens;
        totals.session_count += group.session_count;
        let model_id = base_id(group.model_id.as_deref());
        let key =
            [&group.agent, &model_id, &group.effort].map(|text| text.clone().unwrap_or_default());
        let entry = by_key
            .entry(key)
            .or_insert_with(|| DesignAgentModelEffortUsage {
                agent: group.agent.clone(),
                model_id,
                model_display_name: None,
                effort: group.effort.clone(),
                cost_usd: Number::ZERO,
                tool_call_count: Number::ZERO,
                input_tokens: Number::ZERO,
                output_tokens: Number::ZERO,
                session_count: Number::ZERO,
            });
        if entry.model_display_name.is_none() {
            entry
                .model_display_name
                .clone_from(&group.model_display_name);
        }
        entry.cost_usd += group.cost_usd;
        entry.tool_call_count += group.tool_call_count;
        entry.input_tokens += group.input_tokens;
        entry.output_tokens += group.output_tokens;
        entry.session_count += group.session_count;
    }
    let mut by_model_effort: Vec<DesignAgentModelEffortUsage> = by_key.into_values().collect();
    by_model_effort.sort_by(|first, second| most_first(first.cost_usd, second.cost_usd));
    DesignAgentUsage {
        totals,
        by_model_effort,
    }
}
