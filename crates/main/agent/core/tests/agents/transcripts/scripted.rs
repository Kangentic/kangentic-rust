//! The recorded scenarios: `fixtures/recordings/transcripts.ts` has the same steps for the original.

use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_core::adapter::{AgentAdapter, Feature, ParsedTranscript};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_core::transcripts::{
    ArchivedConversation, ArchivedPage, ConversationStore, HistoryPageRequest, LocateRequest,
    ReadFacts, StitchedEntries, TranscriptCache, TranscriptError, Transcripts, TurnReader,
    clamp_span,
};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, StoredCliTarget, TranscriptEntry, TranscriptLocateResponse, TranscriptPageDirection,
    TranscriptPageResponse,
};
use rusqlite::Connection;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::super::stand_in::held;
use super::world::{Conversations, World, agents};

/// 2026-12-24T09:08:07.000Z
const NOW_MS: i64 = 1_798_103_287_000;
/// 2026-09-30T12:00:00.000Z
const EPOCH_MS: i64 = 1_790_769_600_000;

fn cases(recording: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), recording)
}

/// `count` turns, each a question and an answer.
fn turns(first: i64, count: i64, minutes: i64, padding: usize) -> String {
    let mut text = String::new();
    for turn in first..first + count {
        let stamp = if minutes == 0 {
            String::new()
        } else {
            let at = jiff::Timestamp::from_millisecond(EPOCH_MS + turn * minutes * 60_000)
                .expect("a time");
            format!(r#","timestamp":"{at:.3}""#)
        };
        let details = "detail ".repeat(padding);
        writeln!(
            text,
            r#"{{"type":"user","uuid":"user-{turn}"{stamp},"message":{{"role":"user","content":"question {turn}"}}}}"#
        )
        .expect("a line");
        writeln!(
            text,
            r#"{{"type":"assistant","uuid":"assistant-{turn}"{stamp},"message":{{"id":"message-{turn}","model":"claude-test","content":[{{"type":"text","text":"answer {turn} {details}"}}]}}}}"#
        )
        .expect("a line");
    }
    text
}

/// `count` results of a tool, 200,000 characters each.
fn wide(count: usize) -> String {
    let content = "w".repeat(200_000);
    let line = |index| {
        format!(
            r#"{{"type":"user","uuid":"w{index}","timestamp":"2026-09-30T12:01:00.000Z","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"mcp-1","content":"{content}"}}]}}}}"#
        ) + "\n"
    };
    (0..count).map(line).collect()
}

/// Keys in the order of the alphabet, and the length and the end of a long text.
fn shown(value: Value) -> Value {
    match value {
        Value::String(text) if js::length(&text) > 300 => {
            json!(format!(
                "{}: {}",
                js::length(&text),
                js::last_units(&text, 60)
            ))
        }
        Value::Array(items) => items.into_iter().map(shown).collect(),
        Value::Object(members) => {
            let mut members: Vec<_> = members.into_iter().collect();
            members.sort_by(|(left, _), (right, _)| left.cmp(right));
            let members = members
                .into_iter()
                .map(|(key, member)| (key, shown(member)));
            Value::Object(members.collect::<Map<_, _>>())
        }
        value => value,
    }
}

fn uuids<'entry>(entries: impl IntoIterator<Item = &'entry TranscriptEntry>) -> String {
    let uuid = |entry| json!(entry)["uuid"].as_str().unwrap_or_default().to_owned();
    entries.into_iter().map(uuid).collect::<Vec<_>>().join(" ")
}

/// A long list as its ids.
fn listed(entries: &[TranscriptEntry]) -> Value {
    if entries.len() > 9 {
        json!(uuids(entries))
    } else {
        json!(entries)
    }
}

/// Leaves out the member when there is no value.
fn with(mut answer: Value, member: &str, value: Option<Value>) -> Value {
    if let Some(value) = value {
        answer[member] = value;
    }
    answer
}

#[derive(Clone, Deserialize)]
struct ArchivedRow {
    start: u64,
    end: u64,
    entries: Vec<TranscriptEntry>,
}

