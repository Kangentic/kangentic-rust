//! `diagnostics-tools.ts`: the app's own logs, crashes, load and worktrees, for an agent that looks into the
//! app itself.
//!
//! The files are on the user's computer, also for a project on a host, and the answer says so.

use std::sync::{Arc, LazyLock};

use futures_util::future::BoxFuture;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::platform::Platform;
use kangentic_diagnostics::logs::append_queue::ROTATED_FILE_SUFFIX;
use kangentic_mcp_server::schema::{Schema, SchemaExt, number, object, one_of, string};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::js::{
    compare_units, first_units, parse_date, stringify, stringify_pretty, to_iso_string, trim,
};
use kangentic_shared_types::{ProcessMetrics, ProjectWorktrees, ValueLocation};
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::error::ToolError;
use crate::js::{Arguments, join, pattern, text_of};
use crate::request::forward::project_selector;
use crate::request::handler_helpers::PROJECT_SELECTOR_DESCRIPTION;
use crate::request::project_resolver::{RequestResolver, ResolvedProject, Unresolved};
use crate::request::toolbox::{Answer, Toolbox};
use crate::tools::project_tools::items;
use kangentic_git_worktrees::state::worktree_list::WorktreeBaseRefInput;

const DEFAULT_ENTRIES: usize = 200;
const DEFAULT_CRASHES: usize = 10;

/// Says which branch a worktree started from.
pub type BaseRefs = Arc<dyn Fn(&WorktreeBaseRefInput) -> Option<String> + Send + Sync>;

/// What the running app knows about itself.
pub trait RunningApp: Send + Sync {
    /// `getProcessMetrics()`
    fn process_metrics(&self) -> ProcessMetrics;

    /// `enumerateWorktrees`: the worktrees of one project, or of every project.
    fn worktrees(
        &self,
        project_id: Option<&str>,
        base_refs: BaseRefs,
    ) -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>>;
}

/// What these tools read. The app has one of these.
pub struct Diagnostics {
    pub files: Arc<dyn Files>,
    pub clock: Arc<dyn Clock>,
    pub app: Arc<dyn RunningApp>,
    /// The folder of the app's own data. It has a log too, from while no project is open.
    pub config_folder: String,
    pub platform: Platform,
    /// The time zone of a time that names none.
    pub time_zone: TimeZone,
}

/// An answer, or the reason there is none.
type Reading = Result<ToolResult, Unresolved>;

fn finished(reading: Reading) -> Answer {
    match reading {
        Ok(result) => Ok(result),
        Err(Unresolved::Refused(why)) => Ok(ToolResult::error(why)),
        Err(Unresolved::Failed(error)) => Err(error),
    }
}

fn project_of(resolver: &RequestResolver, call: &ToolCall) -> Result<ResolvedProject, Unresolved> {
    resolver.resolve_project(call.arguments.text("project"))
}

/// The answer about a file of this computer. An agent on a host is told whose it is.
fn local_result(project: &ResolvedProject, text: &str, entries: &[Value]) -> ToolResult {
    let note = match project.context.agent_paths().location() {
        ValueLocation::Host => "[From Kangentic on the user's computer, not your host]\n",
        ValueLocation::Local => "",
    };
    // Keys and numbers the way JavaScript has them once it read the file.
    let entries: Vec<_> = entries
        .iter()
        .filter_map(|entry| parse_json(&stringify(entry)).ok())
        .collect();
    let mut structured = items(json!(entries));
    structured.insert("location".to_owned(), json!(ValueLocation::Local));
    ToolResult {
        structured: Some(structured),
        ..ToolResult::text(format!("{note}{text}"))
    }
}

/// ` for <value>`, when there is one. An empty text counts as none.
fn clause(words: &str, value: Option<&str>) -> String {
    value
        .filter(|value| !value.is_empty())
        .map_or_else(String::new, |value| format!(" {words} {value}"))
}

/// The entries in the order of their time. One without a time stays behind the one before it.
fn in_time_order(entries: Vec<Value>) -> Vec<Value> {
    let mut last = String::new();
    let mut timed: Vec<(String, Value)> = Vec::with_capacity(entries.len());
    for entry in entries {
        if let Some(time) = entry["ts"].as_str() {
            time.clone_into(&mut last);
        }
        timed.push((last.clone(), entry));
    }
    timed.sort_by(|(left, _), (right, _)| compare_units(left, right));
    timed.into_iter().map(|(_, entry)| entry).collect()
}

