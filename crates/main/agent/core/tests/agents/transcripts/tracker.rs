//! The message trail of the board's cards: the original's `message-trail-tracker.test.ts`,
//! `message-trail-artifact-links.test.ts` and the tracker's part of `transcript-readers-reported-path.test.ts`.
//!
//! Time stands still while anything runs, so every wait here is exact.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use kangentic_agent_core::transcripts::{
    MESSAGE_TRAIL_FALLBACK_MIN_INTERVAL, MESSAGE_TRAIL_MAX_SESSIONS, MESSAGE_TRAIL_MIN_INTERVAL,
    MESSAGE_TRAIL_TAIL_BYTES, MessageTrailHost, MessageTrailTracker, ReadFacts, SessionFacts,
    TrailRead, TrailSession, TranscriptCache, TurnReader,
};
use kangentic_agent_launch::conversation::{TranscriptAnchor, TranscriptPositionSource};
use kangentic_shared_types::{AssistantMessageTrailEntry, EventType, TaskArtifactInput};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::sleep;

use super::super::stand_in::held;
use super::world::{ScriptedAgent, World, agents};

/// A read the test lets end.
struct HeldRead {
    facts: ReadFacts,
    end: oneshot::Sender<Option<TrailRead>>,
}

impl HeldRead {
    fn end_at(self, cursor: u64) {
        let read = TrailRead {
            cursor: Some(cursor),
            ..TrailRead::default()
        };
        self.end.send(Some(read)).ok();
    }
}

struct Sessions {
    live: Mutex<BTreeMap<String, TrailSession>>,
    /// What the sessions' rows say. A session without one here has its own id as the agent's.
    rows: Mutex<BTreeMap<String, Option<SessionFacts>>>,
    lookups: Mutex<usize>,
    /// The id the agent takes on while its row is being looked up.
    id_during_lookup: Mutex<Option<String>>,
    /// Reads the files of the world. Without one, each read waits in `reads`.
    agent: Option<(Arc<ScriptedAgent>, TurnReader)>,
    reads: Mutex<Vec<HeldRead>>,
    said: Mutex<Vec<String>>,
    tracker: OnceLock<Arc<MessageTrailTracker<Host>>>,
}

struct Host(Arc<Sessions>);

fn row(agent_session_id: Option<&str>, transcript_path: Option<&str>) -> SessionFacts {
    SessionFacts {
        session_type: "whole_agent".to_owned(),
        agent_session_id: agent_session_id.map(str::to_owned),
        cwd: "/work".to_owned(),
        cli_target: None,
        transcript_path: transcript_path.map(str::to_owned),
    }
}

impl MessageTrailHost for Host {
    fn session(&self, session_id: &str) -> Option<TrailSession> {
        held(&self.0.live).get(session_id).cloned()
    }

    fn session_ids(&self) -> HashSet<String> {
        held(&self.0.live).keys().cloned().collect()
    }

    fn session_facts(&self, session_id: &str, project_id: &str) -> Option<SessionFacts> {
        assert_eq!(project_id, "p1");
        *held(&self.0.lookups) += 1;
        let newer_id = held(&self.0.id_during_lookup).take();
        if let (Some(id), Some(tracker)) = (newer_id, self.0.tracker.get()) {
            tracker.on_agent_session_id(session_id, &id);
        }
        let row_of = held(&self.0.rows).get(session_id).cloned();
        row_of.unwrap_or_else(|| Some(row(Some(session_id), None)))
    }

    async fn read_trail(&self, facts: ReadFacts, cursor: Option<u64>) -> Option<TrailRead> {
        if let Some((agent, reader)) = &self.0.agent {
            return reader.read_trail(&**agent, &facts, cursor).await.ok();
        }
        let (end, ended) = oneshot::channel();
        held(&self.0.reads).push(HeldRead { facts, end });
        ended.await.ok().flatten()
    }

