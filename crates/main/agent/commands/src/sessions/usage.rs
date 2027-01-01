//! What the agents of a project, or of all of them, used: `usage-commands.ts`.

use kangentic_retrieval_index::search::retrieval_queries::INDEX_RESTARTING;
use kangentic_shared_content::usage_stats::background_call_jobs::background_call_job_label;
use kangentic_shared_domain::js::{round, to_fixed};
use kangentic_shared_types::{
    BackgroundUsage, Number, StringEnum, UsageDashboardStats, UsageStatsScope, UsageTimePeriod,
};
use serde_json::{Value, json};

use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::{grouped, rounded};
use crate::params::Params;
use crate::response::CommandResponse;

/// How many of the largest a line names.
const TOP: usize = 3;
const MINUTE_MS: f64 = 60_000.0;

const fn period_label(period: UsageTimePeriod) -> &'static str {
    match period {
        UsageTimePeriod::Live => "Live (trailing 2h)",
        UsageTimePeriod::Today => "Today",
        UsageTimePeriod::Week => "This Week",
        UsageTimePeriod::Month => "This Month",
        UsageTimePeriod::All => "All Time",
    }
}

fn tokens(count: Number) -> String {
    grouped(count.get())
}

fn both(left: Number, right: Number) -> String {
    grouped(left.get() + right.get())
}

fn dollars(cost: Number) -> String {
    format!("${}", to_fixed(cost.get(), 2))
}

fn is_true(value: &Value) -> bool {
    *value == Value::Bool(true)
}

