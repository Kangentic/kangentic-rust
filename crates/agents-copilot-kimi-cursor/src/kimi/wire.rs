//! `wire.jsonl`, where Kimi writes everything an agent does, as events of a session.

use std::collections::HashMap;

use kangentic_agent_common::clock::Clock;
use kangentic_shared_domain::activity_engine::NO_ACTIVITY_HOLD_FLAG;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Activity, AgentTool, EventType, IdleReason, Number, PermissionWaitKind, SessionEvent, SessionUsageModel,
    SessionUsagePatch, SessionUsagePatchContextWindow,
};
use serde_json::Value;

use super::config_toml::KimiModelEntry;
use crate::SessionReading;
use crate::json::{Record, filled_text, is_true, number, object, parse, parse_record, text};
use crate::text::{first_units, lines};

/// The start of what Kimi tells its agent when the plan was approved.
const APPROVED_PLAN_PREFIX: &str = "Exited plan mode.";
const TOOL_FALLBACK_NAME: &str = "tool";
const SUBAGENT_FALLBACK_NAME: &str = "subagent";

/// Finds the model a config names so.
pub type ModelByAlias<'a> = dyn Fn(&str) -> Option<KimiModelEntry> + 'a;

/// What [`parse_wire_jsonl`] knows beside the lines.
pub struct WireParseOptions<'a> {
    pub clock: &'a dyn Clock,
    /// `HOOK_DETAIL_CAP`
    pub detail_cap: usize,
    /// The model the config names so. The original asks for its window and for its name.
    pub model_by_alias: Option<&'a ModelByAlias<'a>>,
    /// The tools that run, by the id of their call, kept from one part of the file to the next. Without it every
    /// tool is called `Bash`.
    pub open_tool_names: Option<&'a mut HashMap<String, String>>,
    pub reports_background_commands: bool,
}

#[derive(Default)]
struct UsageCapture {
    window: SessionUsagePatchContextWindow,
    model_id: Option<String>,
    model_display_name: Option<String>,
}

fn event(ts: Number, kind: EventType) -> SessionEvent {
    SessionEvent {
        ts,
        r#type: kind.into(),
        tool: None,
        detail: None,
        tool_id: None,
        subagent_id: None,
        plan_mode: None,
        no_activity_hold: None,
        expires_after_ms: None,
        urls: None,
        urls_title: None,
        urls_missing: None,
        launches_subagent: None,
        wait_kind: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
    }
}

fn event_with(ts: Number, kind: EventType, detail: impl Into<String>) -> SessionEvent {
    SessionEvent {
        detail: Some(detail.into()),
        ..event(ts, kind)
    }
}

