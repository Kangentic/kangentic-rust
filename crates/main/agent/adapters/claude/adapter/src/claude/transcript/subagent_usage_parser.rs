//! `subagent-usage-parser.ts`: the tokens of the agents a conversation started.
//!
//! Claude writes each of them to a file of its own, `<conversation>/subagents/agent-<id>.jsonl`, and nothing in the
//! conversation's own file stands for those tokens. `agent-<id>.meta.json` beside it says what kind of agent it was.

use std::ops::ControlFlow;

use indexmap::IndexMap;
use indexmap::map::Entry;
use kangentic_agent_launch::conversation::stream_jsonl_records;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, TranscriptTurnUsage};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Machine;
use crate::json::{self, Record};

use super::transcript_locator::{ClaudeTranscriptLocator, ClaudeTranscriptQuery};

/// The model Claude names on a message of its own about an error.
const SYNTHETIC_MODEL: &str = "<synthetic>";
/// The tool Claude starts an agent with. The agent's `.meta.json` has the id of that call, as `toolUseId`.
pub const CLAUDE_SUBAGENT_SPAWN_TOOL: &str = "Task";

/// The tokens of one message of an agent that another agent started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentUsageTurn {
    /// The same at every read, and unlike the name of any turn of the conversation itself.
    pub turn_uuid: String,
    pub subagent_id: String,
    /// `None` when the agent recorded none.
    pub agent_type: Option<String>,
    pub spawn_depth: Option<Number>,
    /// The call that started this agent.
    pub parent_tool_use_id: Option<String>,
    /// In milliseconds since 1970.
    pub ts: Option<Number>,
    pub model: Option<String>,
    pub usage: TranscriptTurnUsage,
}

/// A call that started an agent, and the turn it was made in.
///
/// There is one for a turn without tokens too. One that is lost leaves everything under that agent without a parent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentSpawnLink {
    pub tool_use_id: String,
    pub turn_uuid: String,
}

/// Tells whether the files of a conversation's agents changed, without reading them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentTranscriptSignature {
    pub file_count: Number,
    pub total_size: Number,
    pub max_mtime_ms: Number,
}

/// What the agents of a conversation used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSubagentUsage {
    /// `false` when there are no files: Claude deleted them, or the conversation started no agent.
    pub directory_present: bool,
    /// `false` when a file could not be read to its end. The turns still count, and another read has the rest.
    pub complete: bool,
    pub source_path: String,
    pub turns: Vec<SubagentUsageTurn>,
    /// The calls these agents started others with.
    pub spawn_links: Vec<SubagentSpawnLink>,
}

fn directory_of(machine: &Machine, transcript_path: &str, agent_session_id: &str) -> String {
    let folder = machine.platform.dirname(transcript_path);
    machine.join(&[&folder, agent_session_id, "subagents"])
}

/// The folder with the files of a conversation's agents. It does not wait for a search:
/// [`ClaudeTranscriptLocator::peek`].
#[must_use]
pub fn locate_claude_subagent_dir(
    locator: &ClaudeTranscriptLocator,
    query: &ClaudeTranscriptQuery,
) -> String {
    directory_of(
        locator.machine(),
        &locator.peek(query),
        &query.agent_session_id,
    )
}

/// `None` when the folder is not there.
#[must_use]
pub fn stat_claude_subagent_dir(
    machine: &Machine,
    directory: &str,
) -> Option<SubagentTranscriptSignature> {
    let names = machine.names_in(directory).ok()?;
    let files = names.iter().filter(|name| name.ends_with(".jsonl"));
    let (mut file_count, mut total_size, mut newest_ns) = (0_u32, 0_u64, 0_i128);
    for stat in files.filter_map(|name| machine.disk.stat(&machine.join(&[directory, name])).ok()) {
        file_count += 1;
        total_size += stat.size;
        newest_ns = newest_ns.max(stat.modified_ns);
    }
    Some(SubagentTranscriptSignature {
        file_count: Number::new(f64::from(file_count)),
        total_size: Number::new(total_size as f64),
        max_mtime_ms: Number::new(milliseconds(newest_ns)),
    })
}

/// `mtimeMs`, which keeps a part of a millisecond.
fn milliseconds(nanoseconds: i128) -> f64 {
    const IN_ONE: i128 = 1_000_000;
    (nanoseconds / IN_ONE) as f64 + (nanoseconds % IN_ONE) as f64 / IN_ONE as f64
}

/// What `agent-<id>.meta.json` says. Without it the tokens still count.
#[derive(Debug, Default)]
struct SubagentMeta {
    agent_type: Option<String>,
    spawn_depth: Option<Number>,
    parent_tool_use_id: Option<String>,
}

fn read_meta(machine: &Machine, path: &str) -> SubagentMeta {
    let text = machine.disk.read_text(path).ok();
    let Some(record) = text.and_then(|text| json::parse_record(&text)) else {
        return SubagentMeta::default();
    };
    let filled = |key| json::filled_text(&record, key).map(str::to_owned);
    SubagentMeta {
        agent_type: filled("agentType"),
        spawn_depth: record
            .get("spawnDepth")
            .and_then(Value::as_f64)
            .map(Number::new),
        parent_tool_use_id: filled("toolUseId"),
    }
}

/// The tokens of one message, over all the records that have its id.
#[derive(Debug)]
struct FoldedMessage {
    /// Input, output, written to the cache and read from it.
    counts: [f64; 4],
    /// The earliest time.
    at_ms: Option<i64>,
    /// The first model.
    model: Option<String>,
}