    fn read_landed(&self, session_id: &str) {
        let tracker = self.0.tracker.get().expect("the tracker");
        let (pending, running) = (
            tracker.has_pending_read(session_id),
            tracker.has_read_in_flight(session_id),
        );
        self.0.say(format!(
            "landed {session_id} pending={pending} running={running}"
        ));
    }

    fn read_dropped(&self, session_id: &str) {
        self.0.say(format!("dropped {session_id}"));
    }

    fn trail_changed(
        &self,
        session_id: &str,
        trail: &[AssistantMessageTrailEntry],
        project_id: &str,
    ) {
        self.0
            .say(format!("trail {project_id} {session_id}: {}", texts(trail)));
    }

    fn artifact_links_found(
        &self,
        session_id: &str,
        links: &[TaskArtifactInput],
        project_id: &str,
    ) {
        let links = json!(links);
        self.0
            .say(format!("links {project_id} {session_id}: {links}"));
    }
}

fn texts(trail: &[AssistantMessageTrailEntry]) -> String {
    let texts: Vec<_> = trail.iter().map(|entry| entry.text.as_str()).collect();
    texts.join(" | ")
}

impl Sessions {
    fn say(&self, said: String) {
        held(&self.said).push(said);
    }

    fn start(&self, session_id: &str, is_transient: bool) {
        let session = TrailSession {
            project_id: "p1".to_owned(),
            is_transient,
        };
        held(&self.live).insert(session_id.to_owned(), session);
    }
}

struct Board {
    world: Arc<World>,
    sessions: Arc<Sessions>,
    tracker: Arc<MessageTrailTracker<Host>>,
}

/// Longer than the least time between two reads.
const A_WHILE: Duration = Duration::from_secs(1);

impl Board {
    /// A session `s1`, whose conversation the agent of this name reads.
    fn new(agent: Option<&str>) -> Self {
        let world = World::new(0);
        let agent = agent.map(|name| {
            let mut agents = agents(&world, None).into_iter();
            let agent = agents.find(|agent| {
                use kangentic_agent_core::adapter::AgentAdapter;
                agent.name() == name
            });
            let cache = Arc::new(TranscriptCache::new(world.files.clone()));
            (agent.expect("an agent"), TurnReader::new(cache))
        });
        let sessions = Arc::new(Sessions {
            live: Mutex::default(),
            rows: Mutex::default(),
            lookups: Mutex::default(),
            id_during_lookup: Mutex::default(),
            agent,
            reads: Mutex::default(),
            said: Mutex::default(),
            tracker: OnceLock::new(),
        });
        sessions.start("s1", false);
        let tracker = MessageTrailTracker::new(Host(Arc::clone(&sessions)), Handle::current());
        let tracker = Arc::new(tracker);
        sessions.tracker.set(Arc::clone(&tracker)).ok();
        Self {
            world,
            sessions,
            tracker,
        }
    }

    async fn event(&self, event: EventType) {
        self.tracker.on_event("s1", &event.into());
        sleep(Duration::from_millis(1)).await;
    }

    /// An event, and all the reads it leads to.
    async fn event_and_reads(&self, event: EventType) {
        self.event(event).await;
        sleep(A_WHILE).await;
    }

    /// What was heard since the last time, without the reads that landed.
    fn news(&self) -> Vec<String> {
        let mut said = std::mem::take(&mut *held(&self.sessions.said));
        said.retain(|said| !said.starts_with("landed"));
        said
    }

    fn said(&self) -> Vec<String> {
        std::mem::take(&mut *held(&self.sessions.said))
    }

    /// How many parts of a file were read.
    fn windows(&self) -> usize {
        let asked = held(&self.world.asked);
        asked.iter().filter(|asked| asked[0] == "window").count()
    }

    fn position(&self) -> Option<u64> {
        let anchor = self.tracker.transcript_position("s1");
        anchor.map(|anchor| anchor.byte_offset)
    }