/// `parseWireJsonl(content, mode, options)`. The mode says nothing there either.
#[must_use]
pub fn parse_wire_jsonl(content: &str, mut options: WireParseOptions<'_>) -> SessionReading {
    let mut events = Vec::new();
    let mut activity = None;
    let mut usage = UsageCapture::default();
    for line in lines(content) {
        let Some(record) = parse_record(line) else {
            continue;
        };
        let Some(kind) = text(&record, "type") else {
            continue;
        };
        let ts = parse_record_time(record.get("time"), options.clock);
        match kind {
            "turn.prompt" | "turn.steer" => {
                activity = Some(Activity::Thinking);
                if let Some(prompt) = record.get("input").and_then(content_parts_text) {
                    events.push(event_with(ts, EventType::Prompt, prompt));
                }
            }
            "turn.ended" => {
                activity = None;
                if let Some(open) = options.open_tool_names.as_deref_mut() {
                    open.clear();
                }
                events.push(match text(&record, "reason") {
                    Some("cancelled") => event(ts, EventType::Interrupted),
                    Some("failed") => event_with(ts, EventType::TurnFailed, turn_error_detail(&record)),
                    _ => event(ts, EventType::Idle),
                });
            }
            "turn.step.retrying" => {
                let name = filled_text(&record, "errorName").unwrap_or("retry");
                events.push(event_with(ts, EventType::TurnRetrying, name));
            }
            "turn.step.interrupted" => {
                let reason = text(&record, "reason").unwrap_or("interrupted");
                let detail = format!("step interrupted: {reason}");
                events.push(event_with(ts, EventType::Notification, detail));
            }
            "context.append_loop_event" => {
                let Some(loop_event) = object(&record, "event") else {
                    continue;
                };
                match text(loop_event, "type") {
                    Some("step.begin") => activity = Some(Activity::Thinking),
                    Some("step.end") => apply_token_usage(loop_event, &mut usage),
                    Some("tool.call") => events.push(tool_start(loop_event, ts, &mut options)),
                    Some("tool.result") => events.push(tool_end(loop_event, ts, &mut options)),
                    _ => {}
                }
            }
            "interaction.request" => {
                let wait_kind = match text(&record, "kind") {
                    Some("approval") => PermissionWaitKind::Approval,
                    Some("question") => PermissionWaitKind::Question,
                    _ => continue,
                };
                activity = None;
                events.push(SessionEvent {
                    wait_kind: Some(wait_kind.into()),
                    ..event_with(ts, EventType::Idle, IdleReason::Permission.as_str())
                });
            }
            "interaction.resolved" => activity = Some(Activity::Thinking),
            "subagent.spawned" => {
                let name = filled_text(&record, "subagentName").unwrap_or(SUBAGENT_FALLBACK_NAME);
                events.push(SessionEvent {
                    subagent_id: filled_text(&record, "subagentId").map(str::to_owned),
                    ..event_with(ts, EventType::SubagentStart, name)
                });
            }
            "subagent.completed" | "subagent.failed" | "subagent.cancelled" => {
                let id = filled_text(&record, "subagentId");
                events.push(SessionEvent {
                    subagent_id: id.map(str::to_owned),
                    ..event_with(ts, EventType::SubagentStop, id.unwrap_or(SUBAGENT_FALLBACK_NAME))
                });
            }
            "task.started" | "task.terminated" if options.reports_background_commands => {
                let info = object(&record, "info");
                events.extend(info.and_then(|info| background_command_event(kind, info, ts)));
            }
            "full_compaction.begin" => {
                activity = Some(Activity::Thinking);
                events.push(event(ts, EventType::Compact));
            }
            "plan_mode.enter" => events.push(event_with(ts, EventType::Notification, "plan mode on")),
            "plan_mode.exit" => events.push(event_with(ts, EventType::Notification, "plan mode off")),
            "token_counting.measured"
            | "token_counting.rebased"
            | "token_counting.truncated"
            | "token_counting.turn_recorded" => {
                if let Some(tokens) = number(&record, "tokens") {
                    usage.window.used_tokens = Some(Number::new(tokens));
                }
            }
            "llm.request" => apply_model(&record, &mut usage, options.model_by_alias),
            "usage.record" => {
                if usage.model_id.is_none()
                    && let Some(model) = filled_text(&record, "model")
                {
                    usage.model_id = Some(model.to_owned());
                    usage.model_display_name = Some(model.to_owned());
                }
            }
            _ => {}
        }
    }
    SessionReading {
        usage: build_usage(usage),
        events,
        activity,
    }
}

fn apply_model(record: &Record, usage: &mut UsageCapture, model_by_alias: Option<&ModelByAlias<'_>>) {
    let alias = filled_text(record, "modelAlias");
    let Some(id) = alias.or_else(|| filled_text(record, "model")) else {
        return;
    };
    let configured = alias.and_then(|alias| model_by_alias?(alias));
    if let Some(window) = configured.as_ref().and_then(|model| model.max_context_size)
        && window.get() > 0.0
    {
        usage.window.context_window_size = Some(window);
    }
    usage.model_id = Some(id.to_owned());
    let name = configured.and_then(|model| model.display_name);
    usage.model_display_name = Some(name.unwrap_or_else(|| id.to_owned()));
}

fn background_command_event(kind: &str, info: &Record, ts: Number) -> Option<SessionEvent> {
    if text(info, "kind") != Some("process") {
        return None;
    }
    let task_id = filled_text(info, "taskId")?;
    let is_start = kind == "task.started";
    let is_flagged = is_start && text(info, "command").is_some_and(|it| it.contains(NO_ACTIVITY_HOLD_FLAG));
    let kind = if is_start {
        EventType::BackgroundShellStart
    } else {
        EventType::BackgroundShellEnd
    };
    Some(SessionEvent {
        tool: Some(AgentTool::Bash.as_str().to_owned()),
        no_activity_hold: is_flagged.then_some(true),
        ..event_with(ts, kind, task_id)
    })
}

fn tool_start(loop_event: &Record, ts: Number, options: &mut WireParseOptions<'_>) -> SessionEvent {
    let name = filled_text(loop_event, "name").unwrap_or(TOOL_FALLBACK_NAME);
    let tool_id = filled_text(loop_event, "toolCallId");
    let command = (name == AgentTool::Bash.as_str())
        .then(|| shell_command(loop_event.get("args")))
        .flatten();
    // A plan that is still open is no `ExitPlanMode`, because the owner may refuse it.
    let mut tool = AgentTool::Bash.as_str();
    if name != AgentTool::ExitPlanMode.as_str()
        && let (Some(open), Some(id)) = (options.open_tool_names.as_deref_mut(), tool_id)
    {
        tool = name;
        if tool != AgentTool::Bash.as_str() {
            open.insert(id.to_owned(), tool.to_owned());
        }
    }
    let detail = match &command {
        Some(command) => first_units(command, options.detail_cap),
        None => name.to_owned(),
    };
    SessionEvent {
        tool: Some(tool.to_owned()),
        tool_id: tool_id.map(str::to_owned),
        ..event_with(ts, EventType::ToolStart, detail)
    }
}