impl ArchivedRow {
    /// `archiveRowLineStart`: `start` is one byte before the row's first line, but for the first row.
    const fn line_start(&self) -> u64 {
        if self.start == 0 { 0 } else { self.start + 1 }
    }
}

#[derive(Clone, Deserialize)]
struct Archive {
    revision: i64,
    rows: Vec<ArchivedRow>,
    tail: usize,
    #[serde(default)]
    fails: bool,
}

/// A project's database, and a statement that runs after so many questions to it.
struct Database(Mutex<Connection>, Mutex<Option<(u32, &'static str)>>);

impl IndexDatabase for Database {
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        let connection = held(&self.0);
        let answer = work(&connection);
        let mut then = held(&self.1);
        if let Some((left, statement)) = then.as_mut() {
            *left -= 1;
            if *left == 0 {
                connection.execute_batch(statement).expect("a statement");
                *then = None;
            }
        }
        answer
    }
}

/// A project's database, and an archive that holds what a scenario put in it.
struct Project {
    database: Database,
    archives: Mutex<IndexMap<String, (Archive, Arc<ArchivedConversation>)>>,
}

impl Project {
    fn new() -> Self {
        let connection = project_in_memory(&SystemStamps).expect("a database");
        connection
            .execute_batch("PRAGMA foreign_keys = OFF")
            .expect("a setting");
        Self {
            database: Database(Mutex::new(connection), Mutex::default()),
            archives: Mutex::default(),
        }
    }

    fn put_archive(&self, id: String, archive: Archive) {
        let rows = &archive.rows[archive.rows.len().saturating_sub(archive.tail)..];
        let read = Arc::new(ArchivedConversation {
            entries: Arc::new(rows.iter().flat_map(|row| row.entries.clone()).collect()),
            starts_at: rows[0].line_start(),
            total_bytes: rows[rows.len() - 1].end,
        });
        held(&self.archives).insert(id, (archive, read));
    }

    fn archive(&self, id: &str) -> Result<Option<(Archive, Arc<ArchivedConversation>)>, Caught> {
        match held(&self.archives).get(id) {
            Some((archive, _)) if archive.fails => {
                Err(Caught::named("Error", "the archive is broken"))
            }
            archive => Ok(archive.cloned()),
        }
    }
}

impl ConversationStore for Project {
    type Database = Database;

    fn database(&self) -> &Database {
        &self.database
    }

    async fn read_archived_conversation(
        &self,
        agent_session_id: &str,
        _max_source_bytes: u64,
    ) -> Result<Option<Arc<ArchivedConversation>>, Caught> {
        Ok(self.archive(agent_session_id)?.map(|(_, read)| read))
    }

    async fn read_archived_page(
        &self,
        agent_session_id: &str,
        direction: TranscriptPageDirection,
        position: u64,
    ) -> Result<Option<ArchivedPage>, Caught> {
        let Some((archive, _)) = self.archive(agent_session_id)? else {
            return Ok(None);
        };
        let rows = &archive.rows;
        let total = rows[rows.len() - 1].end;
        if total == 0 {
            return Ok(None);
        }
        let row = match direction {
            TranscriptPageDirection::Before => rows.iter().rfind(|row| row.line_start() < position),
            TranscriptPageDirection::After => rows.iter().find(|row| row.end >= position),
            TranscriptPageDirection::Around => rows
                .iter()
                .rfind(|row| row.start <= position)
                .or(rows.first()),
        };
        Ok(row.map(|row| {
            let (mut start, mut end) = (row.line_start(), row.end);
            if end < total {
                end += 1;
            }
            match direction {
                TranscriptPageDirection::Before => end = end.min(position),
                TranscriptPageDirection::After => start = start.max(position),
                TranscriptPageDirection::Around => {}
            }
            ArchivedPage {
                entries: row.entries.clone(),
                revision: archive.revision,
                start_position: start,
                end_position: end,
                total_position: total,
                reached_start: row.start == 0,
            }
        }))
    }
}

/// The values of a step after its name.
struct Values(Vec<Value>);

impl Values {
    /// A value that is not there, and one that is `undefined`, is `null`.
    fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.0.get(index).cloned().unwrap_or(Value::Null);
        serde_json::from_value(value).expect("a value the step takes")
    }

    fn id(&self) -> String {
        self.get(0)
    }
}

