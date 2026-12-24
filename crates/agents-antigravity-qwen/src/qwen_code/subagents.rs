//! `subagent-usage.ts`: what the subagents of a conversation cost. Each writes a file of its own.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

use kangentic_agent_common::Platform;
use kangentic_agent_launch::conversation::stream_jsonl_records;
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::Number;
use serde_json::Value;

use super::hooks::SUBAGENT_LAUNCH_TOOLS;
use super::transcript::{parts_of, turn_usage};
use crate::js;
use crate::spawn::{ParsedSubagentUsage, SubagentSpawnLink, SubagentTranscriptSignature, SubagentUsageTurn};

const TRANSCRIPT_ENDING: &str = ".jsonl";

/// `fs.readdirSync(directory)`. Node sorts the names, except on Windows, where they have the folder's order.
fn names_in(disk: &dyn Disk, platform: Platform, directory: &str) -> Option<Vec<String>> {
    let mut names = disk.names_in(directory).ok()?;
    if !platform.is_windows() {
        names.sort();
    }
    Some(names)
}

/// `stats.mtimeMs`
#[expect(
    clippy::cast_precision_loss,
    reason = "JavaScript keeps a time in the same type"
)]
fn milliseconds(nanoseconds: i128) -> f64 {
    let seconds = nanoseconds.div_euclid(1_000_000_000) as f64;
    seconds * 1000.0 + nanoseconds.rem_euclid(1_000_000_000) as f64 / 1_000_000.0
}

/// `statQwenSubagentDir(directory)`: `None` when there is no such folder.
#[must_use]
pub fn subagent_signature(
    disk: &dyn Disk,
    platform: Platform,
    directory: &str,
) -> Option<SubagentTranscriptSignature> {
    let names = disk.names_in(directory).ok()?;
    let transcripts = names.iter().filter(|name| name.ends_with(TRANSCRIPT_ENDING));
    let stats = transcripts.filter_map(|name| disk.stat(&platform.join(&[directory, name])).ok());
    let (mut files, mut size, mut modified) = (0, 0.0, 0.0_f64);
    for stat in stats {
        files += 1;
        #[expect(clippy::cast_precision_loss, reason = "JavaScript counts in the same type")]
        let bytes = stat.size as f64;
        size += bytes;
        modified = modified.max(milliseconds(stat.modified_ns));
    }
    Some(SubagentTranscriptSignature {
        file_count: js::count(files),
        total_size: Number::new(size),
        max_mtime_ms: Number::new(modified),
    })
}

/// `QwenSubagentMeta`: what Qwen writes beside a subagent's file.
#[derive(Debug, Default)]
struct SubagentMeta {
    agent_id: Option<String>,
    agent_type: Option<String>,
    parent_tool_use_id: Option<String>,
    parent_agent_id: Option<String>,
    depth: Option<f64>,
    model: Option<String>,
}

impl SubagentMeta {
    fn read(disk: &dyn Disk, path: &str) -> Self {
        let members = disk.read_text(path).ok();
        let Some(members) = members.as_deref().and_then(js::parse_object) else {
            return Self::default();
        };
        let text = |name: &str| js::full_text(members.get(name)).map(str::to_owned);
        Self {
            agent_id: text("agentId"),
            agent_type: text("agentType"),
            parent_tool_use_id: text("toolUseId"),
            parent_agent_id: text("parentAgentId"),
            depth: js::number(members.get("depth")),
            model: text("model"),
        }
    }

    /// `depthOf(meta, metaById)`: 1 for a subagent of the conversation itself. The parents are counted. When one of
    /// them is missing, Qwen's own number counts, which starts at 0.
    fn spawn_depth(&self, by_id: &HashMap<&str, &Self>) -> Option<Number> {
        let recorded = self.depth.map(|depth| Number::new(depth + 1.0));
        let mut depth = 1;
        let mut seen = HashSet::new();
        let mut parent_id = self.parent_agent_id.as_deref();
        while let Some(id) = parent_id {
            let parent = by_id.get(id).filter(|_| seen.insert(id));
            let Some(parent) = parent else {
                return recorded;
            };
            depth += 1;
            parent_id = parent.parent_agent_id.as_deref();
        }
        Some(js::count(depth))
    }
}

