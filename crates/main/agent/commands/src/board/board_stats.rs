//! What the tasks of a board cost, and the board at a glance: the first half of `analytics-commands.ts`.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_shared_content::board::label_palette::describe_label_palette;
use kangentic_shared_content::board::label_usage::{LabelCounts, tally_label_usage};
use kangentic_shared_domain::js::{length, to_fixed, to_iso_string};
use kangentic_shared_types::{
    AppConfig, Number, SessionSummary, Task, TaskFanOut, TaskReportAgentKind, TaskReportAgentUsage,
    ValueLocation,
};
use kangentic_usage_stats::merge_tool_breakdowns;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::app::{AgentSlotsReading, TaskReportOptions};
use crate::board_resolver::boards_to_read;
use crate::columns::column_resolver::{is_done, list_active_swimlanes, list_board_columns};
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::js::{count, grouped, rounded};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::retrieval::{SessionSummaries, TaskSubagentUsage, TaskSubagents, ask};
use crate::tasks::label_and_priority::{
    describe_priority_scale, label_colors_of, priority_scale_of,
};
use crate::tasks::task_resolver::resolve_task;

const MAX_FAN_OUT_LINES: usize = 5;
const MAX_TASK_LINES: usize = 20;
const LABEL_LIMIT: usize = 30;
/// `BOARD_SUMMARY_LABEL_WRAP_COLUMNS`
const LABEL_WRAP_COLUMNS: usize = 96;

const fn agent_kind_name(kind: TaskReportAgentKind) -> &'static str {
    match kind {
        TaskReportAgentKind::Main => "Main",
        TaskReportAgentKind::Isolated => "Isolated",
        TaskReportAgentKind::Design => "Design",
    }
}

/// `taskAgentsFor`: what each kind of agent of the task used.
async fn task_agents_for(context: &CommandContext, task_id: &str) -> Vec<TaskReportAgentUsage> {
    let options = TaskReportOptions {
        commit_limit: None,
        without_ledger: true,
        without_index: true,
    };
    match context.app.task_reports.read(task_id, options).await {
        Ok(report) => report.agents,
        Err(error) => {
            let reports = &context.app.reports;
            reports.report(&error, "get_task_stats", Some("agents"), false);
            Vec::new()
        }
    }
}

/// `formatCostSplit`: what each kind of agent cost, when more than one cost something.
fn cost_split(agents: &[TaskReportAgentUsage]) -> Option<String> {
    let costs: Vec<String> = agents
        .iter()
        .filter_map(|agent| {
            let cost = agent.cost_usd?.get();
            (cost > 0.0).then(|| format!("{} ${}", agent_kind_name(agent.kind), to_fixed(cost, 4)))
        })
        .collect();
    (costs.len() > 1).then(|| costs.join(", "))
}

async fn session_summaries(context: &CommandContext) -> Result<IndexMap<String, SessionSummary>> {
    let project_id = context.project_id.clone();
    ask(&*context.app.retrieval, &SessionSummaries { project_id }).await
}

fn sum(values: impl Iterator<Item = Number>) -> f64 {
    values.fold(0.0, |total, value| total + value.get())
}

/// `get_task_stats`
pub(crate) async fn get_task_stats(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    match params.filled("taskId") {
        Some(task_id) => stats_of_task(task_id, context).await,
        None => stats_of_tasks(params, context).await,
    }
}