/// `[time] [source] [level] words`
fn log_line(entry: &Value) -> Result<String, ToolError> {
    let text = |name| {
        entry
            .get(name)
            .map_or_else(|| "undefined".to_owned(), text_of)
    };
    // An entry the app did not write fails the call, as it does in the original.
    let args = match entry.get("args") {
        Some(Value::Array(args)) => Ok(args),
        None => Err("Cannot read properties of undefined (reading 'join')"),
        Some(Value::Null) => Err("Cannot read properties of null (reading 'join')"),
        Some(_) => Err("entry.args.join is not a function"),
    };
    let args = args.map_err(ToolError::type_error)?;
    Ok(format!(
        "[{}] [{}] [{}] {}",
        text("ts"),
        text("source"),
        text("level"),
        join(args, " ")
    ))
}

/// A line that holds only `null` fails the call, as it does in the original.
fn refuse_null(entries: &[Value]) -> Result<(), ToolError> {
    if entries.iter().any(Value::is_null) {
        return Err(ToolError::type_error(
            "Cannot read properties of null (reading 'ts')",
        ));
    }
    Ok(())
}

/// `Date.parse(text)`, with the forms a log or another program writes: an offset with no colon, and spaces for
/// the `T`. After spaces the original also takes a short offset, such as `+00`, and one no place has.
fn parse_time(text: &str, zone: &TimeZone) -> Option<i64> {
    static BARE_OFFSET: LazyLock<Regex> =
        LazyLock::new(|| pattern("^([0-9-]{10}T[0-9:.]+[+-][0-9]{2})([0-9]{2})$"));
    static SPACED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(concat!(
            "^([0-9-]{10}) +([0-9]{2}:[0-9]{2}(?::[0-9]{2}(?:[.][0-9]+)?)?) *",
            "(?:(Z)|([+-])([0-9]{1,2}?)(?::([0-9]{0,2})|([0-9]{2}))?)?$"
        ))
    });
    // The original takes a small `t` and `z` too.
    let text = &*text.to_ascii_uppercase();
    if let Some(parts) = BARE_OFFSET.captures(text) {
        return parse_date(&format!("{}:{}", &parts[1], &parts[2]), zone);
    }
    let Some(parts) = SPACED.captures(text) else {
        return parse_date(text, zone);
    };
    let (day, time) = (&parts[1], &parts[2]);
    let Some(sign) = parts.get(4) else {
        let utc = if parts.get(3).is_some() { "Z" } else { "" };
        return parse_date(&format!("{day}T{time}{utc}"), zone);
    };
    let number = |group| -> i64 {
        parts
            .get(group)
            .map_or(0, |part| part.as_str().parse().unwrap_or(0))
    };
    if number(6) > 59 {
        return None;
    }
    let offset = (number(5) * 60 + number(6) + number(7)) * 60_000;
    let offset = if sign.as_str() == "-" {
        -offset
    } else {
        offset
    };
    Some(parse_date(&format!("{day}T{time}Z"), zone)? - offset)
}

/// The last `limit` of the entries.
fn tail(mut entries: Vec<Value>, limit: usize) -> Vec<Value> {
    entries.split_off(entries.len().saturating_sub(limit))
}

impl Diagnostics {
    fn today(&self) -> String {
        let now = Timestamp::from_millisecond(self.clock.now_ms()).unwrap_or(Timestamp::UNIX_EPOCH);
        first_units(&to_iso_string(now), "2026-01-01".len()).to_owned()
    }

    /// The earliest time an entry may have, or `None` when every time will do.
    /// The original also takes a time in words, such as `March 4, 2026`, one with single digits, such as
    /// `2026-3-4 9:05`, and a named zone, because `Date.parse` does. Here those get the answer that asks for an
    /// ISO time.
    fn since(&self, call: &ToolCall, name: &str) -> Result<Option<i64>, Unresolved> {
        let given = call.arguments.text(name).unwrap_or_default();
        if trim(given).is_empty() {
            return Ok(None);
        }
        parse_time(trim(given), &self.time_zone).map(Some).ok_or_else(|| {
            Unresolved::Refused(format!(
                "`{name}` \"{given}\" is not a time. Send an ISO 8601 time, such as 2026-12-01T16:45:40Z or 2026-12-01T11:45:40-05:00."
            ))
        })
    }

    /// Whether an entry is from then or later. One whose time cannot be read is kept.
    fn is_at_or_after(&self, entry: &Value, since: Option<i64>) -> bool {
        let (Some(since), Some(time)) = (since, entry["ts"].as_str()) else {
            return true;
        };
        parse_time(time, &self.time_zone).is_none_or(|time| time >= since)
    }