/// `formatUsageMessage`
fn usage_message(stats: &UsageDashboardStats, period: UsageTimePeriod) -> String {
    let kpis = &stats.kpis;
    let period = stats.period.known().unwrap_or(period);
    let scope = match stats.scope {
        UsageStatsScope::All => "all projects",
        UsageStatsScope::Project { .. } => "project",
    };
    let mut lines = vec![
        format!("Usage stats ({}, {scope}):", period_label(period)),
        format!(
            "  Tokens (main thread): {} fresh input + {} output, {} cache write, {} cache read",
            tokens(kpis.turn_input_tokens),
            tokens(kpis.turn_output_tokens),
            tokens(kpis.cache_creation_tokens),
            tokens(kpis.cache_read_tokens)
        ),
        format!(
            "  Cost: ${} (API-equivalent list price, not billed){}",
            to_fixed(kpis.total_cost_usd.get(), 4),
            if kpis.cost_known {
                ""
            } else {
                " - no agent reported cost in this range"
            }
        ),
    ];
    if let Some(rate) = kpis.burn_rate_tokens_per_hour {
        let cost = kpis.burn_rate_usd_per_hour;
        let cost = cost.map_or_else(String::new, |rate| format!("{}/hr - ", dollars(rate)));
        lines.push(format!(
            "  Burn rate over the whole range, idle included: {cost}{} tokens/hr",
            grouped(round(rate.get()))
        ));
    }
    let covered = kpis.active_sessions_covered;
    if covered > 0.0 {
        let total = |time: Number| grouped(round(time.get() / MINUTE_MS));
        let average = |time: Number| rounded(round(time.get() / covered.get()) / MINUTE_MS);
        lines.push(format!(
            "  Active time: {} min total, {} min avg; waiting on you: {} min total, {} min avg; over {covered} session(s) with activity tracking",
            total(kpis.active_ms),
            average(kpis.active_ms),
            total(kpis.waiting_ms),
            average(kpis.waiting_ms)
        ));
    }
    lines.push(format!(
        "  Sessions: {} - Tool calls: {} - Compactions: {}",
        kpis.session_count,
        tokens(kpis.tool_call_count),
        kpis.compaction_count
    ));
    lines.push(format!(
        "  Lines: +{} / -{} across {} file(s)",
        tokens(kpis.lines_added),
        tokens(kpis.lines_removed),
        tokens(kpis.files_changed)
    ));
    let mut name_top = |what: &str, entries: Vec<String>| {
        if !entries.is_empty() {
            lines.push(format!("  {what}: {}", entries.join(", ")));
        }
    };
    let models = stats.by_model.iter().take(TOP).map(|model| {
        let name = model
            .model_display_name
            .as_deref()
            .or(model.model_id.as_deref());
        format!(
            "{} ({} tokens, {})",
            name.unwrap_or("(unknown)"),
            both(model.input_tokens, model.output_tokens),
            dollars(model.cost_usd)
        )
    });
    name_top("Top models", models.collect());
    let agents = stats.by_agent.iter().take(TOP).map(|agent| {
        let name = agent.agent.as_deref().unwrap_or("(unknown)");
        format!("{name} ({} session(s))", agent.session_count)
    });
    name_top("Top agents", agents.collect());
    let efforts = stats.by_effort.iter().take(TOP).map(|effort| {
        format!(
            "{} ({} tokens, {})",
            effort.effort.as_deref().unwrap_or("(default)"),
            both(effort.input_tokens, effort.output_tokens),
            dollars(effort.cost_usd)
        )
    });
    name_top("By effort", efforts.collect());
    if kpis.subagent_turn_count > 0.0 {
        let nested = if kpis.subagent_nested_count > 0.0 {
            format!(
                ", {} of them spawned by another subagent",
                kpis.subagent_nested_count
            )
        } else {
            String::new()
        };
        lines.push(format!(
            "  Subagents: {} across {} turn(s){nested} - {} fresh input, {} output, {} cache read (additive to the turn tokens above; the session cost already covers them)",
            kpis.subagent_count,
            tokens(kpis.subagent_turn_count),
            tokens(kpis.subagent_input_tokens),
            tokens(kpis.subagent_output_tokens),
            tokens(kpis.subagent_cache_read_tokens)
        ));
        let types = stats.by_subagent_type.iter().take(TOP).map(|row| {
            format!(
                "{} ({} tokens, {} cache read, {} turn(s))",
                row.agent_type.as_deref().unwrap_or("(unknown)"),
                both(row.input_tokens, row.output_tokens),
                tokens(row.cache_read_tokens),
                row.turn_count
            )
        });
        let types: Vec<String> = types.collect();
        if !types.is_empty() {
            lines.push(format!("  Top subagent types: {}", types.join(", ")));
        }
    }
    let blind = &stats.subagent_blind_agents;
    if !blind.is_empty() {
        lines.push(format!(
            "  Not counted: {} {} report subagent usage, so any fan-outs they ran are absent from the figures above",
            blind.join(", "),
            if blind.len() == 1 { "does not" } else { "do not" }
        ));
    }
    if let Some(projects) = &stats.per_project {
        let skipped = stats.skipped_projects.as_ref().map_or(0, Vec::len);
        let skipped = if skipped > 0 {
            format!(" ({skipped} skipped, unreadable DB)")
        } else {
            String::new()
        };
        lines.push(format!(
            "  Projects aggregated: {}{skipped}",
            projects.len()
        ));
    }
    lines.extend(design_agents_line(stats));
    lines.extend(stats.background.as_ref().and_then(background_line));
    lines.join("\n")
}

/// `formatDesignAgentsLine`
fn design_agents_line(stats: &UsageDashboardStats) -> Option<String> {
    let design_agents = stats.design_agents.as_ref()?;
    let totals = &design_agents.totals;
    if totals.cost_usd <= 0.0 {
        return None;
    }
    let by_model: Vec<String> = design_agents
        .by_model_effort
        .iter()
        .map(|entry| {
            let model = entry
                .model_display_name
                .as_deref()
                .or(entry.model_id.as_deref());
            format!(
                "{} {} {}",
                model.unwrap_or("(unknown)"),
                entry.effort.as_deref().unwrap_or("(default)"),
                dollars(entry.cost_usd)
            )
        })
        .collect();
    Some(format!(
        "  Design agents (in the totals above): {}, {} tool calls, {} tokens. By model: {}.",
        dollars(totals.cost_usd),
        tokens(totals.tool_call_count),
        both(totals.input_tokens, totals.output_tokens),
        by_model.join(", ")
    ))
}

