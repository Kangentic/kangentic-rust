//! A Command Terminal's conversation as a phone reads it. The cases are the ones of
//! `command-terminal-transcript.test.ts`.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use kangentic_agent_core::adapter::AgentAdapter;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_core::transcripts::{
    CommandTerminalTranscripts, PhoneTranscript, SessionFacts, TranscriptCache,
};
use kangentic_shared_types::{TranscriptEntry, TranscriptSource};
use serde_json::json;

use super::super::stand_in::held;
use super::world::{World, agents};

const NOW: i64 = 1_800_000_000_000;

/// The worker's reader, over the files of a made-up computer.
struct Worker {
    world: Arc<World>,
    registry: Arc<AgentRegistry>,
    cache: Arc<TranscriptCache>,
    reader: CommandTerminalTranscripts,
}

impl Worker {
    fn over(world: Arc<World>) -> Self {
        let mut registry = AgentRegistry::default();
        for agent in agents(&world, None) {
            registry.register(agent as Arc<dyn AgentAdapter>);
        }
        let registry = Arc::new(registry);
        let cache = Arc::new(TranscriptCache::new(world.files.clone()));
        let reader = CommandTerminalTranscripts::new(
            Arc::clone(&registry),
            Arc::clone(&cache),
            world.clone(),
        );
        Self {
            world,
            registry,
            cache,
            reader,
        }
    }

    fn new() -> Self {
        Self::over(World::new(NOW))
    }

    async fn read(&self, conversation: &str) -> PhoneTranscript {
        self.read_of("terminal-1", &facts(conversation)).await
    }

    /// Of an agent that has a parser.
    async fn read_of(&self, session: &str, facts: &SessionFacts) -> PhoneTranscript {
        self.reader.resolve(session, facts).await.unwrap()
    }

    fn says(&self, conversation: &str, turns: &[&str]) {
        for turn in turns {
            self.world.files.add(conversation, &line(turn));
        }
    }

    fn parses(&self) -> u64 {
        self.world.parses.load(Ordering::SeqCst)
    }
}

/// What the user says, or for a name that begins with "a" the agent.
fn line(uuid: &str) -> String {
    let (kind, message) = if uuid.starts_with('a') {
        let text = json!([{"type": "text", "text": format!("reply {uuid}")}]);
        (
            "assistant",
            json!({"role": "assistant", "id": format!("m-{uuid}"), "content": text}),
        )
    } else {
        (
            "user",
            json!({"role": "user", "content": format!("text {uuid}")}),
        )
    };
    let at = "2026-01-01T00:00:01.000Z";
    let entry = json!({"type": kind, "uuid": uuid, "timestamp": at, "message": message});
    format!("{entry}\n")
}

fn facts(conversation: &str) -> SessionFacts {
    of_agent("plain_agent", json!(conversation))
}

fn of_agent(session_type: &str, conversation: serde_json::Value) -> SessionFacts {
    serde_json::from_value(json!({
        "sessionType": session_type, "agentSessionId": conversation, "cwd": "/work",
        "cliTarget": null, "transcriptPath": null,
    }))
    .unwrap()
}

fn uuids(read: &PhoneTranscript) -> Vec<String> {
    let keys = read.entries.iter().map(|entry| entry.key().into_owned());
    keys.collect()
}

#[tokio::test]
async fn reads_the_conversation_the_live_session_names_stamped_with_its_agent() {
    let worker = Worker::new();
    worker.says("a", &["u1", "a1"]);
    let read = worker.read("a").await;
    assert_eq!(uuids(&read), ["u1", "a1"]);
    let TranscriptEntry::Assistant { agent_name, .. } = &*read.entries[1] else {
        panic!("{:?}", read.entries[1]);
    };
    assert_eq!(agent_name.as_deref(), Some("The plain"));
    assert_eq!(
        (read.source, read.degraded),
        (TranscriptSource::Live, false)
    );
}

#[tokio::test]
async fn is_empty_and_not_missing_until_the_id_is_known_and_its_file_exists() {
    let worker = Worker::new();
    for unknown in [json!(null), json!("")] {
        let read = worker
            .read_of("terminal-1", &of_agent("plain_agent", unknown))
            .await;
        assert_eq!((read.revision, read.entries.len()), (0, 0));
    }
    let before_file = worker.read("a").await;
    assert!(before_file.entries.is_empty());
    // The same revision while nothing changes, so the phone is sent nothing.
    assert_eq!(worker.read("a").await.revision, before_file.revision);

    worker.says("a", &["u1"]);
    let first = worker.read("a").await;
    assert_eq!(uuids(&first), ["u1"]);
    assert!(first.revision > before_file.revision);
}