    fn logs_of(&self, project: &ResolvedProject) -> String {
        let folder = project.context.agent_paths().shell_folder;
        self.platform.join(&[&folder, ".kangentic", "logs"])
    }

    /// The entries of a file with one on each line. A line that is not JSON is left out.
    fn entries_of(&self, file: &str) -> Vec<Value> {
        let Ok(bytes) = self.files.read(file) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&bytes);
        let lines = text.split('\n').filter(|line| !trim(line).is_empty());
        lines.filter_map(|line| parse_json(line).ok()).collect()
    }

    fn tail_logs(&self, resolver: &RequestResolver, call: &ToolCall) -> Reading {
        let project = project_of(resolver, call)?;
        let given = |name| call.arguments.text(name);
        let date = given("date").map_or_else(|| self.today(), str::to_owned);
        let name = format!("{date}.log");
        let file = self.platform.join(&[&self.logs_of(&project), &name]);
        let app_file = self.platform.join(&[&self.config_folder, "logs", &name]);
        let since = self.since(call, "since")?;
        let mut entries = self.entries_of(&file);
        entries.extend(self.entries_of(&app_file));
        refuse_null(&entries).map_err(Unresolved::Failed)?;
        let mut entries = in_time_order(entries);
        let has = |entry: &Value, member: &str| {
            call.arguments
                .text(member)
                .is_none_or(|wanted| entry[member] == wanted)
        };
        entries.retain(|entry| {
            self.is_at_or_after(entry, since) && has(entry, "level") && has(entry, "source")
        });
        let entries = tail(
            entries,
            call.arguments.whole("limit").unwrap_or(DEFAULT_ENTRIES),
        );
        if entries.is_empty() {
            let (on, after) = (
                clause("for", given("date")),
                clause("since", given("since")),
            );
            let text = format!("No log entries{on}{after} in {file} or {app_file}.");
            return Ok(local_result(&project, &text, &[]));
        }
        let lines: Vec<_> = entries
            .iter()
            .map(log_line)
            .collect::<Result<_, _>>()
            .map_err(Unresolved::Failed)?;
        Ok(local_result(&project, &lines.join("\n"), &entries))
    }

    fn recent_crashes(&self, resolver: &RequestResolver, call: &ToolCall) -> Reading {
        let project = project_of(resolver, call)?;
        let since = self.since(call, "sinceTs")?;
        let folders = [
            self.platform.join(&[&self.logs_of(&project), "crashes"]),
            self.platform
                .join(&[&self.config_folder, "logs", "crashes"]),
        ];
        let mut files = Vec::new();
        for folder in &folders {
            let names = self.files.names_in(folder).unwrap_or_default();
            let records = names.into_iter().filter(|name| name.ends_with(".json"));
            files.extend(records.map(|name| (folder, name)));
        }
        if files.is_empty() {
            let on = clause("for project", call.arguments.text("project"));
            return Ok(local_result(
                &project,
                &format!("No crashes recorded{on}."),
                &[],
            ));
        }
        files.sort_by(|(_, left), (_, right)| compare_units(right, left));
        let read = |(folder, name): &(&String, String)| {
            let bytes = self.files.read(&self.platform.join(&[folder, name])).ok()?;
            let record = parse_json(&String::from_utf8_lossy(&bytes)).ok()?;
            (!record.is_null() && self.is_at_or_after(&record, since)).then_some(record)
        };
        let limit = call.arguments.whole("limit").unwrap_or(DEFAULT_CRASHES);
        let records: Vec<Value> = files.iter().filter_map(read).take(limit).collect();
        if records.is_empty() {
            return Ok(local_result(&project, "No matching crashes.", &[]));
        }
        Ok(local_result(
            &project,
            &stringify_pretty(&json!(records)),
            &records,
        ))
    }

    fn ipc_log(&self, resolver: &RequestResolver, call: &ToolCall) -> Reading {
        let project = project_of(resolver, call)?;
        let since = self.since(call, "since")?;
        let given = |name| call.arguments.text(name);
        let date = given("date").map_or_else(|| self.today(), str::to_owned);
        let name = format!("ipc-{date}.jsonl");
        let file = self.platform.join(&[&self.logs_of(&project), &name]);
        let mut entries = self.entries_of(&format!("{file}{ROTATED_FILE_SUFFIX}"));
        entries.extend(self.entries_of(&file));
        refuse_null(&entries).map_err(Unresolved::Failed)?;
        let channel = given("channel").filter(|channel| !channel.is_empty());
        entries.retain(|entry| {
            self.is_at_or_after(entry, since)
                && channel.is_none_or(|channel| entry["channel"] == channel)
        });
        let entries = tail(
            entries,
            call.arguments.whole("limit").unwrap_or(DEFAULT_ENTRIES),
        );
        if entries.is_empty() {
            let (on, over) = (clause("for", given("date")), clause("on channel", channel));
            let text = format!(
                "No IPC entries{on}{over}. Settings -> Developer -> Record IPC Traffic must be on; the recorder writes only while the toggle is enabled."
            );
            return Ok(local_result(&project, &text, &[]));
        }
        let lines: Vec<_> = entries.iter().map(stringify).collect();
        Ok(local_result(&project, &lines.join("\n"), &entries))
    }
}

