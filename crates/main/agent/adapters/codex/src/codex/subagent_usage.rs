//! `subagent-usage.ts`: the tokens of the agents a Codex session started.
//!
//! Each of them is a thread with a rollout of its own, in the folder of the day it started, beside the rollouts of
//! all other sessions. The first line of a rollout says whose it is. The rollout of the thread that started it holds
//! the `spawn_agent` call, and the output of that call names it: by its thread, or by a path that can be used again.
//!
//! A host's rollouts are not here, except the session's own. So there is no answer for a session on a host.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_launch::conversation::stream_jsonl_records;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, TranscriptTurnUsage};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::session_history_parser::{FirstLine, read_first_line};
use super::transcript_parser::{locate_codex_transcript_file, sessions_dir};
use super::transcript_usage::{codex_turn_usage, is_empty_turn_usage};
use crate::Machine;
use crate::json::{Record, filled_text, number, object, parse_record, text};
use crate::shared::{js_regex, locked};

/// `CODEX_SUBAGENT_SPAWN_TOOL`: the tool that starts an agent.
pub const CODEX_SUBAGENT_SPAWN_TOOL: &str = "spawn_agent";

/// The first line holds all of the model's instructions.
const HEAD_MAX_BYTES: usize = 1024 * 1024;
const HEADS_LIMIT: usize = 4096;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The tokens of one response of an agent that another agent started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentUsageTurn {
    /// The same at every read, and unlike the name of any turn of the session itself.
    pub turn_uuid: String,
    pub subagent_id: String,
    pub agent_type: Option<String>,
    /// 1 for an agent the session itself started.
    pub spawn_depth: Option<Number>,
    /// The call that started this agent.
    pub parent_tool_use_id: Option<String>,
    /// In milliseconds since 1970.
    pub ts: Option<Number>,
    pub model: Option<String>,
    pub usage: TranscriptTurnUsage,
}

/// A call that started an agent, and the turn it was made in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentSpawnLink {
    pub tool_use_id: String,
    pub turn_uuid: String,
}

/// Tells whether the rollouts of a session's agents changed, without reading them whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentTranscriptSignature {
    pub file_count: Number,
    pub total_size: Number,
    pub max_mtime_ms: Number,
}

/// What the agents of a session used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSubagentUsage {
    /// `false` when the session's rollout is not here, or it started no agent.
    pub directory_present: bool,
    /// `false` when a rollout could not be read to its end, so another read has more.
    pub complete: bool,
    pub source_path: String,
    pub turns: Vec<SubagentUsageTurn>,
    /// The calls these agents started others with.
    pub spawn_links: Vec<SubagentSpawnLink>,
}

/// What the first line of a rollout says about its thread.
#[derive(Debug)]
struct RolloutHead {
    thread_id: String,
    /// The session at the root, however deep the thread is. Older builds wrote none.
    session_id: Option<String>,
    parent_thread_id: Option<String>,
    is_subagent: bool,
    agent_type: Option<String>,
    depth: Option<f64>,
    /// `/root/<task name>`
    agent_path: Option<String>,
}

impl RolloutHead {
    fn parse(line: &str) -> Option<Self> {
        let record = parse_record(line)?;
        if text(&record, "type") != Some("session_meta") {
            return None;
        }
        let payload = object(&record, "payload")?;
        let subagent = object(payload, "source").and_then(|source| source.get("subagent"));
        let subagent = subagent.filter(|subagent| !subagent.is_null());
        let spawn = subagent
            .and_then(Value::as_object)
            .and_then(|subagent| object(subagent, "thread_spawn"));
        let of_payload = |key| filled_text(payload, key).map(str::to_owned);
        let of_spawn = |key| {
            spawn
                .and_then(|spawn| filled_text(spawn, key))
                .map(str::to_owned)
        };
        // The agents Codex starts for itself are named by a text alone.
        let own_kind = || {
            let kind = subagent
                .and_then(Value::as_str)
                .filter(|kind| !kind.is_empty());
            kind.map(str::to_owned)
        };
        Some(Self {
            thread_id: of_payload("id")?,
            session_id: of_payload("session_id"),
            parent_thread_id: of_payload("parent_thread_id")
                .or_else(|| of_spawn("parent_thread_id")),
            is_subagent: subagent.is_some(),
            agent_type: if spawn.is_some() {
                of_spawn("agent_role")
            } else {
                own_kind()
            },
            depth: spawn.and_then(|spawn| number(spawn, "depth")),
            agent_path: of_spawn("agent_path").or_else(|| of_payload("agent_path")),
        })
    }
}

struct SubagentRollout {
    path: String,
    head: Arc<RolloutHead>,
}