#[tokio::test]
async fn has_no_answer_for_an_agent_without_a_parser_or_one_it_does_not_know() {
    let worker = Worker::new();
    worker.says("a", &["u1"]);
    for agent in ["mute_agent", "nobody"] {
        let facts = of_agent(agent, json!("a"));
        let read = worker.reader.resolve("terminal-1", &facts).await;
        assert_eq!(read, None, "{agent}");
    }
}

#[tokio::test]
async fn an_unchanged_file_is_not_parsed_again_even_once_the_shared_cache_has_dropped_it() {
    let worker = Worker::new();
    worker.says("a", &["u1"]);
    let first = worker.read("a").await;
    // Enough other conversations to push it out.
    for other in 0..200 {
        let other = format!("other-{other}");
        worker.says(&other, &["u9"]);
        let parsed = worker.registry.get("plain").unwrap().parse_transcript(
            kangentic_agent_core::adapter::Conversation {
                agent_session_id: other.clone(),
                cwd: "/work".to_owned(),
                place: None,
                reported_path: None,
            },
        );
        worker
            .cache
            .get("plain_agent", &other, || parsed.unwrap())
            .await
            .unwrap();
    }
    assert!(worker.cache.signature_of("plain_agent", "a").is_none());

    let parses = worker.parses();
    let second = worker.read("a").await;
    assert_eq!(worker.parses(), parses);
    assert_eq!(second.revision, first.revision);
    assert!(Arc::ptr_eq(&second.entries, &first.entries));
}

#[tokio::test]
async fn keeps_its_revision_when_the_file_moved_but_reads_the_same() {
    let worker = Worker::new();
    worker.says("a", &["u1"]);
    let first = worker.read("a").await;
    worker.world.files.add("a", "\n");
    let second = worker.read("a").await;
    assert_eq!(worker.parses(), 2);
    assert_eq!(second.revision, first.revision);
    assert!(Arc::ptr_eq(&second.entries, &first.entries));
}

#[tokio::test]
async fn what_did_not_change_keeps_its_entry() {
    let worker = Worker::new();
    worker.says("a", &["u1", "a1"]);
    let first = worker.read("a").await;
    worker.says("a", &["u2"]);
    let second = worker.read("a").await;
    assert_eq!(uuids(&second), ["u1", "a1", "u2"]);
    for (before, after) in first.entries.iter().zip(second.entries.iter()) {
        assert!(Arc::ptr_eq(before, after));
    }
}

#[tokio::test]
async fn a_conversation_that_got_shorter_has_a_new_revision() {
    let worker = Worker::new();
    worker.says("a", &["u1", "u2"]);
    let first = worker.read("a").await;
    worker.world.files.put("a", &line("u1"));
    let second = worker.read("a").await;
    assert_eq!(uuids(&second), ["u1"]);
    assert!(second.revision > first.revision);
}

/// The old file is still there and unchanged. It must not be shown meanwhile.
#[tokio::test]
async fn follows_a_move_to_another_conversation_before_and_after_its_file_appears() {
    let worker = Worker::new();
    worker.says("a", &["u1", "a1"]);
    let old = worker.read("a").await;

    let cleared = worker.read("b").await;
    assert!(cleared.entries.is_empty());
    assert!(cleared.revision > old.revision);
    assert_eq!(worker.read("b").await.revision, cleared.revision);

    worker.says("b", &["u2"]);
    let moved = worker.read("b").await;
    assert_eq!(uuids(&moved), ["u2"]);
    assert!(moved.revision > cleared.revision);
}

/// A phone drops what has a lower revision than it holds.
#[tokio::test]
async fn a_restarted_worker_gives_a_revision_above_every_one_before_it() {
    let worker = Worker::new();
    worker.says("a", &["u1"]);
    let mut last = 0;
    for turn in 0..5 {
        worker.says("a", &[&format!("a{turn}")]);
        let read = worker.read("a").await;
        assert!(read.revision > last);
        last = read.revision;
    }

    worker.world.now_ms.fetch_add(1000, Ordering::SeqCst);
    let restarted = Worker::over(Arc::clone(&worker.world));
    // `/clear` right after the restart too, before the new file is there.
    let cleared = restarted.read("b").await;
    assert!(cleared.entries.is_empty());
    assert!(cleared.revision > last);
    assert!(restarted.read("a").await.revision > last);
}