async fn stats_of_task(task_id: &str, context: &CommandContext) -> Result<CommandResponse> {
    let (task, summary) = {
        let database = context.database()?;
        let Some(task) = resolve_task(&context.tasks(&database), task_id)? else {
            return decline(format!("Task \"{task_id}\" not found"));
        };
        let merge = |groups: Vec<_>| merge_tool_breakdowns(&groups);
        let summary = context
            .sessions(&database)
            .get_summary_for_task(&task.id, &merge)?;
        (task, summary)
    };
    let Some(summary) = summary else {
        return Ok(CommandResponse::told(
            format!("No session metrics available for \"{}\".", task.title),
            Value::Null,
        ));
    };
    let subagents = TaskSubagents {
        project_id: context.project_id.clone(),
        task_id: task.id.clone(),
    };
    // Without the worker the rest is still true.
    let subagents = ask(&*context.app.retrieval, &subagents)
        .await
        .unwrap_or_default();
    let agents = task_agents_for(context, &task.id).await;
    let split = cost_split(&agents).map_or_else(String::new, |split| format!(" ({split})"));
    let (input, output) = (
        summary.total_input_tokens.get(),
        summary.total_output_tokens.get(),
    );
    let mut lines = vec![
        format!("Stats for \"{}\":", task.title),
        format!(
            "  Tokens: {} input + {} output = {} total",
            grouped(input),
            grouped(output),
            grouped(input + output)
        ),
        format!(
            "  Cost: ${}{split}",
            to_fixed(summary.total_cost_usd.get(), 4)
        ),
        format!(
            "  Agent runtime: {}s",
            rounded(summary.duration_ms.get() / 1000.0)
        ),
        format!("  Tool calls: {}", summary.tool_call_count),
        format!("  Sessions compacted: {}", summary.compaction_count),
        format!(
            "  Lines: +{} / -{} across {} file(s)",
            summary.lines_added, summary.lines_removed, summary.files_changed
        ),
        format!("  Model: {}", summary.model_display_name),
    ];
    lines.extend(subagent_lines(&subagents));
    let mut data = match json!(summary) {
        Value::Object(members) => members,
        _ => Map::new(),
    };
    data.insert(
        "bySubagentType".to_owned(),
        json!(subagents.by_subagent_type),
    );
    data.insert("fanOuts".to_owned(), json!(subagents.fan_outs));
    data.insert("agents".to_owned(), json!(agents));
    Ok(CommandResponse::told(lines.join("\n"), Value::Object(data)))
}

fn subagent_lines(usage: &TaskSubagentUsage) -> Vec<String> {
    let TaskSubagentUsage {
        by_subagent_type,
        fan_outs,
    } = usage;
    let turns = sum(by_subagent_type.iter().map(|row| row.turn_count));
    if turns <= 0.0 {
        return Vec::new();
    }
    let subagents = Number::new(sum(by_subagent_type.iter().map(|row| row.subagent_count)));
    let nested = Number::new(sum(by_subagent_type
        .iter()
        .map(|row| row.nested_subagent_count)));
    let nested_note = if nested > 0.0 {
        format!(", {nested} nested")
    } else {
        String::new()
    };
    let mut lines = vec![format!(
        "  Subagents: {subagents} across {} turn(s){nested_note} (cost already included above)",
        grouped(turns)
    )];
    for row in by_subagent_type {
        let nested = if row.nested_subagent_count > 0.0 {
            format!(" ({} nested)", row.nested_subagent_count)
        } else {
            String::new()
        };
        lines.push(format!(
            "    {}: {} x {} turn(s){nested}, {} fresh tokens, {} cache read",
            row.agent_type.as_deref().unwrap_or("(unknown)"),
            row.subagent_count,
            row.turn_count,
            grouped(row.input_tokens.get() + row.output_tokens.get()),
            grouped(row.cache_read_tokens.get())
        ));
    }
    if fan_outs.is_empty() {
        return lines;
    }
    lines.push(format!("  Fan-outs: {}", fan_outs.len()));
    lines.extend(fan_outs.iter().take(MAX_FAN_OUT_LINES).map(fan_out_line));
    if fan_outs.len() > MAX_FAN_OUT_LINES {
        lines.push(format!("    +{} more", fan_outs.len() - MAX_FAN_OUT_LINES));
    }
    lines
}

fn fan_out_line(fan_out: &TaskFanOut) -> String {
    let when = match (&fan_out.driver_turn_uuid, fan_out.driver_ts) {
        (None, _) => "(unlinked)".to_owned(),
        (Some(_), None) => "(no timestamp)".to_owned(),
        (Some(_), Some(at)) => hour_and_minute(at),
    };
    let types = if fan_out.agent_types.is_empty() {
        "(unknown)".to_owned()
    } else {
        fan_out.agent_types.join(", ")
    };
    format!(
        "    {when} - {types} x{}, {} fresh tokens, {} cache read",
        fan_out.subagent_count,
        grouped(fan_out.input_tokens.get() + fan_out.output_tokens.get()),
        grouped(fan_out.cache_read_tokens.get())
    )
}