/// The rollouts of a session.
struct FoundRollouts {
    session_rollout: String,
    /// Those of its agents, the oldest first.
    subagents: Vec<SubagentRollout>,
}

/// Reads the rollouts of sessions' agents, and remembers their first lines, which never change. The app holds one.
#[derive(Debug, Default)]
pub struct CodexSubagentRollouts {
    /// `None` for a file that is no rollout.
    heads: Mutex<HashMap<String, Option<Arc<RolloutHead>>>>,
}

impl CodexSubagentRollouts {
    /// `statCodexSubagentTranscripts(agentSessionId, place)`: `None` when the session has none here. Reads the disk.
    #[must_use]
    pub fn signature(
        &self,
        machine: &Machine,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<SubagentTranscriptSignature> {
        let found = self.find(machine, agent_session_id, place)?;
        let (mut file_count, mut total_size, mut newest_ns) = (0_u32, 0_u64, 0_i128);
        for rollout in &found.subagents {
            if let Ok(stat) = machine.disk.stat(&rollout.path) {
                file_count += 1;
                total_size += stat.size;
                newest_ns = newest_ns.max(stat.modified_ns);
            }
        }
        (file_count > 0).then(|| SubagentTranscriptSignature {
            file_count: file_count.into(),
            total_size: Number::new(total_size as f64),
            max_mtime_ms: Number::new(milliseconds(newest_ns)),
        })
    }

    /// `parseCodexSubagentUsage(agentSessionId, place)`. Reads the disk.
    #[must_use]
    pub fn usage(
        &self,
        machine: &Machine,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> ParsedSubagentUsage {
        let mut usage = ParsedSubagentUsage {
            directory_present: false,
            complete: true,
            source_path: sessions_dir(machine, place),
            turns: Vec::new(),
            spawn_links: Vec::new(),
        };
        let found = self.find(machine, agent_session_id, place);
        let Some(found) = found.filter(|found| !found.subagents.is_empty()) else {
            return usage;
        };
        usage.directory_present = true;
        let mut calls = SpawnCalls::default();
        usage.complete = read_session_calls(
            machine,
            agent_session_id,
            &found.session_rollout,
            &mut calls,
        );
        let mut turns_by_rollout = Vec::new();
        for rollout in &found.subagents {
            let parsed = parse_rollout(machine, rollout, &mut calls);
            usage.complete &= parsed.is_read_whole;
            usage.spawn_links.extend(parsed.spawn_links);
            turns_by_rollout.push((&rollout.head, parsed.turns));
        }
        // Only now, because the call that started an agent is in the rollout of its parent.
        for (head, turns) in turns_by_rollout {
            let parent_tool_use_id = calls.take(head);
            usage
                .turns
                .extend(turns.into_iter().map(|turn| SubagentUsageTurn {
                    parent_tool_use_id: parent_tool_use_id.clone(),
                    ..turn
                }));
        }
        usage
    }

    /// `findSubagentRollouts`. `None` when the session's own rollout is not here.
    fn find(
        &self,
        machine: &Machine,
        agent_session_id: &str,
        place: Option<&CliPlace>,
    ) -> Option<FoundRollouts> {
        if matches!(place, Some(CliPlace::Ssh(_))) {
            return None;
        }
        let session_rollout = locate_codex_transcript_file(machine, agent_session_id, place)?;
        let root = sessions_dir(machine, place);
        let mut family = HashSet::from([agent_session_id.to_owned()]);
        let mut subagents = Vec::new();
        for path in candidate_rollouts(machine, &root, &session_rollout) {
            let head = self.head_of(machine, &path);
            let head = head.filter(|head| head.is_subagent && head.thread_id != agent_session_id);
            let Some(head) = head else {
                continue;
            };
            let is_named = head.session_id.as_deref() == Some(agent_session_id);
            let descends = head
                .parent_thread_id
                .as_ref()
                .is_some_and(|parent| family.contains(parent));
            if is_named || descends {
                family.insert(head.thread_id.clone());
                subagents.push(SubagentRollout { path, head });
            }
        }
        Some(FoundRollouts {
            session_rollout,
            subagents,
        })
    }

    /// `rolloutHead`. A first line that is not whole yet is asked for again.
    fn head_of(&self, machine: &Machine, path: &str) -> Option<Arc<RolloutHead>> {
        if let Some(known) = locked(&self.heads).get(path) {
            return known.clone();
        }
        let Ok(FirstLine::Whole(line)) = read_first_line(&*machine.disk, path, HEAD_MAX_BYTES)
        else {
            return None;
        };
        let head = RolloutHead::parse(&line).map(Arc::new);
        let mut heads = locked(&self.heads);
        if heads.len() >= HEADS_LIMIT {
            heads.clear();
        }
        heads.insert(path.to_owned(), head.clone());
        head
    }
}

/// `mtimeMs`, which keeps a part of a millisecond.
fn milliseconds(nanoseconds: i128) -> f64 {
    const IN_ONE: i128 = 1_000_000;
    (nanoseconds / IN_ONE) as f64 + (nanoseconds % IN_ONE) as f64 / IN_ONE as f64
}

fn names_sorted(machine: &Machine, folder: &str) -> Vec<String> {
    let mut names = machine.disk.names_in(folder).unwrap_or_default();
    names.sort_by(|left, right| js::compare_units(left, right));
    names
}

/// `candidateRollouts`: the rollouts that began after the session's own, up to the day after its last write. An
/// agent is started by a turn that runs, so its rollout is among them.
fn candidate_rollouts(machine: &Machine, root: &str, session_rollout: &str) -> Vec<String> {
    let platform = machine.platform;
    let session_name = platform.basename(session_rollout);
    let first_day = platform
        .relative(root, &platform.dirname(session_rollout))
        .replace(platform.separator(), "/");
    let Some(last_day) = day_after_last_write(machine, session_rollout) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for year in names_sorted(machine, root) {
        for month in names_sorted(machine, &platform.join(&[root, &year])) {
            for day in names_sorted(machine, &platform.join(&[root, &year, &month])) {
                let key = format!("{year}/{month}/{day}");
                let from_first = js::compare_units(&key, &first_day);
                if from_first == Ordering::Less
                    || js::compare_units(&key, &last_day) == Ordering::Greater
                {
                    continue;
                }
                let folder = platform.join(&[root, &year, &month, &day]);
                for name in names_sorted(machine, &folder) {
                    // A name starts with its time.
                    let is_later = from_first == Ordering::Greater
                        || js::compare_units(&name, session_name) == Ordering::Greater;
                    if is_later && is_rollout_name(&name) {
                        candidates.push(platform.join(&[&folder, &name]));
                    }
                }
            }
        }
    }
    candidates
}

fn is_rollout_name(name: &str) -> bool {
    js_regex!(r"^rollout-.+-[0-9a-fA-F]{8}-[0-9a-fA-F-]{27}\.jsonl$").is_match(name)
}

/// As Codex names the folder of a day, by the local date.
fn day_after_last_write(machine: &Machine, path: &str) -> Option<String> {
    let modified_ms = machine.disk.stat(path).ok()?.modified_ns / 1_000_000;
    let time_ms = i64::try_from(modified_ms).ok()?.checked_add(DAY_MS)?;
    let time = Timestamp::from_millisecond(time_ms).ok()?;
    let date = machine.zone.to_datetime(time).date();
    Some(format!(
        "{}/{:02}/{:02}",
        date.year(),
        date.month(),
        date.day()
    ))
}

/// How the output of a call names the agent it started.
enum SpawnedAgent {
    Thread(String),
    Path(String),
}

impl SpawnedAgent {
    /// `None` for a call that was refused. Its output is a plain text.
    fn of_output(output: Option<&Value>) -> Option<Self> {
        let output = parse_record(output?.as_str()?)?;
        let filled = |key| filled_text(&output, key).map(str::to_owned);
        filled("agent_id")
            .map(Self::Thread)
            .or_else(|| filled("task_name").map(Self::Path))
    }
}

/// Which call started which agent, from all rollouts of the session.
#[derive(Default)]
struct SpawnCalls {
    by_thread: HashMap<String, String>,
    /// By the thread that made the call and the path. A path can be used again, so its calls wait in their order.
    by_path: HashMap<(String, String), VecDeque<String>>,
}

impl SpawnCalls {
    fn record(&mut self, spawning_thread_id: &str, call_id: String, spawned: SpawnedAgent) {
        match spawned {
            SpawnedAgent::Thread(thread_id) => {
                self.by_thread.insert(thread_id, call_id);
            }
            SpawnedAgent::Path(path) => {
                let key = (spawning_thread_id.to_owned(), path);
                self.by_path.entry(key).or_default().push_back(call_id);
            }
        }
    }

    /// The call that started this agent. Ask for the oldest rollout first.
    fn take(&mut self, head: &RolloutHead) -> Option<String> {
        if let Some(call_id) = self.by_thread.get(&head.thread_id) {
            return Some(call_id.clone());
        }
        let key = (head.parent_thread_id.clone()?, head.agent_path.clone()?);
        self.by_path.get_mut(&key)?.pop_front()
    }
}

/// What a line has to do with starting an agent.
enum SpawnStep {
    Call(String),
    Started(String, SpawnedAgent),
}

/// `spawnStepOf`. `calls` are the calls seen so far.
fn spawn_step_of(line: &Record, calls: &mut HashSet<String>) -> Option<SpawnStep> {
    if text(line, "type") != Some("response_item") {
        return None;
    }
    let payload = object(line, "payload")?;
    let call_id = filled_text(payload, "call_id")?.to_owned();
    match text(payload, "type")? {
        "function_call" if text(payload, "name") == Some(CODEX_SUBAGENT_SPAWN_TOOL) => {
            calls.insert(call_id.clone());
            Some(SpawnStep::Call(call_id))
        }
        "function_call_output" if calls.contains(&call_id) => {
            let spawned = SpawnedAgent::of_output(payload.get("output"))?;
            Some(SpawnStep::Started(call_id, spawned))
        }
        _ => None,
    }
}

/// `readSessionSpawnCalls`: whether the session's own rollout could be read to its end.
fn read_session_calls(
    machine: &Machine,
    agent_session_id: &str,
    path: &str,
    calls: &mut SpawnCalls,
) -> bool {
    let mut seen_calls = HashSet::new();
    stream_jsonl_records(&*machine.disk, path, |line, _| {
        if let Some(SpawnStep::Started(call_id, spawned)) = spawn_step_of(&line, &mut seen_calls) {
            calls.record(agent_session_id, call_id, spawned);
        }
        ControlFlow::Continue(())
    })
}

#[derive(Default)]
struct ParsedRollout {
    is_read_whole: bool,
    /// Without the call that started the agent.
    turns: Vec<SubagentUsageTurn>,
    spawn_links: Vec<SubagentSpawnLink>,
}

/// `parseSubagentRollout`: one turn for each response. Its calls come before its usage, so a call belongs to the next
/// usage record.
fn parse_rollout(
    machine: &Machine,
    rollout: &SubagentRollout,
    calls: &mut SpawnCalls,
) -> ParsedRollout {
    let head = &*rollout.head;
    let subagent_id = &head.thread_id;
    let mut parsed = ParsedRollout::default();
    let mut seen_responses = HashSet::new();
    let mut seen_calls = HashSet::new();
    let mut waiting_calls: Vec<String> = Vec::new();
    let mut model: Option<String> = None;
    parsed.is_read_whole =
        stream_jsonl_records(&*machine.disk, &rollout.path, |line, line_index| {
            let Some(payload) = object(&line, "payload") else {
                return ControlFlow::Continue(());
            };
            let kind = text(&line, "type");
            if kind == Some("turn_context") {
                if let Some(named) = filled_text(payload, "model") {
                    model = Some(named.to_owned());
                }
                return ControlFlow::Continue(());
            }
            match spawn_step_of(&line, &mut seen_calls) {
                Some(SpawnStep::Call(call_id)) => waiting_calls.push(call_id),
                Some(SpawnStep::Started(call_id, spawned)) => {
                    calls.record(subagent_id, call_id, spawned)
                }
                None => {}
            }
            let is_own =
                text(payload, "thread_id").is_none_or(|thread_id| thread_id == subagent_id);
            if kind != Some("token_usage_record") || !is_own {
                return ControlFlow::Continue(());
            }
            let response_id = filled_text(payload, "response_id")
                .map_or_else(|| format!("line-{line_index}"), str::to_owned);
            let turn_uuid = format!("{subagent_id}:{response_id}");
            if !seen_responses.insert(response_id) {
                return ControlFlow::Continue(());
            }
            // Before the look at the tokens: without its link, the agent a call started has no parent.
            let links = waiting_calls
                .drain(..)
                .map(|tool_use_id| SubagentSpawnLink {
                    tool_use_id,
                    turn_uuid: turn_uuid.clone(),
                });
            parsed.spawn_links.extend(links);
            if let Some(usage) =
                codex_turn_usage(payload.get("usage")).filter(|usage| !is_empty_turn_usage(usage))
            {
                let time =
                    text(&line, "timestamp").and_then(|text| js::parse_date(text, &machine.zone));
                parsed.turns.push(SubagentUsageTurn {
                    turn_uuid,
                    subagent_id: subagent_id.clone(),
                    agent_type: head.agent_type.clone(),
                    spawn_depth: head.depth.map(Number::new),
                    parent_tool_use_id: None,
                    ts: time.map(|time| Number::new(time as f64)),
                    model: model.clone(),
                    usage,
                });
            }
            ControlFlow::Continue(())
        });
    // The rollout ends before the usage of these.
    let links = waiting_calls.into_iter().map(|call_id| SubagentSpawnLink {
        turn_uuid: format!("{subagent_id}:call-{call_id}"),
        tool_use_id: call_id,
    });
    parsed.spawn_links.extend(links);
    parsed
}