/// `parseSubagentFile(filePath, subagentId, meta, spawnDepth)`. `true` when the file was read to its end.
fn read_subagent_file(
    disk: &dyn Disk,
    path: &str,
    subagent_id: &str,
    meta: &SubagentMeta,
    spawn_depth: Option<Number>,
    usage: &mut ParsedSubagentUsage,
) -> bool {
    let mut seen = HashSet::new();
    stream_jsonl_records(disk, path, |record, line_index| {
        if record.get("type").and_then(Value::as_str) != Some("assistant") {
            return ControlFlow::Continue(());
        }
        let record_id =
            js::full_text(record.get("uuid")).map_or_else(|| format!("line-{line_index}"), str::to_owned);
        let turn_uuid = format!("sub:{subagent_id}:{record_id}");
        if !seen.insert(record_id) {
            return ControlFlow::Continue(());
        }
        for part in parts_of(&record).into_iter().flatten() {
            let Some(Value::Object(call)) = part.get("functionCall") else {
                continue;
            };
            let name = call.get("name").and_then(Value::as_str);
            if let Some(id) = js::full_text(call.get("id"))
                && name.is_some_and(|name| SUBAGENT_LAUNCH_TOOLS.contains(&name))
            {
                usage.spawn_links.push(SubagentSpawnLink {
                    tool_use_id: id.to_owned(),
                    turn_uuid: turn_uuid.clone(),
                });
            }
        }
        if let Some(cost) = turn_usage(record.get("usageMetadata")) {
            let written = record.get("timestamp").and_then(Value::as_str);
            usage.turns.push(SubagentUsageTurn {
                turn_uuid,
                subagent_id: subagent_id.to_owned(),
                agent_type: meta.agent_type.clone(),
                spawn_depth,
                parent_tool_use_id: meta.parent_tool_use_id.clone(),
                ts: written.and_then(js::parse_date).map(Number::new),
                model: js::full_text(record.get("model"))
                    .map(str::to_owned)
                    .or_else(|| meta.model.clone()),
                usage: cost,
            });
        }
        ControlFlow::Continue(())
    })
}

/// `parseQwenSubagentUsage(agentSessionId, cwd, place)`, for the folder of a conversation's subagents.
#[must_use]
pub fn subagent_usage(disk: &dyn Disk, platform: Platform, directory: &str) -> ParsedSubagentUsage {
    let mut usage = ParsedSubagentUsage {
        complete: true,
        source_path: directory.to_owned(),
        ..ParsedSubagentUsage::default()
    };
    let Some(names) = names_in(disk, platform, directory) else {
        return usage;
    };
    usage.directory_present = true;
    let subagents: Vec<(&str, SubagentMeta)> = names
        .iter()
        .filter_map(|name| {
            let stem = name.strip_suffix(TRANSCRIPT_ENDING)?;
            let named = stem.strip_prefix("agent-")?;
            let meta = platform.join(&[directory, &format!("{stem}.meta.json")]);
            Some((named, SubagentMeta::read(disk, &meta)))
        })
        .collect();
    let with_id = |(_, meta): &'_ (&str, SubagentMeta)| meta.agent_id.is_some();
    let by_id: HashMap<&str, &SubagentMeta> = subagents
        .iter()
        .filter(|subagent| with_id(subagent))
        .filter_map(|(_, meta)| Some((meta.agent_id.as_deref()?, meta)))
        .collect();
    for (named, meta) in &subagents {
        let path = platform.join(&[directory, &format!("agent-{named}{TRANSCRIPT_ENDING}")]);
        let id = meta.agent_id.as_deref().unwrap_or(named);
        let depth = meta.spawn_depth(&by_id);
        let is_whole = read_subagent_file(disk, &path, id, meta, depth, &mut usage);
        usage.complete &= is_whole;
    }
    usage
}