#[tokio::test]
async fn keeps_the_last_conversation_when_reading_it_again_fails_or_finds_nothing() {
    let worker = Worker::new();
    let shaky = of_agent("shaky_agent", json!("a"));
    worker.says("a", &["u1"]);
    let first = worker.read_of("terminal-1", &shaky).await;

    worker.says("a", &["u2"]);
    worker.world.fails.store(true, Ordering::SeqCst);
    assert_eq!(worker.read_of("terminal-1", &shaky).await, first);
    worker.world.fails.store(false, Ordering::SeqCst);
    let second = worker.read_of("terminal-1", &shaky).await;
    assert_eq!(uuids(&second), ["u1", "u2"]);

    worker.world.files.put("a", "");
    assert_eq!(worker.read_of("terminal-1", &shaky).await, second);
    worker.world.files.put("a", &line("u3"));
    assert_eq!(uuids(&worker.read_of("terminal-1", &shaky).await), ["u3"]);
}

/// A failure would end what the phone is sent first, and it would then have to begin again.
#[tokio::test]
async fn is_empty_when_the_first_read_of_a_conversation_fails() {
    let worker = Worker::new();
    let shaky = of_agent("shaky_agent", json!("a"));
    worker.says("a", &["u1"]);
    worker.world.fails.store(true, Ordering::SeqCst);
    let failed = worker.read_of("terminal-1", &shaky).await;
    assert!(failed.entries.is_empty());
    worker.world.fails.store(false, Ordering::SeqCst);
    let retried = worker.read_of("terminal-1", &shaky).await;
    assert_eq!(uuids(&retried), ["u1"]);
    assert!(retried.revision > failed.revision);
}

#[tokio::test]
async fn a_turn_the_file_holds_twice_is_one_entry() {
    let worker = Worker::new();
    worker.says("a", &["u1", "a1", "u1"]);
    assert_eq!(uuids(&worker.read("a").await), ["u1", "a1"]);
}

#[tokio::test]
async fn two_reads_of_one_terminal_that_come_together_parse_once() {
    let worker = Worker::new();
    worker.says("a", &["u1"]);
    let (left, right) = tokio::join!(worker.read("a"), worker.read("a"));
    assert_eq!(worker.parses(), 1);
    assert_eq!(left, right);
    assert!(!left.entries.is_empty());
}

#[tokio::test]
async fn two_terminals_stay_apart() {
    let worker = Worker::new();
    worker.says("a", &["u1"]);
    worker.says("b", &["u2"]);
    let left = worker.read_of("terminal-1", &facts("a")).await;
    let right = worker.read_of("terminal-2", &facts("b")).await;
    assert_eq!(uuids(&left), ["u1"]);
    assert_eq!(uuids(&right), ["u2"]);
    assert_eq!(worker.read_of("terminal-1", &facts("a")).await, left);
    assert_eq!(worker.parses(), 2);
}

#[tokio::test]
async fn the_agent_is_told_the_place_and_the_path_the_session_reported() {
    let worker = Worker::new();
    let mut facts = facts("a");
    facts.transcript_path = Some("/reported/path.jsonl".to_owned());
    facts.cli_target = serde_json::from_value(json!({
        "kind": "wsl", "distro": "Ubuntu", "homeLinux": "/home/dev",
        "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev", "uncRoot": r"\\wsl.localhost\Ubuntu",
    }))
    .unwrap();
    worker.read_of("terminal-1", &facts).await;
    let asked = held(&worker.world.asked).clone();
    assert_eq!(
        asked,
        [json!(["parse", "a", "wsl", "/reported/path.jsonl"])]
    );
}

/// A database in write-ahead mode grows beside its own file.
#[tokio::test]
async fn reads_again_when_only_the_write_ahead_log_grew() {
    let worker = Worker::new();
    let mut facts = facts("a");
    facts.transcript_path = Some("/s/sessions.db".to_owned());
    worker.world.files.put_at("/s/sessions.db", &line("u1"));
    worker.read_of("terminal-1", &facts).await;
    worker.read_of("terminal-1", &facts).await;
    assert_eq!(worker.parses(), 1);
    worker.world.files.put_at("/s/sessions.db-wal", "more");
    worker.read_of("terminal-1", &facts).await;
    assert_eq!(worker.parses(), 2);
}