fn log_date() -> Schema {
    string()
        .optional()
        .describe("Log date in `YYYY-MM-DD` format. Defaults to today (UTC).")
}

fn since() -> Schema {
    string()
        .optional()
        .describe("Return only entries with `ts >= since` (ISO 8601). Default: no lower bound.")
}

fn entry_limit() -> Schema {
    number()
        .int()
        .positive()
        .max(2000)
        .optional()
        .describe("Maximum number of entries to return. Default: 200, max: 2000.")
}

type Read = fn(&Diagnostics, &RequestResolver, &ToolCall) -> Reading;

/// Adds a tool that reads files, off the threads that answer requests.
fn add_reader(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    diagnostics: &Arc<Diagnostics>,
    definition: Definition,
    read: Read,
) {
    let (resolver, diagnostics) = (Arc::clone(resolver), Arc::clone(diagnostics));
    tools.add(definition, move |call| {
        let (resolver, diagnostics) = (Arc::clone(&resolver), Arc::clone(&diagnostics));
        let reading =
            tokio::task::spawn_blocking(move || finished(read(&diagnostics, &resolver, &call)));
        async move {
            reading
                .await
                .unwrap_or_else(|error| Err(ToolError::new(&error.to_string())))
        }
    });
}

pub fn register(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    diagnostics: &Arc<Diagnostics>,
) {
    add_reader(
        tools,
        resolver,
        diagnostics,
        Definition::new("kangentic_tail_logs")
            .description(
                "Read recent lines from the kangentic console log at \
                `<projectRoot>/.kangentic/logs/<YYYY-MM-DD>.log`, merged with the app's global config-dir \
                fallback (`<configDir>/logs/<YYYY-MM-DD>.log`, where the log mirror writes while no \
                project is open, so global subsystems such as the mobile bridge keep their trace across \
                the gap). Errors and warnings are always captured; info/debug are captured only when \
                Settings → Developer → Persist Console Logs is on. Useful for diagnosing \"the action \
                didn't work\" or following up on a console.error trace. Pass `project` to read another \
                project's logs.",
            )
            .arguments(
                object()
                    .field("date", log_date())
                    .field("since", since())
                    .field(
                        "level",
                        one_of(["error", "warn", "info", "debug", "log"])
                            .optional()
                            .describe("Filter by log level."),
                    )
                    .field(
                        "source",
                        one_of(["main", "renderer", "preload"])
                            .optional()
                            .describe("Filter by log source."),
                    )
                    .field("limit", entry_limit())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Diagnostics::tail_logs,
    );
    add_reader(
        tools,
        resolver,
        diagnostics,
        Definition::new("kangentic_get_recent_crashes")
            .description(
                "List recent crash records from `<projectRoot>/.kangentic/logs/crashes/`, merged with the \
                app's global config-dir fallback (crash-capture.ts writes there when no project was open \
                at crash time, e.g. at very first launch). Each record contains the timestamp, kind \
                (main-uncaught-exception, render-process-gone, gpu-process-gone, preload-error, \
                renderer-window-error, etc.), source-mapped stack, and version info captured at crash \
                time. Always-on capture; no toggle required. Pass `project` to inspect another project's \
                crashes.",
            )
            .arguments(
                object()
                    .field(
                        "limit",
                        number()
                            .int()
                            .positive()
                            .max(50)
                            .optional()
                            .describe("Maximum number of crash records to return. Default: 10, max: 50."),
                    )
                    .field(
                        "sinceTs",
                        string().optional().describe(
                            "Return only crashes with `ts >= sinceTs` (ISO 8601). Default: no lower \
                            bound.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Diagnostics::recent_crashes,
    );
    let app = Arc::clone(&diagnostics.app);
    tools.add(
        Definition::new("kangentic_get_process_metrics")
            .description(
                "Snapshot of memory + CPU usage per Electron process (main, renderer, GPU, utility, etc.) \
                plus version + uptime info. Useful when investigating \"why is kangentic slow / heavy\" or \
                filing a bug report. Reads live state from the running app on the user's computer, never a \
                remote host; not project-scoped.",
            )
            .arguments(object())
            .access(Access::ReadOnly),
        move |_| {
            let metrics = json!(app.process_metrics());
            async move {
                let mut structured = Map::new();
                structured.insert("location".to_owned(), json!(ValueLocation::Local));
                if let Value::Object(metrics) = metrics {
                    structured.extend(metrics);
                }
                Ok(ToolResult {
                    structured: Some(structured.clone()),
                    ..ToolResult::text(stringify_pretty(&Value::Object(structured)))
                })
            }
        },
    );
    add_reader(
        tools,
        resolver,
        diagnostics,
        Definition::new("kangentic_get_ipc_log")
            .description(
                "Read recent IPC traffic from `<projectRoot>/.kangentic/logs/ipc-<YYYY-MM-DD>.jsonl`. Each \
                entry has channel, args, result, durationMs, and (on failure) error. Inbound \
                `ipcMain.handle` invocations (renderer -> main) leave `direction` absent; outbound \
                `webContents.send` pushes (main -> renderer, e.g. `task:createdByAgent` board-invalidation \
                events) set `direction: \"out\"` and, when the push was dropped because the window was \
                destroyed, an `error` with name `PushDropped`. Only available when Settings → Developer → \
                Record IPC Traffic is on. Channels carrying secrets (settings writes, MCP config, auth) \
                are stored as `{ redacted: true, channel }`. An oversized args/result (e.g. a large list) \
                is stored as `{ truncated: true, serializedChars, preview }` instead of the full payload; \
                with `atLeast: true`, `serializedChars` is a lower bound, because the recorder stopped \
                counting at its cap. Pass `project` to inspect another project.",
            )
            .arguments(
                object()
                    .field("date", log_date())
                    .field("since", since())
                    .field(
                        "channel",
                        string()
                            .optional()
                            .describe("Filter to a single IPC channel (e.g. `task:create`)."),
                    )
                    .field("limit", entry_limit())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Diagnostics::ipc_log,
    );
    let (resolver, app) = (Arc::clone(resolver), Arc::clone(&diagnostics.app));
    tools.add(
        Definition::new("kangentic_list_worktrees")
            .description(
                "Enumerate worktrees for one or every registered project. Each record carries path, \
                branch, the base branch its work is based on (`baseRef`: the task's base, else the base it \
                was cut from, else the project default; the main checkout included), dirty flag, commits \
                ahead/behind that base (the branch's own upstream only when no base resolves), and \
                last-commit timestamp. Pure read-only, never fetches - useful for finding a task's branch, \
                locating dirty work, or checking whether a tree is behind the base it was cut from. Pass \
                `project` to limit to one project; omit to enumerate every project.",
            )
            .arguments(object().field(
                "project",
                string().optional().describe(format!(
                    "{PROJECT_SELECTOR_DESCRIPTION} When omitted, enumerates worktrees \
                    across every registered project."
                )),
            ))
            .access(Access::ReadOnly),
        move |call| {
            let project = match call.arguments.text("project") {
                None | Some("") => Ok(None),
                Some(_) => project_of(&resolver, &call).map(Some),
            };
            let work = project.map(|project| {
                let resolver = Arc::clone(&resolver);
                let project_id = project.map(|project| project.project_id);
                let base_refs = move |input: &WorktreeBaseRefInput| resolver.worktree_base_ref(input);
                app.worktrees(project_id.as_deref(), Arc::new(base_refs))
            });
            async move {
                let worktrees = match work {
                    Ok(work) => json!(work.await?),
                    Err(unresolved) => return finished(Err(unresolved)),
                };
                Ok(ToolResult {
                    structured: Some(items(worktrees.clone())),
                    ..ToolResult::text(stringify_pretty(&worktrees))
                })
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::in_time_order;

    #[test]
    fn orders_the_entries_by_their_time_and_leaves_one_without_a_time_among_its_neighbors() {
        let at = |time: &str| json!({ "ts": time });
        let untimed = json!({ "message": "by hand" });
        let of_two_files = vec![at("1"), untimed.clone(), at("3"), at("2")];
        assert_eq!(
            in_time_order(of_two_files),
            [at("1"), untimed, at("2"), at("3")]
        );
    }
}