/// The time of day in UTC. Empty for a time that JavaScript has no date for, where the original fails.
fn hour_and_minute(at: Number) -> String {
    let time = Number::new(at.get().trunc()).as_i64();
    let time = time.and_then(|time| jiff::Timestamp::from_millisecond(time).ok());
    let text = time.map(to_iso_string).unwrap_or_default();
    text.get(11..16).unwrap_or_default().to_owned()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskStat {
    display_id: Number,
    title: String,
    status: &'static str,
    total_tokens: Number,
    cost: Number,
    duration: Number,
    tool_calls: Number,
    lines_changed: Number,
}

impl TaskStat {
    fn of(task: &Task, summary: &SessionSummary) -> Self {
        let total = |left: Number, right: Number| Number::new(left.get() + right.get());
        Self {
            display_id: task.display_id,
            title: task.title.clone(),
            status: if task.archived_at.is_some() {
                "completed"
            } else {
                "active"
            },
            total_tokens: total(summary.total_input_tokens, summary.total_output_tokens),
            cost: summary.total_cost_usd,
            duration: summary.duration_ms,
            tool_calls: summary.tool_call_count,
            lines_changed: total(summary.lines_added, summary.lines_removed),
        }
    }

    fn sort_key(&self, sort_by: &str) -> f64 {
        let key = match sort_by {
            "cost" => self.cost,
            "duration" => self.duration,
            "toolCalls" => self.tool_calls,
            "linesChanged" => self.lines_changed,
            _ => self.total_tokens,
        };
        key.get()
    }

    fn line(&self) -> String {
        let tag = if self.status == "completed" {
            "[done]"
        } else {
            "[active]"
        };
        format!(
            "- #{} {} {tag}: {} tokens, ${}, {}s, {} tool calls, {} lines changed",
            self.display_id,
            self.title,
            grouped(self.total_tokens.get()),
            to_fixed(self.cost.get(), 4),
            rounded(self.duration.get() / 1000.0),
            self.tool_calls,
            self.lines_changed
        )
    }
}

async fn stats_of_tasks(params: Params<'_>, context: &CommandContext) -> Result<CommandResponse> {
    let query = params.filled("query").map(str::to_lowercase);
    let sort_by = params.filled("sortBy").unwrap_or("tokens");
    let mut tasks = context.tasks(&*context.database()?).list_archived()?;
    let summaries = session_summaries(context).await?;
    {
        let database = context.database()?;
        let on_board = context.tasks(&database);
        for column in list_active_swimlanes(&context.swimlanes(&database))? {
            tasks.extend(on_board.list(Some(&column.id))?);
        }
    }
    let matches = |task: &Task| {
        query.as_ref().is_none_or(|query| {
            task.title.to_lowercase().contains(query)
                || task.description.to_lowercase().contains(query)
        })
    };
    let mut stats: Vec<TaskStat> = tasks
        .iter()
        .filter(|task| matches(task))
        .filter_map(|task| Some(TaskStat::of(task, summaries.get(&task.id)?)))
        .collect();
    let total_tokens = sum(stats.iter().map(|stat| stat.total_tokens));
    let total_cost = sum(stats.iter().map(|stat| stat.cost));
    let total_duration = sum(stats.iter().map(|stat| stat.duration));
    let total_tool_calls = Number::new(sum(stats.iter().map(|stat| stat.tool_calls)));
    stats.sort_by(|left, right| right.sort_key(sort_by).total_cmp(&left.sort_key(sort_by)));
    let filter_note = query.map_or_else(String::new, |query| format!(" matching \"{query}\""));
    if stats.is_empty() {
        return Ok(CommandResponse::told(
            format!("No tasks with session metrics found{filter_note}."),
            json!({ "tasks": [], "totals": null }),
        ));
    }
    let mut lines = vec![
        format!(
            "{} task(s){filter_note} with metrics (sorted by {sort_by}):",
            stats.len()
        ),
        String::new(),
    ];
    lines.extend(stats.iter().take(MAX_TASK_LINES).map(TaskStat::line));
    if stats.len() > MAX_TASK_LINES {
        lines.push(format!("  ... and {} more", stats.len() - MAX_TASK_LINES));
    }
    lines.push(String::new());
    lines.push(format!(
        "Totals: {} tokens, ${}, {}s, {total_tool_calls} tool calls",
        grouped(total_tokens),
        to_fixed(total_cost, 4),
        rounded(total_duration / 1000.0)
    ));
    let totals = json!({
        "totalTokens": Number::new(total_tokens),
        "totalCost": Number::new(total_cost),
        "totalDuration": Number::new(total_duration),
        "totalToolCalls": total_tool_calls,
    });
    Ok(CommandResponse::told(
        lines.join("\n"),
        json!({ "tasks": stats, "totals": totals }),
    ))
}

/// `sortLabelEntries`: the most used first.
fn most_used_first(counts: &LabelCounts) -> Vec<(&str, u64)> {
    let mut entries: Vec<(&str, u64)> = counts
        .iter()
        .map(|(name, count)| (name.as_str(), *count))
        .collect();
    entries.sort_by(|left, right| {
        let by_name = || left.0.encode_utf16().cmp(right.0.encode_utf16());
        right.1.cmp(&left.1).then_with(by_name)
    });
    entries
}

/// `formatLabelVocabulary`
fn label_lines(
    entries: &[(&str, u64)],
    labelled_items: u64,
    colors: &IndexMap<String, String>,
) -> Vec<String> {
    if entries.is_empty() {
        return vec!["Labels in use: none yet.".to_owned()];
    }
    let mut lines = vec![format!(
        "Labels in use ({} distinct, {labelled_items} labelled item{}):",
        entries.len(),
        if labelled_items == 1 { "" } else { "s" }
    )];
    let shown = entries.len().min(LABEL_LIMIT);
    let mut line = String::new();
    for (index, (name, uses)) in entries.iter().take(shown).enumerate() {
        let color = colors.get(*name).filter(|color| !color.is_empty());
        let color = color.map_or_else(String::new, |color| format!(" {color}"));
        let comma = if index + 1 < shown { "," } else { "" };
        let entry = format!("{name}{color} ({uses}){comma}");
        if line.is_empty() {
            line = entry;
        } else if length(&line) + 1 + length(&entry) > LABEL_WRAP_COLUMNS {
            lines.push(format!("  {line}"));
            line = entry;
        } else {
            line = format!("{line} {entry}");
        }
    }
    lines.push(format!("  {line}"));
    if entries.len() > shown {
        lines.push(format!("  ... and {} more", entries.len() - shown));
    }
    lines
}

/// `describeAgentSlots`
fn describe_agent_slots(slots: AgentSlotsReading) -> String {
    let AgentSlotsReading {
        running,
        queued,
        cap,
    } = slots;
    let scope = "Agent slots (this computer, all projects)";
    match cap {
        None => format!("{scope}: {running} running, {queued} queued, no limit."),
        Some(cap) => format!(
            "{scope}: {running} of {cap} running, {queued} queued. Set by Max concurrent sessions (default {}).",
            AppConfig::default().agent.max_concurrent_sessions
        ),
    }
}

/// `board_summary`
pub(crate) async fn board_summary(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let read = boards_to_read(params, context)?;
    let (boards, archived) = {
        let database = context.database()?;
        let columns = list_board_columns(&context.swimlanes(&database))?;
        let mut archived = context.tasks(&database).list_archived()?;
        archived.retain(|task| read.covers(&task.swimlane_id));
        (read.by_board(columns), archived)
    };
    let mut summaries = session_summaries(context).await?;
    let database = context.database()?;
    let backlog = context.backlog(&database).list()?;
    let on_board = context.tasks(&database);
    let mut label_lists: Vec<Vec<String>> =
        archived.iter().map(|task| task.labels.clone()).collect();
    label_lists.extend(backlog.iter().map(|item| item.labels.clone()));
    let (mut active_tasks, mut active_sessions) = (0, 0);
    let mut column_lines = Vec::new();
    let mut column_data = Vec::new();
    let mut covered_tasks: HashSet<String> = archived.iter().map(|task| task.id.clone()).collect();
    let columns = boards
        .iter()
        .flat_map(|of_board| of_board.iter().enumerate());
    for (index, column) in columns {
        // Several boards can each have a Review, so the columns of each are under its name.
        let board = read.board_name(&column.id);
        if let Some(board) = board.filter(|_| index == 0) {
            column_lines.push(format!("  {board}:"));
        }
        let indent = if board.is_some() { "    " } else { "  " };
        let tasks = on_board.list(Some(&column.id))?;
        let sessions = tasks
            .iter()
            .filter(|task| task.session_id.is_some())
            .count();
        active_tasks += tasks.len();
        active_sessions += sessions;
        let mut data = Map::new();
        data.insert("name".to_owned(), json!(column.name));
        if let Some(board) = board {
            data.insert("board".to_owned(), json!(board));
        }
        data.insert("role".to_owned(), json!(column.role));
        data.insert("taskCount".to_owned(), json!(tasks.len()));
        column_lines.push(if is_done(column) {
            let completed = on_board.count_archived(read.board_of_done(column))?;
            data.insert("completedCount".to_owned(), json!(completed));
            format!("{indent}{}: {completed} completed", column.name)
        } else {
            let note = match sessions {
                0 => String::new(),
                1 => " (1 active session)".to_owned(),
                more => format!(" ({more} active sessions)"),
            };
            format!("{indent}{}: {} task(s){note}", column.name, tasks.len())
        });
        column_data.push(Value::Object(data));
        for task in tasks {
            label_lists.push(task.labels);
            covered_tasks.insert(task.id);
        }
    }
    if read.is_one_of_several() {
        summaries.retain(|task_id, _| covered_tasks.contains(task_id));
    }
    let total_cost = sum(summaries.values().map(|summary| summary.total_cost_usd));
    let total_tokens = summaries.values().fold(0.0, |total, summary| {
        total + (summary.total_input_tokens.get() + summary.total_output_tokens.get())
    });
    let total_duration = sum(summaries.values().map(|summary| summary.duration_ms));
    let tally = tally_label_usage(label_lists.iter().map(|labels| Some(labels.as_slice())));
    let labels = most_used_first(&tally.counts);
    let colors = label_colors_of(context);
    let scale = priority_scale_of(context);
    let slots = context.app.agent_slots.read();

    let mut lines = vec![
        "Board Summary:".to_owned(),
        String::new(),
        "Columns:".to_owned(),
    ];
    lines.extend(column_lines);
    lines.push(String::new());
    lines.extend(label_lines(&labels, tally.labelled_items, &colors));
    lines.extend([
        format!(
            "Label palette (pick one to color a label): {}",
            describe_label_palette()
        ),
        format!(
            "Priorities: {} (0 shows nothing on a card)",
            describe_priority_scale(&scale)
        ),
        String::new(),
        format!("Active tasks: {active_tasks}"),
        format!("Backlog tasks: {}", backlog.len()),
        format!("Completed tasks: {}", archived.len()),
        format!("Active sessions: {active_sessions}"),
        describe_agent_slots(slots),
        String::new(),
        format!(
            "Cumulative metrics ({} task{} with data):",
            summaries.len(),
            if summaries.len() == 1 { "" } else { "s" }
        ),
        format!("  Total cost: ${}", to_fixed(total_cost, 4)),
        format!("  Total tokens: {}", grouped(total_tokens)),
        format!("  Total duration: {}s", rounded(total_duration / 1000.0)),
    ]);
    let label_data: Vec<Value> = labels
        .iter()
        .map(|(name, uses)| json!({ "name": name, "count": uses, "color": colors.get(*name) }))
        .collect();
    let priority_data: Vec<Value> = scale
        .iter()
        .enumerate()
        .map(|(index, entry)| json!({ "index": index, "name": entry.label }))
        .collect();
    Ok(CommandResponse::told(
        lines.join("\n"),
        json!({
            "columns": column_data,
            "labels": label_data,
            "priorities": priority_data,
            "totalActiveTasks": active_tasks,
            "backlogTasks": backlog.len(),
            "completedTasks": archived.len(),
            "activeSessions": active_sessions,
            "agentSlots": {
                "running": slots.running,
                "queued": slots.queued,
                "cap": slots.cap.map(count),
                "location": ValueLocation::Local,
            },
            "totalCost": Number::new(total_cost),
            "totalTokens": Number::new(total_tokens),
            "totalDuration": Number::new(total_duration),
        }),
    ))
}
