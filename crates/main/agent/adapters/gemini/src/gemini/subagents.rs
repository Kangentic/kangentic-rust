//! `subagent-usage.ts`: what the subagents of a session used. Each has a file of its own, in a folder beside the chat.

use std::ops::ControlFlow;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_launch::conversation::stream_jsonl_records;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde_json::Value;

use super::answer_stream::as_gemini_message;
use super::home::gemini_chats_directory;
use super::transcript::{
    locate_gemini_transcript_file, reported_gemini_chat_file, turn_usage_from_tokens,
};
use crate::disk::{modified_ms, names_in};
use crate::json::{Record, filled_text, list, object, text};
use crate::{Machine, ParsedSubagentUsage, SubagentTranscriptSignature, SubagentUsageTurn};

/// `part.replace(/[^a-zA-Z0-9_-]/g, '_')`, which writes two for an emoji.
fn sanitized(part: &str) -> String {
    let mut name = String::with_capacity(part.len());
    for character in part.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '_' | '-') {
            name.push(character);
        } else {
            name.extend(std::iter::repeat_n('_', character.len_utf16()));
        }
    }
    name
}

/// `geminiSubagentDirectory(agentSessionId, cwd, place, reportedPath)`
fn subagent_directory(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    reported_path: Option<&str>,
) -> String {
    let platform = machine.platform;
    let chat_file = reported_gemini_chat_file(machine, agent_session_id, reported_path, place)
        .or_else(|| locate_gemini_transcript_file(machine, agent_session_id, cwd, place));
    let parent = match chat_file {
        Some(file) => platform.dirname(&file),
        None => gemini_chats_directory(machine, cwd, place),
    };
    platform.join(&[&parent, &sanitized(agent_session_id)])
}

/// The names of the files. `None` when there is no such folder.
fn subagent_files(machine: &Machine, directory: &str) -> Option<Vec<String>> {
    let mut names = names_in(&*machine.disk, machine.platform, directory).ok()?;
    names.retain(|name| name.ends_with(".jsonl"));
    Some(names)
}

/// `statGeminiSubagentTranscripts(agentSessionId, cwd, place, reportedPath)`
#[must_use]
pub fn stat_gemini_subagent_transcripts(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    reported_path: Option<&str>,
) -> Option<SubagentTranscriptSignature> {
    let directory = subagent_directory(machine, agent_session_id, cwd, place, reported_path);
    let files = subagent_files(machine, &directory)?;
    let stats = files.iter().filter_map(|name| {
        let path = machine.platform.join(&[&directory, name]);
        machine.disk.stat(&path).ok()
    });
    let mut signature = SubagentTranscriptSignature {
        file_count: 0,
        total_size: 0,
        max_mtime_ms: Number::ZERO,
    };
    for stat in stats {
        signature.file_count += 1;
        signature.total_size += stat.size;
        let latest = signature.max_mtime_ms.get().max(modified_ms(&stat));
        signature.max_mtime_ms = Number::new(latest);
    }
    (signature.file_count > 0).then_some(signature)
}

/// `parseGeminiSubagentUsage(agentSessionId, cwd, place, reportedPath)`
#[must_use]
pub fn parse_gemini_subagent_usage(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    reported_path: Option<&str>,
) -> ParsedSubagentUsage {
    let directory = subagent_directory(machine, agent_session_id, cwd, place, reported_path);
    let files = subagent_files(machine, &directory);
    let mut usage = ParsedSubagentUsage {
        directory_present: files.is_some(),
        complete: true,
        source_path: directory,
        turns: Vec::new(),
        spawn_links: Vec::new(),
    };
    for name in files.unwrap_or_default() {
        let path = machine.platform.join(&[&usage.source_path, &name]);
        let mut subagent = Subagent {
            id: machine
                .platform
                .basename_without(&name, ".jsonl")
                .to_owned(),
            replies: IndexMap::new(),
        };
        let is_whole = stream_jsonl_records(&*machine.disk, &path, |record, line| {
            subagent.add_record(&record, line);
            ControlFlow::Continue(())
        });
        usage.complete &= is_whole;
        usage.turns.extend(subagent.turns(&machine.time_zone));
    }
    usage
}

struct Subagent {
    id: String,
    /// The answers by their id. One that comes again replaces the first.
    replies: IndexMap<String, Record>,
}

impl Subagent {
    fn add_record(&mut self, record: &Record, line: u64) {
        if let (Some(id), Some(_)) = (text(record, "sessionId"), text(record, "projectHash")) {
            id.clone_into(&mut self.id);
            return;
        }
        match object(record, "$set").and_then(|set| list(set, "messages")) {
            Some(messages) => {
                for (index, message) in messages.iter().enumerate() {
                    if let Some(message) = as_gemini_message(message) {
                        self.add_reply(message, || format!("{line}.{index}"));
                    }
                }
            }
            None if text(record, "type") == Some("gemini") => {
                self.add_reply(record, || line.to_string());
            }
            None => {}
        }
    }

    fn add_reply(&mut self, message: &Record, name_by_line: impl FnOnce() -> String) {
        let key = filled_text(message, "id").map_or_else(name_by_line, str::to_owned);
        let read = ["tokens", "timestamp", "model"];
        let reply = read.into_iter().filter_map(|key| {
            let value: &Value = message.get(key)?;
            Some((key.to_owned(), value.clone()))
        });
        self.replies.insert(key, reply.collect());
    }

    fn turns(&self, zone: &TimeZone) -> impl Iterator<Item = SubagentUsageTurn> {
        self.replies.iter().filter_map(|(key, reply)| {
            let usage = turn_usage_from_tokens(reply.get("tokens"))?;
            let total = usage.input_tokens.get()
                + usage.output_tokens.get()
                + usage.cache_read_input_tokens.get()
                + usage.cache_creation_input_tokens.get();
            if total == 0.0 {
                return None;
            }
            let ts = text(reply, "timestamp").and_then(|text| js::parse_date(text, zone));
            Some(SubagentUsageTurn {
                turn_uuid: format!("{}:{key}", self.id),
                subagent_id: self.id.clone(),
                agent_type: None,
                spawn_depth: Some(1),
                parent_tool_use_id: None,
                ts: ts.map(|ts| Number::new(ts as f64)),
                model: filled_text(reply, "model").map(str::to_owned),
                usage,
            })
        })
    }
}
