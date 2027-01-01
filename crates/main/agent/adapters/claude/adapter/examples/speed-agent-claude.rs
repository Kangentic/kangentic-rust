//! The port's half of `node scripts/port-speed.mjs agent-claude`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::cell::{Cell, RefCell};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use indexmap::IndexSet;
use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::status_parser::parse_status;
use kangentic_agent_claude::claude::transcript::transcript_parser::ClaudeTranscripts;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_domain::js;
use kangentic_shared_types::{TranscriptEntry, TranscriptPageDirection};
use kangentic_speed_kit::{Counted, Speed};

#[global_allocator]
static COUNTED: Counted = Counted;

/// What the board's message trail reads at a time (`MESSAGE_TRAIL_WINDOW_BYTES`).
const LAST_WINDOW: u64 = 256 * 1024;
const PAGE: u64 = 1024 * 1024;

fn said(entries: &[TranscriptEntry]) -> String {
    let text = serde_json::to_string(entries).unwrap();
    format!(
        "{} entries, {} characters",
        entries.len(),
        js::length(&text)
    )
}

/// A reader that has read a conversation once, and what it gave its caller when the caller holds it still.
struct Read {
    transcripts: ClaudeTranscripts,
    path: String,
    _held: Option<Arc<Vec<TranscriptEntry>>>,
}

/// Conversations that were read once and grew by 10 lines. A group makes several before it reads the first one, so
/// each has a file of its own. They are let go when the next group starts, outside the time.
struct Grown<'input> {
    machine: Machine,
    transcript: &'input Path,
    size: u64,
    more: String,
    pool: RefCell<Vec<Read>>,
    is_read: Cell<bool>,
}

impl Grown<'_> {
    /// The number of the new conversation in the pool.
    fn make(&self, holds: bool) -> usize {
        let mut pool = self.pool.borrow_mut();
        if self.is_read.take() {
            pool.clear();
        }
        let path = format!("{}/grown-{}.jsonl", self.machine.home, pool.len());
        if fs::exists(&path).unwrap() {
            let file = OpenOptions::new().write(true).open(&path).unwrap();
            file.set_len(self.size).unwrap();
        } else {
            fs::copy(self.transcript, &path).unwrap();
        }
        let transcripts = ClaudeTranscripts::new(self.machine.clone());
        let entries = transcripts.parse(&path);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(self.more.as_bytes()).unwrap();
        pool.push(Read {
            transcripts,
            path,
            _held: holds.then_some(entries),
        });
        pool.len() - 1
    }

    fn read_on(&self, number: usize) -> Arc<Vec<TranscriptEntry>> {
        self.is_read.set(true);
        let pool = self.pool.borrow();
        pool[number].transcripts.parse(&pool[number].path)
    }
}

fn main() {
    let speed = Speed::start();
    let machine = Machine::system(std::env::var("PORT_SPEED_HOME").unwrap());
    let transcript = speed.folder().join("speed.jsonl");
    let path = transcript.to_str().unwrap();
    let size = fs::metadata(&transcript).unwrap().len();

    speed.case(
        "read a conversation of 5 MB",
        || ClaudeTranscripts::new(machine.clone()).parse(path),
        |entries| said(entries),
    );
    let transcripts = ClaudeTranscripts::new(machine.clone());
    speed.case(
        "read its last 256 KB",
        || transcripts.parse_window(path, size - LAST_WINDOW, LAST_WINDOW, &mut IndexSet::new()),
        |window| said(&window.entries),
    );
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
        || transcripts.read_page(path, &request),
        |read| match read {
            TranscriptPageRead::Page(page) => said(&page.entries),
            _ => "no page".to_owned(),
        },
    );
    speed.case(
        "sum its usage",
        || transcripts.parse_usage(path),
        |usage| {
            let usage = usage.as_ref().unwrap();
            format!("{} {}", usage.input_tokens.get(), usage.output_tokens.get())
        },
    );

    let grown = Grown {
        machine,
        transcript: &transcript,
        size,
        more: speed.read("more.jsonl"),
        pool: RefCell::default(),
        is_read: Cell::default(),
    };
    for (name, holds) in [
        ("read 10 new lines, the last result held", true),
        ("read 10 new lines, the last result let go", false),
    ] {
        speed.case_from(
            name,
            || grown.make(holds),
            |number| grown.read_on(number),
            |entries| said(entries),
        );
    }

    let statuses: Vec<String> = serde_json::from_str(&speed.read("statuses.json")).unwrap();
    speed.case(
        "read 1,000 status updates",
        || {
            let lengths = (0..1000).map(|index| {
                let usage = parse_status(&statuses[index % 2]).unwrap();
                js::length(&usage.transcript_path.unwrap())
            });
            lengths.sum::<usize>()
        },
        usize::to_string,
    );
}
