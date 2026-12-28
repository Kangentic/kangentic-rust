//! The port's half of `node scripts/port-speed.mjs agents-codex-aider`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::fs;

use kangentic_agent_codex::Machine;
use kangentic_agent_codex::codex::transcript_parser::{
    parse_codex_transcript, read_codex_transcript_page,
};
use kangentic_agent_codex::codex::transcript_usage::codex_transcript_usage;
use kangentic_agent_launch::conversation::{
    MAX_PARSE_SOURCE_BYTES, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{TranscriptEntry, TranscriptPageDirection};
use kangentic_speed_kit::{Counted, Speed};

#[global_allocator]
static COUNTED: Counted = Counted;

const SESSION: &str = "speed";
const PAGE: u64 = 1024 * 1024;

fn said(entries: &[TranscriptEntry]) -> String {
    let text = serde_json::to_string(entries).unwrap();
    format!(
        "{} entries, {} characters",
        entries.len(),
        js::length(&text)
    )
}

fn main() {
    let speed = Speed::start();
    let home = std::env::var("PORT_SPEED_HOME").unwrap();
    let machine = Machine::system(home.clone(), home.clone());
    let rollout = speed.folder().join("speed.jsonl");
    let path = rollout.to_str().unwrap();
    let size = fs::metadata(&rollout).unwrap().len();
    // The rollout 10 lines later. Codex's reader keeps nothing between two reads, so it reads all of it again.
    let grown = format!("{home}/grown.jsonl");
    fs::write(
        &grown,
        speed.read("speed.jsonl") + &speed.read("more.jsonl"),
    )
    .unwrap();

    let whole = |name: &str, path: &str| {
        speed.case(
            name,
            || parse_codex_transcript(&machine, SESSION, path, MAX_PARSE_SOURCE_BYTES),
            |entries| said(entries),
        );
    };
    whole("read a rollout of 5 MB", path);
    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Around,
        cursor: None,
        position: Some(size / 2),
        until_position: None,
        max_bytes: PAGE,
        source_token: None,
        probe: false,
    };
    speed.case(
        "read a page of 1 MB in the middle",
        || read_codex_transcript_page(&machine, SESSION, path, &request),
        |read| match read {
            TranscriptPageRead::Page(page) => said(&page.entries),
            _ => "no page".to_owned(),
        },
    );
    speed.case(
        "sum its usage",
        || codex_transcript_usage(&machine, path),
        |usage| {
            let usage = usage.as_ref().unwrap();
            format!("{} {}", usage.input_tokens.get(), usage.output_tokens.get())
        },
    );
    whole("read it again with 10 new lines", &grown);
}