#[derive(Debug, Default)]
struct SubagentFile {
    messages: IndexMap<String, FoldedMessage>,
    /// Which message made each call that started an agent.
    spawned_by: IndexMap<String, String>,
    inline_agent_type: Option<String>,
}

impl SubagentFile {
    /// Claude writes a message again as it grows, each time with its tokens so far. So the most of each count is the
    /// message's own. The sum counts it more than once, and the first record has only the start of it. The parser of
    /// the conversation itself takes the first, which is right for that file.
    fn add(&mut self, record: &Record, machine: &Machine) {
        if json::text(record, "type") != Some("assistant") {
            return;
        }
        let Some(message) = json::object(record, "message") else {
            return;
        };
        let Some(id) = json::filled_text(message, "id") else {
            return;
        };
        let model = json::filled_text(message, "model");
        if model == Some(SYNTHETIC_MODEL) {
            return;
        }
        self.add_spawns(message, id);
        let Some(usage) = json::object(message, "usage") else {
            return;
        };
        if self.inline_agent_type.is_none() {
            self.inline_agent_type =
                json::filled_text(record, "attributionAgent").map(str::to_owned);
        }
        let counts = [
            "input_tokens",
            "output_tokens",
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
        ]
        .map(|key| json::number_or_zero(usage, key).get());
        let at_ms =
            json::text(record, "timestamp").and_then(|text| js::parse_date(text, &machine.zone));
        let model = model.map(str::to_owned);
        match self.messages.entry(id.to_owned()) {
            Entry::Vacant(entry) => {
                entry.insert(FoldedMessage {
                    counts,
                    at_ms,
                    model,
                });
            }
            Entry::Occupied(mut entry) => {
                let known = entry.get_mut();
                for (known, count) in known.counts.iter_mut().zip(counts) {
                    *known = known.max(count);
                }
                known.at_ms = known.at_ms.into_iter().chain(at_ms).min();
                known.model = known.model.take().or(model);
            }
        }
    }

    fn add_spawns(&mut self, message: &Record, message_id: &str) {
        let blocks = json::list(message, "content").into_iter().flatten();
        for block in blocks.filter_map(Value::as_object) {
            let starts_an_agent = json::text(block, "type") == Some("tool_use")
                && json::text(block, "name") == Some(CLAUDE_SUBAGENT_SPAWN_TOOL);
            if let Some(call) = json::filled_text(block, "id").filter(|_| starts_an_agent) {
                self.spawned_by
                    .insert(call.to_owned(), message_id.to_owned());
            }
        }
    }

    fn turns<'a>(
        &'a self,
        subagent_id: &'a str,
        meta: &'a SubagentMeta,
    ) -> impl Iterator<Item = SubagentUsageTurn> + 'a {
        let agent_type = meta.agent_type.as_ref().or(self.inline_agent_type.as_ref());
        let used = self
            .messages
            .iter()
            .filter(|(_, message)| message.counts != [0.0; 4]);
        used.map(move |(id, message)| {
            let [input, output, written, read] = message.counts.map(Number::new);
            SubagentUsageTurn {
                turn_uuid: turn_uuid(subagent_id, id),
                subagent_id: subagent_id.to_owned(),
                agent_type: agent_type.cloned(),
                spawn_depth: meta.spawn_depth,
                parent_tool_use_id: meta.parent_tool_use_id.clone(),
                ts: message.at_ms.map(|at_ms| Number::new(at_ms as f64)),
                model: message.model.clone(),
                usage: TranscriptTurnUsage {
                    input_tokens: input,
                    output_tokens: output,
                    cache_creation_input_tokens: written,
                    cache_read_input_tokens: read,
                },
            }
        })
    }

    fn spawn_links<'a>(
        &'a self,
        subagent_id: &'a str,
    ) -> impl Iterator<Item = SubagentSpawnLink> + 'a {
        self.spawned_by
            .iter()
            .map(move |(call, message)| SubagentSpawnLink {
                tool_use_id: call.clone(),
                turn_uuid: turn_uuid(subagent_id, message),
            })
    }
}

fn turn_uuid(subagent_id: &str, message_id: &str) -> String {
    format!("sub:{subagent_id}:{message_id}")
}

/// Reads the file of every agent the conversation started. An agent that another one started has its file in the same
/// folder.
#[must_use]
pub fn parse_claude_subagent_usage(
    locator: &ClaudeTranscriptLocator,
    query: &ClaudeTranscriptQuery,
) -> ParsedSubagentUsage {
    let machine = locator.machine();
    let directory = directory_of(machine, &locator.resolve(query), &query.agent_session_id);
    let names = machine.names_in(&directory);
    let mut parsed = ParsedSubagentUsage {
        directory_present: names.is_ok(),
        complete: true,
        source_path: directory,
        turns: Vec::new(),
        spawn_links: Vec::new(),
    };
    for name in names.unwrap_or_default() {
        let Some(subagent_id) = name.strip_suffix(".jsonl") else {
            continue;
        };
        let meta_name = format!("{subagent_id}.meta.json");
        let meta = read_meta(machine, &machine.join(&[&parsed.source_path, &meta_name]));
        let mut file = SubagentFile::default();
        let path = machine.join(&[&parsed.source_path, &name]);
        let was_read = stream_jsonl_records(&*machine.disk, &path, |record, _| {
            file.add(&record, machine);
            ControlFlow::Continue(())
        });
        parsed.complete &= was_read;
        parsed.turns.extend(file.turns(subagent_id, &meta));
        parsed.spawn_links.extend(file.spawn_links(subagent_id));
    }
    parsed
}