    /// The oldest read that waits.
    fn read(&self) -> HeldRead {
        held(&self.sessions.reads).remove(0)
    }

    fn waiting(&self) -> usize {
        held(&self.sessions.reads).len()
    }

    fn size(&self, id: &str) -> u64 {
        use kangentic_agent_common::files::Files;
        let path = super::world::Conversations::path(id);
        self.world.files.stat(&path).expect("a file").size
    }
}

fn line(line: Value) -> String {
    let mut line = line;
    line["timestamp"] = json!("2026-06-01T00:00:01Z");
    format!("{line}\n")
}

fn user(uuid: &str, text: &str) -> String {
    line(json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": text } }))
}

fn says(uuid: &str, text: &str) -> String {
    let content = json!([{ "type": "text", "text": text }]);
    line(json!({
        "type": "assistant",
        "uuid": uuid,
        "message": { "id": format!("m-{uuid}"), "model": "claude-test", "content": content },
    }))
}

#[tokio::test(start_paused = true)]
async fn the_first_read_starts_near_the_end() {
    let board = Board::new(Some("whole"));
    let filler: String = (0..1500)
        .map(|turn| user(&format!("u{turn}"), &"x".repeat(200)))
        .collect();
    let (long_ago, end) = (
        says("early", "said long ago"),
        says("a1", "late one") + &says("a2", "late two"),
    );
    board.world.files.put("s1", &(long_ago + &filler + &end));
    assert!(board.size("s1") > MESSAGE_TRAIL_TAIL_BYTES * 2);
    board.event(EventType::Idle).await;
    assert_eq!(board.news(), ["trail p1 s1: late one | late two"]);
    assert_eq!(board.windows(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_later_read_adds_what_is_new() {
    let board = Board::new(Some("whole"));
    board.world.files.put("s1", &says("a1", "first"));
    board.event_and_reads(EventType::Idle).await;
    assert_eq!(board.news(), ["trail p1 s1: first"]);
    board.world.files.add("s1", &says("a2", "second"));
    board.event_and_reads(EventType::ToolStart).await;
    assert_eq!(board.news(), ["trail p1 s1: first | second"]);
    board.event_and_reads(EventType::Idle).await;
    assert!(board.news().is_empty());
    // Five at most.
    let more: String = (3..=8)
        .map(|index| says(&format!("a{index}"), &format!("message {index}")))
        .collect();
    board.world.files.add("s1", &more);
    board.event(EventType::Idle).await;
    let newest = "message 4 | message 5 | message 6 | message 7 | message 8";
    assert_eq!(board.news(), [format!("trail p1 s1: {newest}")]);
    assert_eq!(texts(&board.tracker.snapshot()["s1"]), newest);
}

#[tokio::test(start_paused = true)]
async fn events_close_together_cause_two_reads() {
    let board = Board::new(Some("whole"));
    board.world.files.put("s1", &says("a1", "first"));
    for event in [EventType::ToolStart, EventType::Idle, EventType::ToolStart] {
        board.tracker.on_event("s1", &event.into());
    }
    sleep(MESSAGE_TRAIL_MIN_INTERVAL - Duration::from_millis(1)).await;
    assert_eq!(board.windows(), 1);
    sleep(A_WHILE).await;
    assert_eq!(board.windows(), 2);
    assert_eq!(board.news(), ["trail p1 s1: first"]);
}

#[tokio::test(start_paused = true)]
async fn the_end_of_a_tool_and_a_prompt_read_nothing() {
    let board = Board::new(Some("whole"));
    board.world.files.put("s1", &says("a1", "first"));
    board.event_and_reads(EventType::ToolEnd).await;
    board.event_and_reads(EventType::Prompt).await;
    assert_eq!((board.windows(), board.said().len()), (0, 0));
    board.event(EventType::ToolStart).await;
    assert_eq!(board.news(), ["trail p1 s1: first"]);
    // One the app does not know of may have brought a message.
    board.world.files.add("s1", &says("a2", "second"));
    sleep(A_WHILE).await;
    board.news();
    board.world.files.add("s1", &says("a3", "third"));
    let unknown = serde_json::from_value(json!("a_new_event")).expect("an event");
    board.tracker.on_event("s1", &unknown);
    sleep(Duration::from_millis(1)).await;
    assert_eq!(board.news(), ["trail p1 s1: first | second | third"]);
}

#[tokio::test(start_paused = true)]
async fn a_file_that_got_shorter_is_read_from_near_its_end() {
    let board = Board::new(Some("whole"));
    board.world.files.put("s1", &says("a1", &"x".repeat(300)));
    board.event_and_reads(EventType::Idle).await;
    board.news();
    board.world.files.put("s1", &says("b1", "fresh"));
    board.event(EventType::Idle).await;
    assert!(board.news()[0].ends_with(" | fresh"));
}

#[tokio::test(start_paused = true)]
async fn an_agent_with_no_partial_reads_is_parsed_again_less_often() {
    let board = Board::new(Some("plain"));
    board
        .world
        .files
        .put("s1", &(says("a1", "alpha") + &says("a2", "beta")));
    board.event(EventType::Idle).await;
    assert_eq!(board.news(), ["trail p1 s1: alpha | beta"]);
    assert_eq!(board.position(), None);
    // The second read was asked for before the first told what kind of agent it is.
    sleep(A_WHILE).await;
    board.world.files.add("s1", &says("a3", "gamma"));
    board.event_and_reads(EventType::Idle).await;
    assert!(board.news().is_empty());
    sleep(MESSAGE_TRAIL_FALLBACK_MIN_INTERVAL).await;
    assert_eq!(board.news(), ["trail p1 s1: alpha | beta | gamma"]);
}

#[tokio::test(start_paused = true)]
async fn a_command_terminal_has_no_trail() {
    let board = Board::new(Some("whole"));
    board.sessions.start("s1", true);
    board.event_and_reads(EventType::Idle).await;
    board.tracker.schedule("nobody");
    sleep(A_WHILE).await;
    assert_eq!((board.windows(), board.said().len()), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_trail_goes_with_its_session() {
    let board = Board::new(Some("whole"));
    board.world.files.put("s1", &says("a1", "first"));
    board.event_and_reads(EventType::Idle).await;
    assert_eq!(texts(&board.tracker.snapshot()["s1"]), "first");
    held(&board.sessions.live).clear();
    assert!(board.tracker.snapshot().is_empty());
    board.sessions.start("s1", false);
    assert!(board.tracker.snapshot().is_empty(), "it was only hidden");

    // Told of the removal, it does not wait to be asked, and reads no more.
    board.event(EventType::Idle).await;
    assert_eq!(texts(&board.tracker.snapshot()["s1"]), "first");
    let windows = board.windows();
    board.tracker.on_session_removed("s1");
    assert!(board.tracker.snapshot().is_empty());
    sleep(A_WHILE).await;
    assert_eq!(board.windows(), windows);
}

#[tokio::test(start_paused = true)]
async fn another_conversation_goes_on_in_the_same_trail() {
    let board = Board::new(Some("whole"));
    let files = &board.world.files;
    files.put("s1", &says("a1", "from the first file"));
    files.put("forked", &says("b1", "from the forked file"));
    board.event_and_reads(EventType::Idle).await;
    let end_of = |id: &str| Some(board.size(id) - 1);
    // On the newline that ends the last line read.
    assert_eq!(board.position(), end_of("s1"));
    board.news();
    board.tracker.on_agent_session_id("s1", "forked");
    assert_eq!(board.position(), None);
    sleep(A_WHILE).await;
    assert_eq!(
        board.news(),
        ["trail p1 s1: from the first file | from the forked file"]
    );
    let anchor = TranscriptAnchor {
        agent_session_id: "forked".to_owned(),
        byte_offset: board.size("forked") - 1,
        opens_conversation: false,
    };
    assert_eq!(board.tracker.transcript_position("s1"), Some(anchor));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_read_before_the_agent_has_an_id() {
    for facts in [None, Some(row(None, None)), Some(row(Some(""), None))] {
        let board = Board::new(None);
        held(&board.sessions.rows).insert("s1".to_owned(), facts);
        board.event(EventType::Idle).await;
        assert_eq!(board.said(), ["landed s1 pending=true running=false"]);
        assert_eq!((board.waiting(), board.position()), (0, None));
        // The row has it by the next read.
        held(&board.sessions.rows).clear();
        sleep(A_WHILE).await;
        assert_eq!(board.read().facts.agent_session_id, "s1");
    }
}

#[tokio::test(start_paused = true)]
async fn a_read_of_the_file_a_session_left_moves_no_place() {
    let board = Board::new(None);
    board.event(EventType::Idle).await;
    board.tracker.on_agent_session_id("s1", "forked");
    board.read().end_at(500);
    sleep(Duration::from_millis(5)).await;
    assert_eq!(board.position(), None);
    sleep(A_WHILE).await;
    let read = board.read();
    assert_eq!(read.facts.agent_session_id, "forked");
    read.end_at(40);
    sleep(Duration::from_millis(5)).await;
    assert_eq!(board.position(), Some(40));
}

/// The original looks the row up without waiting, so there this cannot happen.
#[tokio::test(start_paused = true)]
async fn an_id_that_comes_during_the_lookup_wins_over_the_row() {
    let board = Board::new(None);
    *held(&board.sessions.id_during_lookup) = Some("forked".to_owned());
    board.event_and_reads(EventType::Idle).await;
    assert_eq!(board.read().facts.agent_session_id, "forked");
}

/// The agent says its id right after its first event, and the row still has the one before.
#[tokio::test(start_paused = true)]
async fn an_id_that_comes_before_the_lookup_begins_wins_over_the_row() {
    let board = Board::new(None);
    board.tracker.on_event("s1", &EventType::Idle.into());
    board.tracker.on_agent_session_id("s1", "forked");
    sleep(A_WHILE).await;
    assert_eq!(board.read().facts.agent_session_id, "forked");
}

#[tokio::test(start_paused = true)]
async fn a_read_is_pending_until_the_last_one_landed() {
    let board = Board::new(None);
    let tracker = &board.tracker;
    let state = || {
        (
            tracker.has_pending_read("s1"),
            tracker.has_read_in_flight("s1"),
        )
    };
    assert_eq!(state(), (false, false));
    assert!(!tracker.has_pending_read("never-seen"));
    board.event(EventType::Idle).await;
    assert_eq!(state(), (true, true));
    // The next one is due at once after this, and waits for it.
    sleep(A_WHILE).await;
    assert_eq!((board.waiting(), state()), (1, (true, true)));
    board.read().end_at(100);
    sleep(Duration::from_millis(5)).await;
    assert_eq!(board.said(), ["landed s1 pending=true running=false"]);
    assert_eq!((board.waiting(), state()), (0, (true, false)));
    sleep(A_WHILE).await;
    assert_eq!((board.waiting(), state()), (1, (true, true)));
    board.read().end_at(100);
    sleep(A_WHILE).await;
    assert_eq!(board.said(), ["landed s1 pending=false running=false"]);
    assert_eq!((board.waiting(), state()), (0, (false, false)));
}

#[tokio::test(start_paused = true)]
async fn a_read_that_ends_in_time_leaves_the_second_one_pending() {
    let board = Board::new(None);
    board.event(EventType::Idle).await;
    board.read().end_at(100);
    sleep(Duration::from_millis(5)).await;
    assert_eq!(board.said(), ["landed s1 pending=true running=false"]);
    sleep(A_WHILE).await;
    board.read().end_at(100);
    sleep(A_WHILE).await;
    assert_eq!(board.said(), ["landed s1 pending=false running=false"]);
    assert_eq!(board.waiting(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_failed_lands_as_well() {
    let board = Board::new(None);
    board.event(EventType::Idle).await;
    board.read().end.send(None).ok();
    sleep(Duration::from_millis(5)).await;
    assert_eq!(board.said(), ["landed s1 pending=true running=false"]);
    assert_eq!(board.position(), None);
}

#[tokio::test(start_paused = true)]
async fn a_removed_session_drops_its_read() {
    let board = Board::new(None);
    board.event(EventType::Idle).await;
    board.tracker.on_session_removed("s1");
    assert_eq!(board.said(), ["dropped s1"]);
    assert!(!board.tracker.has_pending_read("s1"));
    board.read().end_at(100);
    sleep(A_WHILE).await;
    assert!(board.said().is_empty());
    assert_eq!(board.waiting(), 0);
}

/// Sessions `s0` up to the most that are kept.
fn fill(board: &Board) {
    for index in 0..MESSAGE_TRAIL_MAX_SESSIONS {
        let id = format!("s{index}");
        board.sessions.start(&id, false);
        board.tracker.schedule(&id);
    }
    board.sessions.start("one-more", false);
}

#[tokio::test(start_paused = true)]
async fn the_oldest_session_makes_room() {
    let board = Board::new(Some("whole"));
    board.world.files.put("s0", &says("a1", "first"));
    fill(&board);
    sleep(Duration::from_millis(1)).await;
    assert_eq!(texts(&board.tracker.snapshot()["s0"]), "first");
    board.said();
    let of_oldest = || {
        let asked = held(&board.world.asked);
        asked.iter().filter(|asked| asked[1] == "s0").count()
    };
    let before = of_oldest();
    board.tracker.schedule("one-more");
    // Its read had landed, so none is dropped, and its second read is not made.
    assert!(!board.tracker.snapshot().contains_key("s0"));
    assert!(!board.tracker.has_pending_read("s0"));
    assert!(board.tracker.has_pending_read("s1"));
    sleep(A_WHILE).await;
    assert_eq!(of_oldest(), before);
    assert!(board.news().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_read_that_runs_is_dropped_with_the_oldest_session() {
    let board = Board::new(None);
    fill(&board);
    // Asks for another read once this one ended.
    board.tracker.schedule("s0");
    sleep(Duration::from_millis(1)).await;
    assert!(board.said().is_empty());
    board.tracker.schedule("one-more");
    assert_eq!(board.said(), ["dropped s0"]);
    assert!(!board.tracker.has_read_in_flight("s0"));
    let oldest = {
        let mut reads = held(&board.sessions.reads);
        let at = reads
            .iter()
            .position(|read| read.facts.agent_session_id == "s0");
        reads.remove(at.expect("the read of the oldest"))
    };
    // What it found is still told, and nothing is read after it.
    let message = json!({ "uuid": "a1", "ts": 1, "text": "late" });
    let read = json!({ "previews": [message], "cursor": 5, "usedFallback": false });
    let read = serde_json::from_value(read).expect("a read");
    oldest.end.send(Some(read)).ok();
    sleep(A_WHILE).await;
    assert_eq!(board.said(), ["trail p1 s0: late"]);
    let reads = held(&board.sessions.reads);
    assert!(reads.iter().all(|read| read.facts.agent_session_id != "s0"));
}

#[tokio::test(start_paused = true)]
async fn after_the_end_nothing_is_read() {
    let board = Board::new(None);
    board.event(EventType::Idle).await;
    board.read().end_at(100);
    sleep(Duration::from_millis(5)).await;
    board.tracker.dispose();
    sleep(A_WHILE).await;
    assert_eq!(board.waiting(), 0);
}

const FIGMA: &str = "https://www.figma.com/design/AbC123xyz/My-File";
const MIRO: &str = "https://miro.com/app/board/uXjVabc123=/";

#[tokio::test(start_paused = true)]
async fn a_link_is_announced_once_and_again_when_it_gets_a_name() {
    let board = Board::new(Some("whole"));
    let links = || {
        let mut news = board.news();
        news.retain(|said| said.starts_with("links"));
        news
    };
    let files = &board.world.files;
    files.put("s1", &says("a1", &format!("Mockup: {FIGMA}")));
    board.event_and_reads(EventType::Idle).await;
    assert_eq!(links(), [format!(r#"links p1 s1: [{{"url":"{FIGMA}"}}]"#)]);
    files.add("s1", &says("a2", &format!("Still {FIGMA}, and {MIRO}")));
    board.event_and_reads(EventType::ToolStart).await;
    assert_eq!(links(), [format!(r#"links p1 s1: [{{"url":"{MIRO}"}}]"#)]);
    files.add(
        "s1",
        &says("a3", &format!("Updated the [Checkout flow]({FIGMA}).")),
    );
    board.event_and_reads(EventType::ToolStart).await;
    let named =
        format!(r#"links p1 s1: [{{"url":"{FIGMA}","name":"Checkout flow","nameFrom":"link"}}]"#);
    assert_eq!(links(), [named]);
    files.add(
        "s1",
        &says("a4", &format!("See {FIGMA} or the [Redesign]({FIGMA}).")),
    );
    board.event_and_reads(EventType::ToolStart).await;
    assert!(links().is_empty());
}

/// What the user typed and what a tool answered are not the agent's own words.
#[tokio::test(start_paused = true)]
async fn a_link_the_agent_did_not_write_is_not_announced() {
    let board = Board::new(Some("whole"));
    let links = || {
        let mut news = board.news();
        news.retain(|said| said.starts_with("links"));
        news
    };
    let answer = json!([{ "type": "tool_result", "tool_use_id": "call-1", "content": FIGMA }]);
    let answered = json!({ "role": "user", "content": answer });
    let input = json!({ "url": FIGMA });
    let call = json!([{ "type": "tool_use", "id": "call-1", "name": "Open", "input": input }]);
    let called = json!({ "id": "m-a1", "model": "claude-test", "content": call });
    let files = &board.world.files;
    files.put("s1", &user("u1", &format!("Look at {FIGMA}")));
    files.add(
        "s1",
        &line(json!({ "type": "assistant", "uuid": "a1", "message": called })),
    );
    files.add(
        "s1",
        &line(json!({ "type": "user", "uuid": "u2", "message": answered })),
    );
    files.add("s1", &says("a2", &format!("I drew {MIRO}")));
    board.event_and_reads(EventType::Idle).await;
    assert_eq!(links(), [format!(r#"links p1 s1: [{{"url":"{MIRO}"}}]"#)]);
}

#[tokio::test(start_paused = true)]
async fn the_row_is_asked_until_it_has_the_path_the_agent_reported() {
    let board = Board::new(None);
    let set = |facts| held(&board.sessions.rows).insert("s1".to_owned(), Some(facts));
    let read = async || {
        board.event(EventType::Idle).await;
        let read = board.read();
        let path = read.facts.transcript_path.clone();
        read.end_at(1);
        sleep(A_WHILE).await;
        // The second read of the event.
        board.read().end_at(1);
        sleep(A_WHILE).await;
        path
    };
    set(row(Some("c1"), None));
    assert_eq!(read().await, None);
    // Of another conversation.
    set(row(Some("c2"), Some("/other.jsonl")));
    assert_eq!(read().await, None);
    set(row(Some("c1"), Some("/moved.jsonl")));
    assert_eq!(read().await.as_deref(), Some("/moved.jsonl"));
    let lookups = *held(&board.sessions.lookups);
    set(row(Some("c1"), Some("/again.jsonl")));
    assert_eq!(read().await.as_deref(), Some("/moved.jsonl"));
    assert_eq!(*held(&board.sessions.lookups), lookups);
}