fn tool_end(loop_event: &Record, ts: Number, options: &mut WireParseOptions<'_>) -> SessionEvent {
    let tool_id = filled_text(loop_event, "toolCallId");
    let result = object(loop_event, "result");
    let is_error = result.is_some_and(|result| is_true(result, "isError"));
    let output = result.and_then(|result| content_parts_text(result.get("output")?));
    let plan_approved =
        !is_error && output.is_some_and(|output| js::trim_start(&output).starts_with(APPROVED_PLAN_PREFIX));
    let open_tool = tool_id.and_then(|id| options.open_tool_names.as_deref_mut()?.remove(id));
    let tool = if plan_approved {
        AgentTool::ExitPlanMode.as_str().to_owned()
    } else {
        open_tool.unwrap_or_else(|| AgentTool::Bash.as_str().to_owned())
    };
    SessionEvent {
        tool: Some(tool),
        tool_id: tool_id.map(str::to_owned),
        ..event_with(ts, EventType::ToolEnd, if is_error { "error" } else { "ok" })
    }
}

fn apply_token_usage(loop_event: &Record, usage: &mut UsageCapture) {
    let Some(tokens) = object(loop_event, "usage") else {
        return;
    };
    let input_other = number(tokens, "inputOther");
    let cache_read = number(tokens, "inputCacheRead");
    let cache_creation = number(tokens, "inputCacheCreation");
    let cached = cache_read.unwrap_or(0.0) + cache_creation.unwrap_or(0.0);
    let has_cached = cache_read.is_some() || cache_creation.is_some();
    if input_other.is_some() || has_cached {
        usage.window.total_input_tokens = Some(Number::new(input_other.unwrap_or(0.0) + cached));
    }
    if has_cached {
        usage.window.cache_tokens = Some(Number::new(cached));
    }
    if let Some(output) = number(tokens, "output") {
        usage.window.total_output_tokens = Some(Number::new(output));
    }
}

/// Only what the lines told, because the report is merged into what is known.
fn build_usage(captured: UsageCapture) -> Option<SessionUsagePatch> {
    let UsageCapture {
        mut window,
        model_id,
        model_display_name,
    } = captured;
    if let (Some(used), Some(size)) = (window.used_tokens, window.context_window_size) {
        window.used_percentage = Some(Number::new(used.get() / size.get() * 100.0));
    }
    let context_window = (window != SessionUsagePatchContextWindow::default()).then_some(window);
    let model = model_id.map(|id| SessionUsageModel {
        display_name: model_display_name.unwrap_or_else(|| id.clone()),
        id,
        effort: None,
        reported_by_agent: Some(true),
    });
    (context_window.is_some() || model.is_some()).then(|| SessionUsagePatch {
        context_window,
        model,
        ..SessionUsagePatch::default()
    })
}

/// The text of a message, or `None` when it holds none.
#[must_use]
pub fn content_parts_text(value: &Value) -> Option<String> {
    let is_filled = |text: &&str| !js::trim(text).is_empty();
    match value {
        Value::String(text) => Some(text.as_str()).filter(is_filled).map(str::to_owned),
        Value::Array(parts) => {
            let texts = parts.iter().filter_map(|part| {
                let part = part
                    .as_object()
                    .filter(|part| text(part, "type") == Some("text"))?;
                text(part, "text").filter(is_filled)
            });
            let texts: Vec<&str> = texts.collect();
            (!texts.is_empty()).then(|| texts.join("\n"))
        }
        _ => None,
    }
}

/// The command of a shell call, whose arguments may be JSON inside a text.
fn shell_command(arguments: Option<&Value>) -> Option<String> {
    let arguments = arguments?;
    let parsed = arguments.as_str().map(parse);
    let arguments = match &parsed {
        Some(parsed) => parsed.as_ref()?,
        None => arguments,
    };
    let command = arguments
        .as_object()
        .and_then(|arguments| text(arguments, "command"))?;
    (!js::trim(command).is_empty()).then(|| command.to_owned())
}

fn turn_error_detail(record: &Record) -> &str {
    let error = object(record, "error");
    let detail = error.and_then(|error| {
        let mut fields = ["name", "code", "message"].into_iter();
        fields.find_map(|field| filled_text(error, field))
    });
    detail.unwrap_or("failed")
}

/// `parseRecordTime(value)`: milliseconds from seconds or milliseconds, or now.
#[must_use]
pub fn parse_record_time(value: Option<&Value>, clock: &dyn Clock) -> Number {
    let time = value.and_then(Value::as_f64).filter(|time| *time > 0.0);
    Number::new(match time {
        Some(time) if time > 1e12 => js::round(time),
        Some(time) => js::round(time * 1000.0),
        None => clock.now_ms() as f64,
    })
}
