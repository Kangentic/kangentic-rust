//! What the subagents of a session wrote. Each has a folder beside the main agent's.

use std::collections::HashMap;
use std::ops::ControlFlow;

use kangentic_agent_common::Platform;
use kangentic_agent_launch::conversation::stream_jsonl_records;
use kangentic_shared_types::{Number, TranscriptTurnUsage};

use super::transcript_usage::loop_event_of;
use super::wire::parse_record_time;
use crate::json::{count, filled_text, number, object, text};
use crate::machine::modified_ms;
use crate::{
    Machine, ParsedSubagentUsage, SubagentSpawnLink, SubagentTranscriptSignature, SubagentUsageTurn,
};

const MAIN_AGENT_FOLDER: &str = "main";

/// The tool that starts a subagent.
pub const KIMI_SUBAGENT_TOOL: &str = "Agent";

struct SubagentFile {
    subagent_id: String,
    path: String,
    size: u64,
    modified_ms: f64,
}

fn agents_directory(session_directory: &str, platform: Platform) -> String {
    platform.join(&[session_directory, "agents"])
}

/// The files of the subagents. None for a session that has none.
fn subagent_wire_files(machine: &Machine, session_directory: &str) -> Vec<SubagentFile> {
    let agents = agents_directory(session_directory, machine.platform);
    let mut folders = machine.disk.names_in(&agents).unwrap_or_default();
    // Node lists a folder in this order, except on Windows, where the disk has the order.
    if !machine.platform.is_windows() {
        folders.sort_unstable();
    }
    let folders = folders
        .into_iter()
        .filter(|folder| folder != MAIN_AGENT_FOLDER);
    let files = folders.filter_map(|subagent_id| {
        let path = machine
            .platform
            .join(&[&agents, &subagent_id, "wire.jsonl"]);
        let stat = machine.disk.stat(&path).ok()?;
        Some(SubagentFile {
            subagent_id,
            path,
            size: stat.size,
            modified_ms: modified_ms(&stat),
        })
    });
    files.collect()
}

/// `statKimiSubagentTranscripts(sessionDir)`
#[must_use]
pub fn stat_kimi_subagent_transcripts(
    machine: &Machine,
    session_directory: &str,
) -> Option<SubagentTranscriptSignature> {
    let files = subagent_wire_files(machine, session_directory);
    (!files.is_empty()).then(|| SubagentTranscriptSignature {
        file_count: files.len(),
        total_size: files.iter().map(|file| file.size).sum(),
        max_mtime_ms: Number::new(
            files
                .iter()
                .map(|file| file.modified_ms)
                .fold(0.0, f64::max),
        ),
    })
}

struct Spawn {
    name: Option<String>,
    parent_tool_call_id: Option<String>,
    depth: Option<u32>,
}

/// The starts of subagents by the id of the subagent, and whether the file was read to its end.
fn read_spawns(machine: &Machine, main_wire_path: &str) -> (HashMap<String, Spawn>, bool) {
    let mut spawns = HashMap::new();
    let read_whole_file = stream_jsonl_records(&*machine.disk, main_wire_path, |record, _| {
        if text(&record, "type") == Some("subagent.spawned")
            && let Some(subagent_id) = text(&record, "subagentId")
        {
            let parent = filled_text(&record, "parentAgentId");
            let owned = |key| filled_text(&record, key).map(str::to_owned);
            let spawn = Spawn {
                name: owned("subagentName"),
                parent_tool_call_id: owned("parentToolCallId"),
                depth: parent
                    .is_none_or(|parent| parent == MAIN_AGENT_FOLDER)
                    .then_some(1),
            };
            spawns.insert(subagent_id.to_owned(), spawn);
        }
        ControlFlow::Continue(())
    });
    (spawns, read_whole_file)
}

/// `parseKimiSubagentUsage(sessionDir, mainWirePath)`
#[must_use]
pub fn parse_kimi_subagent_usage(
    machine: &Machine,
    session_directory: &str,
    main_wire_path: &str,
) -> ParsedSubagentUsage {
    let mut parsed = ParsedSubagentUsage {
        directory_present: false,
        complete: true,
        source_path: agents_directory(session_directory, machine.platform),
        turns: Vec::new(),
        spawn_links: Vec::new(),
    };
    let files = subagent_wire_files(machine, session_directory);
    if files.is_empty() {
        return parsed;
    }
    parsed.directory_present = true;
    let (spawns, read_main_wire) = read_spawns(machine, main_wire_path);
    parsed.complete = read_main_wire;
    for SubagentFile {
        subagent_id, path, ..
    } in files
    {
        let spawn = spawns.get(&subagent_id);
        let turn_uuid = |step: &str| format!("sub:{subagent_id}:{step}");
        let mut model = None;
        let read_whole_file = stream_jsonl_records(&*machine.disk, &path, |record, _| {
            if text(&record, "type") == Some("llm.request")
                && let Some(named) = text(&record, "model")
            {
                model = Some(named.to_owned());
            }
            if let Some(call) = loop_event_of(&record, "tool.call")
                && text(call, "name") == Some(KIMI_SUBAGENT_TOOL)
                && let (Some(tool_use_id), Some(step)) = (
                    filled_text(call, "toolCallId"),
                    filled_text(call, "stepUuid"),
                )
            {
                parsed.spawn_links.push(SubagentSpawnLink {
                    tool_use_id: tool_use_id.to_owned(),
                    turn_uuid: turn_uuid(step),
                });
            }
            if let Some(end) = loop_event_of(&record, "step.end")
                && let Some(usage) = object(end, "usage")
                && let Some(step) = filled_text(end, "uuid")
            {
                let tokens = [
                    "inputOther",
                    "output",
                    "inputCacheCreation",
                    "inputCacheRead",
                ];
                let [input, output, cache_creation, cache_read] =
                    tokens.map(|key| count(usage, key));
                if input + output + cache_creation + cache_read > 0.0 {
                    let time = number(&record, "time");
                    parsed.turns.push(SubagentUsageTurn {
                        turn_uuid: turn_uuid(step),
                        subagent_id: subagent_id.clone(),
                        agent_type: spawn.and_then(|spawn| spawn.name.clone()),
                        spawn_depth: spawn.and_then(|spawn| spawn.depth),
                        parent_tool_use_id: spawn
                            .and_then(|spawn| spawn.parent_tool_call_id.clone()),
                        ts: time.map(|_| parse_record_time(record.get("time"), &*machine.clock)),
                        model: model.clone(),
                        usage: TranscriptTurnUsage {
                            input_tokens: Number::new(input),
                            output_tokens: Number::new(output),
                            cache_creation_input_tokens: Number::new(cache_creation),
                            cache_read_input_tokens: Number::new(cache_read),
                        },
                    });
                }
            }
            ControlFlow::Continue(())
        });
        parsed.complete &= read_whole_file;
    }
    parsed
}
