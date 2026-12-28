//! The port's half of `node scripts/port-speed.mjs shared-domain`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_domain::conversation::{
    FileEditHunk, TRANSCRIPT_CHAR_BUDGET, diff_stats, render_transcript_budgeted,
    search_transcript, transcript_to_markdown,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::{HyperlinkStripper, strip_ansi_escapes};
use kangentic_shared_types::TranscriptEntry;
use kangentic_speed_kit::{Counted, Speed};
use serde_json::{Map, Value};

#[global_allocator]
static COUNTED: Counted = Counted;

fn without_links(chunks: &[String]) -> usize {
    let mut stripper = HyperlinkStripper::new();
    chunks
        .iter()
        .map(|chunk| js::length(&stripper.strip(chunk)))
        .sum()
}

fn main() {
    let speed = Speed::start();
    let length = |text: &String| js::length(text).to_string();
    let entries: Vec<TranscriptEntry> = serde_json::from_str(&speed.read("entries.json")).unwrap();
    speed.case(
        "write a conversation of 1 MB as Markdown",
        || transcript_to_markdown(&entries),
        length,
    );
    speed.case(
        "write its last 50,000 characters",
        || render_transcript_budgeted(&entries, None, TRANSCRIPT_CHAR_BUDGET),
        |rendered| {
            format!(
                "{} {}",
                rendered.rendered_entries,
                js::length(&rendered.markdown)
            )
        },
    );
    for (name, term) in [
        ("search it for a word it has", "Terminal output"),
        ("search it for a word it has not", "Zebra crossing"),
    ] {
        speed.case(
            name,
            || search_transcript(&entries, term),
            |found| found.len().to_string(),
        );
    }

    let output: Value = serde_json::from_str(&speed.read("output.json")).unwrap();
    let [agent, log] = ["agent", "log"]
        .map(|name| serde_json::from_value::<Vec<String>>(output[name].clone()).unwrap());
    let whole_log = log.concat();
    speed.case(
        "strip 1 MB of a build log",
        || strip_ansi_escapes(&whole_log),
        length,
    );
    let whole_agent = agent.concat();
    speed.case(
        "strip 1 MB of an agent",
        || strip_ansi_escapes(&whole_agent),
        length,
    );
    speed.case(
        "take the links out of 1 MB of an agent, chunk by chunk",
        || without_links(&agent),
        usize::to_string,
    );

    let settings: Value = serde_json::from_str(&speed.read("settings.json")).unwrap();
    let [base, overrides] =
        ["base", "overrides"].map(|name| settings[name].as_object().unwrap().clone());
    speed.case(
        "put a project's settings over the app's, 100 times",
        || {
            // The port's callers hand over a copy of the base, so the copy counts.
            (0..100).fold(Map::new(), |_, _| {
                deep_merge_config(base.clone(), std::hint::black_box(&overrides))
            })
        },
        |merged| length(&serde_json::to_string(merged).unwrap()),
    );

    let versions: Value = serde_json::from_str(&speed.read("versions.json")).unwrap();
    let [old_text, new_text] =
        ["old", "new"].map(|name| versions[name].as_str().unwrap().to_owned());
    let hunks = [FileEditHunk { old_text, new_text }];
    speed.case(
        "count the changed lines of a file of 400",
        || diff_stats(&hunks),
        |stats| format!("{} {}", stats.added, stats.removed),
    );
}