/// `label.charAt(0).toLowerCase() + label.slice(1)`
fn in_a_sentence(label: &str) -> String {
    let mut letters = label.chars();
    let first = letters.next().into_iter().flat_map(char::to_lowercase);
    first.chain(letters).collect()
}

/// `formatBackgroundLine`
fn background_line(background: &BackgroundUsage) -> Option<String> {
    let totals = &background.totals;
    if totals.calls == 0.0 {
        return None;
    }
    let cost = totals.cost_usd;
    let cost = cost.map_or_else(String::new, |cost| format!(", {}", dollars(cost)));
    let used = if totals.reported_calls == 0.0 {
        "usage not reported".to_owned()
    } else {
        format!(
            "Tokens: {} fresh input + {} output, {} cache write, {} cache read",
            tokens(totals.input_tokens),
            tokens(totals.output_tokens),
            tokens(totals.cache_creation_input_tokens),
            tokens(totals.cache_read_input_tokens)
        )
    };
    let jobs = background.by_job.iter().filter(|job| job.calls > 0.0);
    let jobs: Vec<String> = jobs
        .enumerate()
        .map(|(index, job)| {
            let label = job.job.known().map_or_else(
                || job.job.to_string(),
                |known| background_call_job_label(known).english(),
            );
            let label = if index == 0 {
                label
            } else {
                in_a_sentence(&label)
            };
            let cost = job.cost_usd;
            let cost = cost.map_or_else(String::new, |cost| format!(" ({})", dollars(cost)));
            format!("{label} {}{cost}", tokens(job.calls))
        })
        .collect();
    Some(format!(
        "  Background (not in the totals above): {} calls{cost}. {used}. {}.",
        tokens(totals.calls),
        jobs.join(", ")
    ))
}

/// The statistics without the points of the charts, which are long.
fn without_series(stats: &UsageDashboardStats) -> Value {
    let mut data = json!(stats);
    if let Some(members) = data.as_object_mut() {
        for series in [
            "tokenSeries",
            "costSeries",
            "tokenModelSeries",
            "background",
        ] {
            members.shift_remove(series);
        }
        if let Some(background) = &stats.background {
            let short = json!({ "totals": background.totals, "byJob": background.by_job });
            members.insert("background".to_owned(), short);
        }
    }
    data
}

/// `get_usage_stats`
pub(crate) async fn get_usage_stats(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let raw_period = params.text("period").unwrap_or("all");
    let Some(period) = UsageTimePeriod::from_text(raw_period) else {
        let valid: Vec<&str> = UsageTimePeriod::ALL
            .iter()
            .map(|period| period.as_str())
            .collect();
        return decline(format!(
            "Invalid period \"{raw_period}\". Valid: {}",
            valid.join(", ")
        ));
    };
    let scope = if params.given("allProjects").is_some_and(is_true) {
        UsageStatsScope::All
    } else {
        let Some(project_id) = params.filled("projectId") else {
            return decline("projectId is required unless allProjects is true");
        };
        UsageStatsScope::Project {
            project_id: project_id.to_owned(),
        }
    };
    let stats = context.app.usage.dashboard(scope, period).await?;
    if stats.index_restarting == Some(true) {
        return decline(format!("Usage stats were not read. {INDEX_RESTARTING}"));
    }
    let data = if params.given("includeSeries").is_some_and(is_true) {
        json!(stats)
    } else {
        without_series(&stats)
    };
    Ok(CommandResponse::told(usage_message(&stats, period), data))
}
