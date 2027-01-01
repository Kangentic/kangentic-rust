//! The tokens of the agents a conversation started. Not recorded, because the recorder has no file streams. The cases
//! are those of `subagent-usage-parser.test.ts`.

use std::io::ErrorKind;

use kangentic_agent_claude::claude::transcript::subagent_usage_parser::*;
use kangentic_agent_claude::claude::transcript::transcript_locator::{
    ClaudeTranscriptLocator, ClaudeTranscriptQuery,
};
use kangentic_agent_common::Platform;
use serde_json::{Value, json};

use crate::Computer;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};

const FOLDER: &str = "/home/dev/.claude/projects/-mock-project/fan-out/subagents";

struct Conversation {
    computer: Computer,
    locator: ClaudeTranscriptLocator,
    query: ClaudeTranscriptQuery,
}

/// A conversation whose agents have these files. A name without an ending is that of an agent.
fn with(files: &[(&str, &str)]) -> Conversation {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    for (name, text) in files {
        let ending = if name.contains('.') { "" } else { ".jsonl" };
        computer.disk.put(&format!("{FOLDER}/{name}{ending}"), text);
    }
    Conversation {
        locator: ClaudeTranscriptLocator::new(computer.machine.clone()),
        query: ClaudeTranscriptQuery::new("fan-out", "/mock/project"),
        computer,
    }
}

impl Conversation {
    fn parse(&self) -> ParsedSubagentUsage {
        parse_claude_subagent_usage(&self.locator, &self.query)
    }

    fn signature(&self) -> Option<SubagentTranscriptSignature> {
        let directory = locate_claude_subagent_dir(&self.locator, &self.query);
        stat_claude_subagent_dir(&self.computer.machine, &directory)
    }
}

/// A record of a message, with its tokens: input, output, written to the cache and read from it.
fn record(id: &str, tokens: [u32; 4], change: impl Fn(&mut Value)) -> String {
    let [input, output, written, read] = tokens;
    let mut record = json!({
        "type": "assistant",
        "timestamp": "2026-09-01T00:00:01.000Z",
        "message": {
            "id": id,
            "model": "claude-sonnet-5",
            "content": [{ "type": "text", "text": "work" }],
            "usage": {
                "input_tokens": input,
                "output_tokens": output,
                "cache_creation_input_tokens": written,
                "cache_read_input_tokens": read,
            },
        },
    });
    change(&mut record);
    format!("{record}\n")
}

fn message(id: &str, tokens: [u32; 4]) -> String {
    record(id, tokens, |_| {})
}

/// A message that calls a tool, without its tokens when `tokens` is `None`.
fn calling(id: &str, tokens: Option<[u32; 4]>, tool: &str, call: &str) -> String {
    record(id, tokens.unwrap_or_default(), |record| {
        record["message"]["content"] =
            json!([{ "type": "tool_use", "id": call, "name": tool, "input": {} }]);
        if tokens.is_none() {
            record["message"].as_object_mut().unwrap().remove("usage");
        }
    })
}

/// The name of each turn and its tokens.
fn turns_of(parsed: &ParsedSubagentUsage) -> Vec<(&str, [f64; 4])> {
    let counts = |turn: &SubagentUsageTurn| {
        let usage = &turn.usage;
        [
            usage.input_tokens,
            usage.output_tokens,
            usage.cache_creation_input_tokens,
            usage.cache_read_input_tokens,
        ]
        .map(|count| count.get())
    };
    parsed
        .turns
        .iter()
        .map(|turn| (turn.turn_uuid.as_str(), counts(turn)))
        .collect()
}

fn links_of(parsed: &ParsedSubagentUsage) -> Vec<(&str, &str)> {
    let links = parsed.spawn_links.iter();
    links
        .map(|link| (link.tool_use_id.as_str(), link.turn_uuid.as_str()))
        .collect()
}