/// Changes something between two questions, if that is what the step does.
fn change(world: &World, project: &Project, name: &str, values: &Values) -> bool {
    let files = &world.files;
    match name {
        "sql" => held(&project.database.0)
            .execute_batch(&values.id())
            .expect("a statement"),
        "write" => files.put(&values.id(), &values.get::<String>(1)),
        "append" => files.add(&values.id(), &values.get::<String>(1)),
        "turns" => {
            let minutes = values.get::<Option<i64>>(3).unwrap_or(1);
            let padding = values.get::<Option<usize>>(4).unwrap_or(8);
            files.add(
                &values.id(),
                &turns(values.get(1), values.get(2), minutes, padding),
            );
        }
        "wide" => files.add(&values.id(), &wide(values.get(1))),
        "remove" => files.remove(&values.id()),
        "archive" => project.put_archive(values.id(), values.get(1)),
        "pageBytes" => world.page_bytes.store(values.get(0), Ordering::SeqCst),
        "tick" => world.tick_ms.store(values.get(0), Ordering::SeqCst),
        "shrink" => *held(&world.shrink_to) = Some(values.get(0)),
        // The parser has these from the start.
        "window" | "budget" => {}
        _ => return false,
    }
    true
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Facts {
    transcript_path: Option<String>,
    cli_target: Option<StoredCliTarget>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Anchor {
    agent_session_id: String,
    byte_offset: u64,
    #[serde(default)]
    opens_conversation: bool,
}

/// What a scenario asks, and what is kept between two questions.
struct Questions {
    project: Project,
    registry: Arc<AgentRegistry>,
    transcripts: Transcripts,
    turns: TurnReader,
    last_entries: Mutex<Option<StitchedEntries>>,
}

impl Questions {
    fn new(world: &Arc<World>, window_bytes: Option<u64>, budget: Option<u64>) -> Self {
        let mut registry = AgentRegistry::default();
        for agent in agents(world, window_bytes) {
            registry.register(agent);
        }
        let (registry, files) = (Arc::new(registry), world.files.clone());
        let cache = Arc::new(match window_bytes {
            Some(bytes) => TranscriptCache::with_window(files, bytes),
            None => TranscriptCache::new(files),
        });
        let (agents, clock) = (Arc::clone(&registry), Arc::clone(world));
        let transcripts = match budget {
            Some(budget) => Transcripts::with_stitch_budget(agents, cache.clone(), clock, budget),
            None => Transcripts::new(agents, cache.clone(), clock),
        };
        Self {
            project: Project::new(),
            registry,
            transcripts,
            turns: TurnReader::new(cache),
            last_entries: Mutex::default(),
        }
    }

    async fn session(&self, values: &Values) -> Result<Value, TranscriptError> {
        let Some(resolved) = self
            .transcripts
            .resolve_session(&self.project, &values.id())
            .await?
        else {
            return Ok(Value::Null);
        };
        let answer = json!({
            "record": resolved.record.id,
            "taskTitle": resolved.task_title,
            "agentName": resolved.agent_name,
            "source": resolved.source,
            "sourcePath": resolved.source_path,
            "entries": listed(&resolved.entries),
            "degraded": resolved.degraded,
            "extent": resolved.extent,
        });
        let reason = resolved.unavailable_reason.map(|reason| json!(reason));
        Ok(with(answer, "unavailableReason", reason))
    }

    async fn task(&self, values: &Values) -> Result<Value, TranscriptError> {
        let (anchor, fallback) = (values.id(), values.get::<Option<String>>(1));
        let asked = self
            .transcripts
            .resolve_task(&self.project, &anchor, fallback.as_deref());
        let Some(resolved) = asked.await? else {
            return Ok(Value::Null);
        };
        let last = held(&self.last_entries).replace(Arc::clone(&resolved.entries));
        let is_same = last.is_some_and(|last| Arc::ptr_eq(&last, &resolved.entries));
        let entries: Vec<_> = resolved
            .entries
            .iter()
            .map(|entry| (**entry).clone())
            .collect();
        let answer = json!({
            "record": resolved.record.id,
            "taskTitle": resolved.task_title,
            "agentName": resolved.agent_name,
            "source": resolved.source,
            "sourcePath": resolved.source_path,
            "entries": if is_same { json!("the same") } else { listed(&entries) },
            "degraded": resolved.degraded,
            "sessions": resolved.sessions,
            "revision": resolved.revision,
            "archivedAgentName": resolved.archived_agent_name,
            "conversations": resolved.conversations,
        });
        let reason = resolved.unavailable_reason.map(|reason| json!(reason));
        Ok(with(answer, "unavailableReason", reason))
    }

    async fn page(
        &self,
        request: &HistoryPageRequest,
    ) -> Result<TranscriptPageResponse, TranscriptError> {
        self.transcripts
            .read_history_page(&self.project, request)
            .await
    }

    /// Every page from the end to the start: where each begins, and what it holds.
    async fn walk(&self, values: &Values) -> Result<Value, TranscriptError> {
        let mut request = HistoryPageRequest::new(values.id(), TranscriptPageDirection::Before);
        request.cursor = values.get(1);
        let mut pages = Vec::new();
        while pages.len() < 40 {
            let page = match self.page(&request).await? {
                TranscriptPageResponse::Ok(page) => page,
                other => {
                    pages.push(json!(other));
                    break;
                }
            };
            pages.push(json!([
                page.start_position,
                page.end_position,
                uuids(&page.entries)
            ]));
            if page.reached_start {
                break;
            }
            request.cursor = Some(page.start_cursor);
        }
        Ok(json!(pages))
    }

    async fn turn(&self, name: &str, values: &Values) -> Result<Value, TranscriptError> {
        let adapter = self
            .registry
            .get_or_throw(&values.id())
            .expect("an agent of the recording");
        let adapter: &dyn AgentAdapter = &**adapter;
        let more: Option<Facts> = values.get(if name == "latest" { 1 } else { 2 });
        let more = more.unwrap_or_default();
        let facts = ReadFacts {
            session_type: adapter.facts().session_type.to_owned(),
            agent_session_id: "c1".to_owned(),
            cwd: "/work".to_owned(),
            cli_target: more.cli_target,
            transcript_path: more.transcript_path,
        };
        let since = || {
            let anchor: Option<Anchor> = values.get(1);
            anchor.map(|anchor| TranscriptAnchor {
                agent_session_id: anchor.agent_session_id,
                byte_offset: anchor.byte_offset,
                opens_conversation: anchor.opens_conversation,
            })
        };
        let turns = &self.turns;
        Ok(match name {
            "trail" => {
                let mut read = json!(turns.read_trail(adapter, &facts, values.get(1)).await?);
                // The original's answer for an agent it cannot read has no list of links, which counts as an empty one.
                if !adapter.has(Feature::ParsesTranscript)
                    && let Some(members) = read.as_object_mut()
                {
                    members.remove("artifactLinks");
                }
                read
            }
            "reply" => json!(
                turns
                    .read_final_reply(adapter, &facts, since().as_ref())
                    .await?
            ),
            "turn" => json!(
                turns
                    .read_turn_user_messages(adapter, &facts, since().as_ref())
                    .await?
            ),
            "owner" => json!(
                turns
                    .read_owner_replies(adapter, &facts, &values.get::<String>(1))
                    .await?
            ),
            _ => json!(turns.read_latest_turn_messages(adapter, &facts).await?),
        })
    }

    async fn answer(&self, name: &str, values: &Values) -> Result<Value, TranscriptError> {
        let (transcripts, project) = (&self.transcripts, &self.project);
        Ok(match name {
            "find" => {
                let found = transcripts.find_record(project.database(), &values.id())?;
                found.map_or(Value::Null, |found| {
                    json!({
                        "title": found.title,
                        "id": found.record.id,
                        "sessionType": found.record.session_type,
                        "taskId": found.record.task_id,
                        "cwd": found.record.cwd,
                    })
                })
            }
            "session" => self.session(values).await?,
            "task" => self.task(values).await?,
            "revision" => {
                let entries = transcripts.entries_at_revision(&values.id(), values.get(1));
                json!(entries.map(|entries| uuids(entries.iter().map(|entry| &**entry))))
            }
            "held" => json!(transcripts.stitches_held()),
            "saved" => {
                let saved = transcripts.read_saved(project, &values.id()).await;
                saved.map_or(Value::Null, |saved| {
                    let answer =
                        json!({ "entries": listed(&saved.entries), "source": saved.source });
                    let total = saved.total_position.map(|total| json!(total));
                    with(answer, "totalPosition", total)
                })
            }
            "page" => {
                let asked: Value = values.get(0);
                let direction =
                    serde_json::from_value(asked["direction"].clone()).expect("a direction");
                let mut request = HistoryPageRequest::new(
                    asked["conversationId"].as_str().expect("an id"),
                    direction,
                );
                let text = |member: &str| asked[member].as_str().map(str::to_owned);
                (request.cursor, request.source_token) = (text("cursor"), text("sourceToken"));
                request.position = asked["position"].as_u64();
                request.until_position = asked["untilPosition"].as_u64();
                request.max_bytes = asked["maxBytes"].as_u64().unwrap_or(request.max_bytes);
                with_listed(json!(self.page(&request).await?))
            }
            "walk" => self.walk(values).await?,
            "timeline" => json!(
                transcripts
                    .read_history_timeline(project, &values.id())
                    .await?
            ),
            "locate" => {
                let asked: Value = values.get(0);
                let text = |member: &str| asked[member].as_str().expect("an id").to_owned();
                let request = LocateRequest {
                    session_id: text("sessionId"),
                    turn_uuid: text("turnUuid"),
                    turn_ts: asked["turnTs"].as_f64().map(Number::new),
                    chunk_id: asked["chunkId"].as_i64(),
                };
                match transcripts.locate_history_turn(project, &request).await? {
                    TranscriptLocateResponse::Found { page } => {
                        json!({ "status": "found", "page": with_listed(json!(page)) })
                    }
                    other => json!(other),
                }
            }
            name => self.turn(name, values).await?,
        })
    }
}

/// A page with its entries as their ids, when there are many.
fn with_listed(mut page: Value) -> Value {
    if page["entries"]
        .as_array()
        .is_some_and(|entries| entries.len() > 9)
    {
        let entries: Vec<TranscriptEntry> =
            serde_json::from_value(page["entries"].take()).expect("the entries of a page");
        page["entries"] = json!(uuids(&entries));
    }
    page
}

/// Answers a scenario's questions, each with what the agents were asked for it.
async fn answers_to(steps: Vec<Vec<Value>>) -> Vec<Value> {
    let setting = |name: &str| {
        let set = steps.iter().find(|step| step[0] == name);
        set.and_then(|step| step[1].as_u64())
    };
    let world = World::new(NOW_MS);
    let questions = Questions::new(&world, setting("window"), setting("budget"));
    let mut answers = Vec::new();
    for mut step in steps {
        let values = Values(step.split_off(1));
        let name = step[0].as_str().expect("a name");
        if change(&world, &questions.project, name, &values) {
            continue;
        }
        held(&world.asked).clear();
        let answer = match questions.answer(name, &values).await {
            Ok(answer) => shown(answer),
            Err(error) => json!({ "error": error.to_string() }),
        };
        let mut said = vec![json!(name), answer];
        said.append(&mut held(&world.asked));
        answers.push(Value::Array(said));
    }
    answers
}

/// Every scenario of a recording. A difference names its question.
async fn check(recording: &str) {
    for case in cases(recording) {
        case.assert_returns(&answers_to(case.argument(0)).await);
    }
}

#[tokio::test]
async fn one_session_is_read_from_its_file_the_archive_or_the_index() {
    check("transcript-sessions").await;
}

#[tokio::test]
async fn the_sessions_of_a_task_are_joined() {
    check("transcript-tasks").await;
}

#[tokio::test]
async fn a_long_conversation_is_paged_and_has_a_timeline() {
    check("transcript-pages").await;
}

#[tokio::test]
async fn a_turn_is_found_in_the_history() {
    check("transcript-locate").await;
}

#[tokio::test]
async fn the_newest_messages_are_read() {
    check("transcript-reads").await;
}

/// What tells a viewer which entries it has already.
#[tokio::test]
async fn joining_again_keeps_the_entries_that_did_not_change() {
    let steps = [
        json!([
            "sql",
            "INSERT INTO tasks (id, display_id, title, swimlane_id, position, created_at, updated_at) VALUES ('t1', 1, 'T', 'lane', 0, 't', 't')"
        ]),
        json!([
            "sql",
            "INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, status, started_at) VALUES ('s1', 't1', 'whole_agent', 'c1', 'agent', '/work', 'suspended', 't')"
        ]),
        json!(["turns", "c1", 0, 3]),
    ];
    let world = World::new(NOW_MS);
    let questions = Questions::new(&world, None, None);
    for mut step in steps.map(|step| serde_json::from_value::<Vec<Value>>(step).expect("a step")) {
        let values = Values(step.split_off(1));
        assert!(change(
            &world,
            &questions.project,
            step[0].as_str().expect("a name"),
            &values
        ));
    }
    let joined = async || {
        let task = questions
            .transcripts
            .resolve_task(&questions.project, "s1", None);
        task.await.expect("an answer").expect("a task")
    };
    let first = joined().await;
    world.files.add("c1", &turns(3, 1, 1, 8));
    let second = joined().await;
    assert_eq!((first.revision, second.revision), (1, 2));
    assert_eq!((first.entries.len(), second.entries.len()), (6, 8));
    let mut pairs = first.entries.iter().zip(second.entries.iter());
    assert!(pairs.all(|(before, after)| Arc::ptr_eq(before, after)));
}

#[tokio::test]
async fn the_cache_keeps_the_64_conversations_read_last() {
    let world = World::new(NOW_MS);
    let cache = TranscriptCache::new(world.files.clone());
    let parses = AtomicUsize::new(0);
    let read = async |index: usize| {
        let id = format!("c{index}");
        let path = Conversations::path(&id);
        let parse = || async {
            parses.fetch_add(1, Ordering::SeqCst);
            Ok(ParsedTranscript {
                source_path: Some(path),
                ..ParsedTranscript::default()
            })
        };
        let read = cache.get("whole_agent", &id, parse).await;
        read.expect("a conversation").entries
    };
    for index in 0..64 {
        world.files.put(&format!("c{index}"), "a line");
        read(index).await;
    }
    let first = read(0).await;
    assert!(Arc::ptr_eq(&first, &read(0).await));
    assert_eq!(parses.load(Ordering::SeqCst), 64);
    // One more takes the place of the one that was read longest ago, which is no longer the first.
    world.files.put("c64", "a line");
    read(64).await;
    read(0).await;
    assert_eq!(parses.load(Ordering::SeqCst), 65);
    read(1).await;
    assert_eq!(parses.load(Ordering::SeqCst), 66);
    // The same size at another time is another file.
    world.files.changed_ns.fetch_add(1, Ordering::SeqCst);
    read(1).await;
    assert_eq!(parses.load(Ordering::SeqCst), 67);
    // A file that is gone is not kept, and one that is another size is read again.
    world.files.remove("c64");
    read(64).await;
    read(64).await;
    world.files.add("c0", "another line");
    read(0).await;
    assert_eq!(parses.load(Ordering::SeqCst), 70);
    // What fails leaves the conversation as it was kept.
    world.files.add("c0", "a third line");
    let broken = async || Err(Caught::named("Error", "no such format"));
    assert!(cache.get("whole_agent", "c0", broken).await.is_err());
    let kept = cache
        .signature_of("whole_agent", "c0")
        .expect("the read before");
    assert_eq!(kept.size, "a lineanother line".len() as u64);
    assert_eq!(cache.signature_of("whole_agent", "c64"), None);
}

#[test]
fn a_long_text_is_cut() {
    for case in cases("transcript-clamp") {
        case.assert_returns(&clamp_span(&case.argument::<String>(0)));
    }
}

const ONE_TASK: &str = "INSERT INTO tasks (id, display_id, title, swimlane_id, position, created_at, updated_at) \
     VALUES ('t1', 1, 'T', 'lane', 0, 't', 't')";

/// A session of the task, with its conversation.
fn session(id: &str, agent: &str, conversation: &str, started_at: &str) -> String {
    format!(
        "INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, status, started_at) \
         VALUES ('{id}', 't1', '{agent}_agent', '{conversation}', 'agent', '/work', 'suspended', '{started_at}')"
    )
}

/// The questions about a task with these sessions.
fn questions_about(world: &Arc<World>, window: Option<u64>, sessions: &[String]) -> Questions {
    let questions = Questions::new(world, window, None);
    let database = held(&questions.project.database.0);
    database.execute_batch(ONE_TASK).expect("a task");
    for session in sessions {
        database.execute_batch(session).expect("a session");
    }
    drop(database);
    questions
}

/// What the agents were asked under this name.
fn asked_of(world: &World, name: &str) -> Vec<Value> {
    let asked = held(&world.asked);
    asked
        .iter()
        .filter(|asked| asked[0] == name)
        .cloned()
        .collect()
}

async fn timeline_of(questions: &Questions) -> Value {
    let timeline = questions
        .transcripts
        .read_history_timeline(&questions.project, "s1")
        .await;
    json!(timeline.expect("a timeline"))
}

async fn locate(questions: &Questions, turn_uuid: &str, turn_ts: Option<f64>) -> Value {
    let request = LocateRequest {
        session_id: "s1".to_owned(),
        turn_uuid: turn_uuid.to_owned(),
        turn_ts: turn_ts.map(Number::new),
        chunk_id: None,
    };
    let located = questions
        .transcripts
        .locate_history_turn(&questions.project, &request)
        .await;
    json!(located.expect("an answer"))
}

#[tokio::test]
async fn a_conversation_with_no_place_in_a_file_has_no_timeline() {
    let world = World::new(NOW_MS);
    let questions = questions_about(&world, None, &[session("s1", "unplaced", "c1", "1")]);
    world.files.put("c1", &turns(0, 3, 1, 8));

    let timeline = timeline_of(&questions).await;

    assert_eq!(timeline["reason"], "file_missing", "{timeline}");
    assert_eq!(asked_of(&world, "page"), Vec::<Value>::new());
}

#[tokio::test]
async fn a_timeline_looks_at_every_place_although_none_can_be_read() {
    let world = World::new(NOW_MS);
    let questions = questions_about(&world, None, &[session("s1", "whole", "c1", "1")]);
    world.files.put("c1", &turns(0, 3, 1, 8));
    world.fails_probes.store(true, Ordering::SeqCst);

    let timeline = timeline_of(&questions).await;

    assert_eq!(timeline["status"], "ok", "{timeline}");
    // What the viewer shows already says when it is from.
    assert_eq!(
        timeline["samples"],
        json!([{ "position": 0, "ts": EPOCH_MS }])
    );
    assert_eq!(asked_of(&world, "page").len(), 64);
}

#[tokio::test]
async fn a_turn_whose_part_of_the_file_cannot_be_read_is_not_found() {
    let world = World::new(NOW_MS);
    let sessions = [session("s1", "whole", "c1", "1")];
    let questions = questions_about(&world, Some(2000), &sessions);
    world.files.put("c1", &turns(0, 60, 1, 8));
    world.fails_pages.store(true, Ordering::SeqCst);

    // Two minutes after the first turn.
    let located = locate(&questions, "user-2", Some(1_790_769_720_000.0)).await;

    assert_eq!(located["status"], "not_found", "{located}");
    let pages = asked_of(&world, "page");
    // The one around the turn's time, then the first one back from the end.
    let whole = pages.iter().filter(|asked| asked[6] == false).count();
    assert_eq!(whole, 2, "{pages:?}");
}

#[tokio::test]
async fn a_search_whose_time_is_up_asks_no_further_conversation() {
    let world = World::new(NOW_MS);
    let sessions = [
        session("s1", "whole", "c1", "2"),
        session("s2", "whole", "c2", "1"),
    ];
    let questions = questions_about(&world, None, &sessions);
    world.files.put("c1", &turns(0, 2, 1, 8));
    world.files.put("c2", &turns(2, 2, 1, 8));
    world.tick_ms.store(10_000, Ordering::SeqCst);

    let located = locate(&questions, "user-9", None).await;

    assert_eq!(located["status"], "not_found", "{located}");
    let asked = held(&world.asked);
    assert!(asked.iter().any(|asked| asked[1] == "c1"), "{asked:?}");
    assert!(asked.iter().all(|asked| asked[1] != "c2"), "{asked:?}");
}

fn facts_of_c1() -> ReadFacts {
    ReadFacts {
        session_type: "whole_agent".to_owned(),
        agent_session_id: "c1".to_owned(),
        cwd: "/work".to_owned(),
        cli_target: None,
        transcript_path: None,
    }
}

fn from_the_start() -> TranscriptAnchor {
    TranscriptAnchor {
        agent_session_id: "c1".to_owned(),
        byte_offset: 0,
        opens_conversation: false,
    }
}

#[tokio::test]
async fn a_reply_is_not_looked_for_in_a_file_that_is_not_there() {
    let world = World::new(NOW_MS);
    let questions = Questions::new(&world, None, None);
    let adapter = questions.registry.get_or_throw("whole").expect("an agent");
    let since = from_the_start();

    let reply = questions
        .turns
        .read_final_reply(&**adapter, &facts_of_c1(), Some(&since))
        .await;

    assert!(reply.expect("an answer").is_none());
    assert_eq!(asked_of(&world, "window"), Vec::<Value>::new());
}

/// The messages of a turn decide whether the owner said yes, so a part that was never reached says nothing.
#[tokio::test]
async fn a_file_that_cannot_be_read_on_past_a_line_tells_nothing_about_the_turn() {
    let world = World::new(NOW_MS);
    let questions = Questions::new(&world, None, None);
    let adapter = questions.registry.get_or_throw("whole").expect("an agent");
    let long = "x".repeat(300_000);
    world.files.put("c1", &format!("\n{long}\n"));
    let since = from_the_start();

    let said = questions
        .turns
        .read_turn_user_messages(&**adapter, &facts_of_c1(), Some(&since))
        .await;

    assert!(said.expect("an answer").is_none());
    assert_eq!(asked_of(&world, "window").len(), 1);
}

#[test]
fn a_database_without_workflows_knows_no_conversation_of_one() {
    let world = World::new(NOW_MS);
    let questions = Questions::new(&world, None, None);
    held(&questions.project.database.0)
        .execute_batch("DROP TABLE workflows")
        .expect("a statement");

    let found = questions
        .transcripts
        .find_record(questions.project.database(), "nope");

    assert!(found.expect("no error").is_none());
}

#[tokio::test]
async fn a_session_that_is_deleted_while_its_task_is_read_is_left_out() {
    let world = World::new(NOW_MS);
    let questions = questions_about(&world, None, &[session("s1", "whole", "c1", "1")]);
    // The third question to the database is the list of the task's sessions.
    *held(&questions.project.database.1) = Some((3, "DELETE FROM sessions"));

    let task = questions
        .transcripts
        .resolve_task(&questions.project, "nope", Some("t1"))
        .await;

    assert!(task.expect("no error").is_none());
    assert!(
        held(&questions.project.database.1).is_none(),
        "nothing was deleted"
    );
}