#[test]
fn takes_the_most_of_each_count_of_a_message() {
    let first = message("m-1", [2, 1, 6392, 9882]) + &message("m-1", [2, 253, 6392, 9882]);
    let second = message("m-1", [5, 400, 100, 9]) + &message("m-1", [2, 400, 100, 50]);
    let parsed = with(&[("agent-a1", &first), ("agent-a2", &second)]).parse();
    assert!(parsed.directory_present && parsed.complete);
    assert_eq!(parsed.source_path, FOLDER);
    // One turn for a message, and the same message of two agents is two.
    assert_eq!(
        turns_of(&parsed),
        [
            ("sub:agent-a1:m-1", [2.0, 253.0, 6392.0, 9882.0]),
            ("sub:agent-a2:m-1", [5.0, 400.0, 100.0, 50.0]),
        ]
    );
}

#[test]
fn says_what_kind_of_agent_it_was() {
    let line = message("m-1", [0, 10, 0, 0]);
    let named = record("m-1", [0, 10, 0, 0], |record| {
        record["attributionAgent"] = json!("Explore");
    });
    let meta = r#"{"agentType":"test-builder","spawnDepth":2,"toolUseId":"call-1"}"#;
    let parsed = with(&[
        ("agent-1", &line),
        ("agent-1.meta.json", meta),
        ("agent-2", &named),
        ("agent-3", &line),
        ("agent-3.meta.json", "\"not a record\""),
        ("agent-4", &named),
        ("agent-4.meta.json", r#"{"agentType":"","spawnDepth":"2"}"#),
    ])
    .parse();
    let described: Vec<_> = parsed
        .turns
        .iter()
        .map(|turn| {
            (
                turn.subagent_id.as_str(),
                turn.agent_type.as_deref(),
                turn.spawn_depth.map(|depth| depth.get()),
                turn.parent_tool_use_id.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            ("agent-1", Some("test-builder"), Some(2.0), Some("call-1")),
            ("agent-2", Some("Explore"), None, None),
            ("agent-3", None, None, None),
            ("agent-4", Some("Explore"), None, None),
        ]
    );
}

#[test]
fn keeps_every_call_that_started_an_agent() {
    let tokens = Some([0, 40, 0, 0]);
    let text = calling("m-1", tokens, "Task", "nested")
        // The same call again, one in a message without tokens, and one in a message whose tokens are all zero.
        + &calling("m-1", tokens, "Task", "nested")
        + &calling("m-2", None, "Task", "without")
        + &calling("m-3", Some([0; 4]), "Task", "zero")
        + &calling("m-4", tokens, "Read", "no-agent");
    let parsed = with(&[("agent-a", &text)]).parse();
    assert_eq!(
        links_of(&parsed),
        [
            ("nested", "sub:agent-a:m-1"),
            ("without", "sub:agent-a:m-2"),
            ("zero", "sub:agent-a:m-3"),
        ]
    );
    let turns = turns_of(&parsed);
    let names: Vec<_> = turns.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["sub:agent-a:m-1", "sub:agent-a:m-4"]);
}

#[test]
fn leaves_out_what_used_no_tokens() {
    let synthetic = record("m-2", [1, 1, 1, 1], |record| {
        record["message"]["model"] = json!("<synthetic>");
    });
    let text = [
        r#"{"type":"user","message":{"content":"go"}}"#,
        "\nno json\n",
        &message("m-1", [0, 5, 0, 0]),
        &synthetic,
        &message("m-3", [0; 4]),
        r#"{"type":"assistant","message":{"id":"m-4","model":"claude-sonnet-5"}}"#,
        "\n",
    ]
    .concat();
    let parsed = with(&[("agent-a", &text)]).parse();
    assert_eq!(
        turns_of(&parsed),
        [("sub:agent-a:m-1", [0.0, 5.0, 0.0, 0.0])]
    );
}

#[test]
fn a_message_keeps_its_first_time_and_model() {
    let conversation = with(&[("agent-a", &message("m-1", [0, 1, 0, 0]))]);
    let before = conversation.parse();
    let later = record("m-1", [0, 253, 0, 0], |record| {
        record["timestamp"] = json!("2026-09-01T00:00:09.000Z");
        record["message"]["model"] = json!("claude-other-6");
    });
    let text = message("m-1", [0, 1, 0, 0]) + &later;
    conversation
        .computer
        .disk
        .put(&format!("{FOLDER}/agent-a.jsonl"), text);
    let after = conversation.parse();
    assert_eq!(after.turns.len(), 1);
    assert_eq!(after.turns[0].ts, before.turns[0].ts);
    assert_eq!(after.turns[0].ts.unwrap().get(), 1_788_220_801_000.0);
    assert_eq!(after.turns[0].model.as_deref(), Some("claude-sonnet-5"));
    assert_eq!(after.turns[0].usage.output_tokens.get(), 253.0);
}

#[test]
fn a_folder_that_is_gone_is_no_empty_one() {
    let parsed = with(&[]).parse();
    assert!(!parsed.directory_present && parsed.complete);
    assert_eq!(parsed.turns, []);
    assert_eq!(with(&[]).signature(), None);
}

#[test]
fn says_when_a_file_was_not_read_to_its_end() {
    let conversation = with(&[
        ("agent-a", &message("m-1", [0, 1, 0, 0])),
        ("agent-b", &message("m-1", [0, 2, 0, 0])),
    ]);
    let path = format!("{FOLDER}/agent-a.jsonl");
    let disk = &conversation.computer.disk;
    disk.fail("read", &path, ErrorKind::PermissionDenied);
    let parsed = conversation.parse();
    assert!(parsed.directory_present && !parsed.complete);
    assert_eq!(
        turns_of(&parsed),
        [("sub:agent-b:m-1", [0.0, 2.0, 0.0, 0.0])]
    );
}

#[test]
fn a_new_agent_changes_the_signature_and_its_description_does_not() {
    let conversation = with(&[("agent-a", "12345"), ("agent-a.meta.json", "{}")]);
    let signature = conversation.signature().unwrap();
    let recorded_at = RECORDED_AT_MS as f64;
    let SubagentTranscriptSignature {
        file_count,
        total_size,
        max_mtime_ms,
    } = &signature;
    let counts = [file_count, total_size, max_mtime_ms].map(|count| count.get());
    assert_eq!(counts, [1.0, 5.0, recorded_at]);
    conversation
        .computer
        .disk
        .put(&format!("{FOLDER}/agent-b.jsonl"), "");
    assert_ne!(conversation.signature().unwrap(), signature);
}

/// Claude writes a message more than once. Its time is the earliest that can be read, and a model that is known stays.
#[test]
fn a_message_takes_its_earliest_time() {
    let at = |timestamp: Value, model: Value| {
        record("m-1", [0, 1, 0, 0], |record| {
            record["timestamp"] = timestamp.clone();
            record["message"]["model"] = model.clone();
        })
    };
    let text = [
        at(json!("soon"), Value::Null),
        at(json!("2026-09-01T00:00:09.000Z"), json!("claude-sonnet-5")),
        at(json!("2026-09-01T00:00:01.000Z"), json!("claude-other-6")),
        at(Value::Null, Value::Null),
    ];
    let parsed = with(&[("agent-a", &text.concat())]).parse();
    assert_eq!(parsed.turns.len(), 1);
    assert_eq!(parsed.turns[0].ts.unwrap().get(), 1_788_220_801_000.0);
    assert_eq!(parsed.turns[0].model.as_deref(), Some("claude-sonnet-5"));
    let parsed = with(&[("agent-a", &text[0])]).parse();
    assert_eq!((parsed.turns[0].ts, &parsed.turns[0].model), (None, &None));
}

#[test]
fn passes_over_a_record_of_an_agent_that_holds_no_message_of_its_own() {
    let without_message = "{\"type\":\"assistant\"}\n".to_owned();
    let without_id = record("m-0", [1, 1, 1, 1], |record| {
        record["message"].as_object_mut().unwrap().remove("id");
    });
    let file = without_message + &without_id + &message("m-1", [0, 10, 0, 0]);
    let parsed = with(&[("agent-a1", &file)]).parse();
    assert_eq!(
        turns_of(&parsed),
        [("sub:agent-a1:m-1", [0.0, 10.0, 0.0, 0.0])]
    );
}
