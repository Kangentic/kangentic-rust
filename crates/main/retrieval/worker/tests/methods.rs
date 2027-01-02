//! Everything the worker answers, asked step by step beside the original, with what it asked the agents and git
//! meanwhile, and what it told the app.

use crate::common;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use common::agents::{Files as AgentFiles, World, happened, on_asked};
use common::{Projects, RecordedStamps, Shared, Timeline, query};
use futures_util::FutureExt;
use futures_util::future::join_all;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_activity_tracking::EventLogs;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_agent_core::transcripts::PhoneTranscript;
use kangentic_config::outside::Later;
use kangentic_config::platform::{AppNapCheckOutcome, AppNapCheckResult};
use kangentic_port_fixtures::load;
use kangentic_retrieval_embedder::branch::DefaultBranch;
use kangentic_retrieval_embedder::commit::{CommitEntry, parse_commit_log};
use kangentic_retrieval_index::branch_git::{BranchGitError, BranchHead, TreeEntry};
use kangentic_retrieval_index::store::connection::ProjectDatabases;
use kangentic_retrieval_index::store::vec::{mark_vec_capable, vec_layout};
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_retrieval_index::worker::worker_messages::EventMessage;
use kangentic_retrieval_worker::error::{WorkerDatabases, WorkerError};
use kangentic_retrieval_worker::worker::checkpoints::CheckpointRow;
use kangentic_retrieval_worker::worker::methods::{Worker, WorkerHost, WorkerTools};
use kangentic_retrieval_worker::worker::phones::{PhoneSync, PhoneTranscripts};
use kangentic_shared_types::Number;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::task::{LocalSet, spawn_local};

/// 2026-12-24T09:08:07.654Z
const NOW_MS: f64 = 1_798_103_287_654.0;
/// What a timed piece of work takes, as in the recording.
const WORK_MS: f64 = 7.0;
/// The recorder gives every file this time.
const FILE_MS: u64 = 1_767_225_600_000;
/// The same for a read of a whole conversation: a day after `NOW_MS`. The tools read a file at rest once, and the original
/// reads it for each call.
const WRITTEN_MS: u64 = 1_798_189_687_654;

const VECTORS: &str = "CREATE TABLE IF NOT EXISTS memory_vec_conversation (rowid INTEGER PRIMARY KEY, embedding BLOB)";

#[derive(Clone, Deserialize)]
struct Head {
    #[serde(rename = "ref")]
    reference: String,
    sha: String,
}

#[derive(Clone, Deserialize)]
struct BranchFile {
    path: String,
    blob: String,
    size: u64,
    text: String,
}

/// A default branch by hand (`stand-ins/main/retrieval/branch-git.ts`).
#[derive(Clone, Default, Deserialize)]
struct Branch {
    head: Option<Head>,
    log: String,
    files: Vec<BranchFile>,
}

struct ScriptedBranch {
    world: World,
    branch: Mutex<Branch>,
}

impl ScriptedBranch {
    fn ask(&self, question: Value) -> Branch {
        self.world.ask(question);
        self.branch.lock().unwrap().clone()
    }
}

impl DefaultBranch for ScriptedBranch {
    async fn read_head(&self, path: &str, base: &str) -> Option<BranchHead> {
        let head = self.ask(json!(["head", path, base])).head;
        head.map(|Head { reference, sha }| BranchHead { reference, sha })
    }

    async fn read_log(
        &self,
        path: &str,
        _head: &str,
        _since: Option<&str>,
        _max_count: usize,
    ) -> Result<Vec<CommitEntry>, BranchGitError> {
        Ok(parse_commit_log(&self.ask(json!(["log", path])).log))
    }

    async fn is_ancestor(&self, path: &str, _commit: &str, _head: &str) -> bool {
        self.ask(json!(["merge-base", path]));
        true
    }

    async fn list_tree(&self, path: &str, commit: &str) -> Result<Vec<TreeEntry>, BranchGitError> {
        let files = self.ask(json!(["tree", path, commit])).files.into_iter();
        let entry = |BranchFile {
                         path, blob, size, ..
                     }| TreeEntry { path, blob, size };
        Ok(files.map(entry).collect())
    }

    async fn read_blobs(
        &self,
        path: &str,
        blobs: &[String],
    ) -> Result<IndexMap<String, Vec<u8>>, BranchGitError> {
        let files = self
            .ask(json!(["blobs", path, blobs.len()]))
            .files
            .into_iter();
        let wanted = files.filter(|file| blobs.contains(&file.blob));
        Ok(wanted
            .map(|file| (file.blob, file.text.into_bytes()))
            .collect())
    }
}

/// The process around the methods.
struct Host {
    projects: Projects,
    closed: Mutex<HashSet<String>>,
    copies: Mutex<HashMap<String, Option<CheckpointRow>>>,
    vec_error: Mutex<Option<String>>,
    branch: ScriptedBranch,
}

impl ProjectDatabases for Host {
    type Database = Shared;

    fn open(&self, project_id: &str) -> Option<Shared> {
        self.projects.open(project_id)
    }
}

impl WorkerDatabases for Host {
    fn open_or_fail(&self, project_id: &str) -> Result<Shared, WorkerError> {
        self.projects.open_or_fail(project_id)
    }
}

impl WorkerHost for Host {
    type Branch = ScriptedBranch;

    fn branch(&self) -> &ScriptedBranch {
        &self.branch
    }

    fn is_closed(&self, project_id: &str) -> bool {
        self.closed.lock().unwrap().contains(project_id)
    }

    async fn close(&self, project_id: &str) {
        self.closed.lock().unwrap().insert(project_id.to_owned());
        self.projects.close(project_id);
    }

    async fn checkpoint(&self, project_id: &str) -> Result<Option<CheckpointRow>, WorkerError> {
        let copied = self.copies.lock().unwrap().get(project_id).copied();
        copied.ok_or_else(|| WorkerError::ProjectClosed(project_id.to_owned()))
    }

    fn vec_load_error(&self) -> Option<String> {
        self.vec_error.lock().unwrap().clone()
    }

    fn tell(&self, event: EventMessage) {
        self.branch
            .world
            .ask(json!([event.event, event.project_id, event.progress]));
    }

    fn app_nap_self_check(&self) -> AppNapCheckResult {
        AppNapCheckResult {
            outcome: AppNapCheckOutcome::Passed,
            error_name: None,
        }
    }
}

/// The files of the agents, for a read of a whole conversation. A read waits while a step holds the lock.
struct WholeFiles(AgentFiles, Arc<Mutex<()>>);

macro_rules! never {
    ($($name:ident($($argument:ty),*) -> $answer:ty;)+) => {
        $(fn $name(&self, $(_: $argument),*) -> $answer {
            unreachable!("a conversation is only read")
        })+
    };
}

impl Files for WholeFiles {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        drop(self.1.lock().unwrap());
        Ok(FileStat {
            kind: EntryKind::File,
            size: self.0.bytes(path)?.len() as u64,
            modified_ns: i128::from(WRITTEN_MS) * 1_000_000,
            inode: 1,
            owner: None,
            mode: None,
        })
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.0.bytes(path)
    }

    never! {
        link_stat(&str) -> io::Result<FileStat>;
        real_path(&str) -> io::Result<String>;
        identity(&str) -> io::Result<FileIdentity>;
        is_executable(&str) -> bool;
        read_start(&str, usize) -> io::Result<Vec<u8>>;
        names_in(&str) -> io::Result<Vec<String>>;
        write(&str, &[u8]) -> io::Result<()>;
        copy(&str, &str) -> io::Result<()>;
        rename(&str, &str) -> io::Result<()>;
        remove_file(&str) -> io::Result<()>;
        remove_directory(&str) -> io::Result<()>;
        remove_tree(&str) -> io::Result<()>;
        create_directories(&str) -> io::Result<()>;
        create_private_directory(&str) -> io::Result<()>;
        make_private(&str) -> io::Result<()>;
        create_temp_directory(&str) -> io::Result<String>;
    }
}

/// Names what it was asked with, as `stand-ins/main/mobile-bridge/handlers/transcript-sync.ts` does.
struct Phones;

#[derive(Default)]
struct Phone {
    seen: Vec<u64>,
}

impl PhoneTranscripts for Phones {
    fn window(
        &self,
        conversation: &PhoneTranscript,
        before_index: Option<Number>,
        limit: Option<Number>,
    ) -> Value {
        json!({
            "revision": conversation.revision,
            "totalEntries": conversation.entries.len(),
            "before": before_index,
            "limit": limit,
        })
    }

    fn new_sync(&self) -> Box<dyn PhoneSync> {
        Box::new(Phone::default())
    }
}

impl PhoneSync for Phone {
    fn seed(&mut self, conversation: &PhoneTranscript) {
        self.seen.push(conversation.revision);
    }

    fn diff(&mut self, conversation: &PhoneTranscript) -> Vec<Value> {
        self.seen.push(conversation.revision);
        let entries = conversation.entries.len();
        vec![json!({ "mode": "delta", "seen": self.seen, "totalEntries": entries })]
    }
}

/// No recording here counts tool calls again.
struct NoLogs;

impl EventLogs for NoLogs {
    fn check(&self, _file: &std::path::Path) -> io::Result<()> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn read_records(
        &self,
        _file: &std::path::Path,
        _on_record: &mut dyn FnMut(&Map<String, Value>),
    ) -> bool {
        false
    }
}

/// The clock of the recording, which knows when a turn of the event loop is taken.
struct Turns(Timeline);

impl WorkClock for Turns {
    fn now(&self) -> f64 {
        self.0.now()
    }

    fn sleep(&self, ms: f64) -> Later<()> {
        self.0.sleep(ms.round())
    }

    fn yield_turn(&self) -> Later<()> {
        happened("turn");
        self.0.yield_turn()
    }
}

/// How long something took is nobody's to compare.
fn without_times(mut answer: Value) -> Value {
    match &mut answer {
        Value::Object(members) => {
            for (name, value) in members.iter_mut() {
                *value = if name == "elapsedMs" || name == "ms" {
                    json!(0)
                } else {
                    without_times(value.take())
                };
            }
        }
        Value::Array(values) => {
            for value in values {
                *value = without_times(value.take());
            }
        }
        _ => {}
    }
    answer
}

/// The members by their names. JavaScript puts names that are whole numbers first, in the order of the numbers.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let mut members: Vec<(String, Value)> = members.into_iter().collect();
            members.sort_by_cached_key(|(name, _)| {
                let number = name.parse::<u32>().ok();
                (number.is_none(), number, name.clone())
            });
            let members = members
                .into_iter()
                .map(|(name, value)| (name, sorted(value)));
            Value::Object(members.collect())
        }
        Value::Array(values) => values.into_iter().map(sorted).collect(),
        other => other,
    }
}

/// The app parses what it is sent, a conversation as text of its own. The order of the members is nobody's to compare:
/// the original puts the name of the agent last in an entry.
fn parsed(answer: Value) -> Value {
    match answer.as_str().filter(|text| text.starts_with('{')) {
        Some(text) => json!({ "text": sorted(serde_json::from_str(text).unwrap()) }),
        None => sorted(answer),
    }
}

fn told(answer: Result<Value, WorkerError>) -> Value {
    match answer {
        Ok(answer) => parsed(without_times(answer)),
        Err(error) => {
            let message = error.to_string();
            let failed = if message.starts_with("Unknown") {
                json!(message)
            } else {
                json!(true)
            };
            json!({ "failed": failed })
        }
    }
}

struct Hook {
    left: u64,
    asked: String,
    step: Vec<Value>,
}

struct Asking {
    host: Arc<Host>,
    world: World,
    worker: Rc<Worker<Host>>,
    timeline: Timeline,
    labels: Arc<Mutex<Vec<&'static str>>>,
    reads: Arc<Mutex<()>>,
    hook: RefCell<Option<Hook>>,
}

impl Asking {
    fn new() -> Rc<Self> {
        let (world, timeline) = (World::default(), Timeline::default());
        let labels: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let reads = Arc::<Mutex<()>>::default();
        let projects = Projects::new(&["p".to_owned(), "q".to_owned()]);
        for project_id in ["p", "q"] {
            let database = projects.of(project_id);
            database.on(|connection| {
                connection
                    .execute_batch("PRAGMA foreign_keys = OFF")
                    .unwrap()
            });
        }
        let host = Arc::new(Host {
            projects,
            closed: Mutex::default(),
            copies: Mutex::default(),
            vec_error: Mutex::default(),
            branch: ScriptedBranch {
                world: world.clone(),
                branch: Mutex::default(),
            },
        });
        let (epoch, worked, noted) = (timeline.clone(), timeline.clone(), Arc::clone(&labels));
        let tools = WorkerTools {
            clock: Arc::new(Turns(timeline.clone())),
            epoch_ms: Arc::new(move || NOW_MS + epoch.now()),
            timer: Arc::new(move |label, _| {
                noted.lock().unwrap().push(label);
                worked.advance(WORK_MS);
            }),
            stamps: Arc::new(RecordedStamps),
            zone: TimeZone::UTC,
            agents: world.agents(),
            files: Arc::new(WholeFiles(world.files.clone(), Arc::clone(&reads))),
            archive_files: Arc::new(world.files.clone()),
            phones: Arc::new(Phones),
            platform: Platform::Windows,
            event_logs: Arc::new(NoLogs),
            is_development: false,
        };
        let asking = Rc::new(Self {
            worker: Rc::new(Worker::new(Arc::clone(&host), tools)),
            host,
            world,
            timeline,
            labels,
            reads,
            hook: RefCell::default(),
        });
        let hooked = Rc::downgrade(&asking);
        on_asked(move |what| {
            if let Some(asking) = hooked.upgrade() {
                asking.happened(what);
            }
        });
        asking
    }

    /// Another step, at the time it was put off to.
    fn happened(&self, what: &str) {
        let due = self.hook.borrow_mut().take_if(|hook| {
            if hook.asked == what {
                hook.left -= 1;
            }
            hook.left == 0
        });
        if let Some(hook) = due {
            self.now(&hook.step);
        }
    }

    /// What a step does at once.
    fn now(&self, step: &[Value]) -> Value {
        let text = |index: usize| step[index].as_str().unwrap();
        let database = || self.host.projects.of(text(1));
        let mut timed = step.to_vec();
        timed.resize(3, Value::Null);
        timed.push(json!(FILE_MS));
        if self.world.files.step(&timed) {
            return Value::Null;
        }
        match text(0) {
            "sql" => database().on(|connection| connection.execute_batch(text(2)).unwrap()),
            "query" => return database().on(|connection| query(connection, text(2)).unwrap()),
            "ask" => {
                let (worker, method, params) =
                    (Rc::clone(&self.worker), text(1).to_owned(), step[2].clone());
                let mut asked = Box::pin(async move { worker.handle(&method, params).await });
                if (&mut asked).now_or_never().is_none() {
                    spawn_local(asked);
                }
            }
            "vectors" => database().on(|connection| {
                mark_vec_capable(connection);
                connection.execute_batch(VECTORS).unwrap();
            }),
            "olderVectors" => database().on(|connection| {
                mark_vec_capable(connection);
                connection.execute_batch(text(2)).unwrap();
                let _ = vec_layout(connection);
                connection.execute_batch(VECTORS).unwrap();
            }),
            "branch" => {
                let branch: Option<Branch> = serde_json::from_value(step[1].clone()).unwrap();
                *self.host.branch.branch.lock().unwrap() = branch.unwrap_or_default();
            }
            "vecError" => *self.host.vec_error.lock().unwrap() = Some(text(1).to_owned()),
            "copies" => {
                let count = |name: &str| step[2][name].as_i64().unwrap();
                let row = (!step[2].is_null()).then(|| CheckpointRow {
                    busy: count("busy"),
                    log: count("log"),
                    checkpointed: count("checkpointed"),
                });
                self.host
                    .copies
                    .lock()
                    .unwrap()
                    .insert(text(1).to_owned(), row);
            }
            "at" => {
                *self.hook.borrow_mut() = Some(Hook {
                    left: step[1].as_u64().unwrap(),
                    asked: text(2).to_owned(),
                    step: step[3].as_array().unwrap().clone(),
                });
            }
            other => unreachable!("no step {other}"),
        }
        Value::Null
    }

    async fn step(&self, step: &[Value]) -> Value {
        let asked = || (step[1].as_str().unwrap().to_owned(), step[2].clone());
        match step[0].as_str().unwrap() {
            "call" => {
                let (method, params) = asked();
                told(self.worker.handle(&method, params).await)
            }
            // One that rests in between.
            "wait" => {
                let ((method, params), worker) = (asked(), Rc::clone(&self.worker));
                let answer: Rc<RefCell<Option<Value>>> = Rc::default();
                let answered = Rc::clone(&answer);
                spawn_local(async move {
                    let made = told(worker.handle(&method, params).await);
                    answered.replace(Some(made));
                });
                self.timeline.run(|| answer.borrow().is_some()).await;
                answer.take().unwrap()
            }
            // Several at once, each with its own answer.
            "together" => {
                let asks: Vec<(String, Value)> = serde_json::from_value(step[1].clone()).unwrap();
                let answers = asks.iter().map(|(method, params)| async {
                    told(self.worker.handle(method, params.clone()).await)
                });
                let mut answers = Box::pin(join_all(answers));
                // In the original no read ends before all of them have begun. Here one could on a busy computer, because
                // its thread runs beside this one.
                let held = self.reads.lock().unwrap();
                let at_once = (&mut answers).now_or_never();
                drop(held);
                match at_once {
                    Some(answers) => json!(answers),
                    None => json!(answers.await),
                }
            }
            "settle" => {
                self.timeline.run(|| false).await;
                Value::Null
            }
            "advance" => {
                self.timeline.advance(step[1].as_f64().unwrap());
                Value::Null
            }
            "labels" => json!(std::mem::take(&mut *self.labels.lock().unwrap())),
            _ => self.now(step),
        }
    }
}

async fn replay(fixture: &str) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let asking = Asking::new();
        let mut made = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let answer = asking.step(&step).await;
            // Whether a place may be read is the real check's to say there, which notes nothing.
            let mut asked = asking.world.take_asked();
            asked.retain(|question| question[0] != "place");
            made.push((answer, asked));
        }
        case.assert_returns(&made);
    }
}

/// No session of the index leads to it, so the project is not even opened. `gone` cannot be.
#[tokio::test]
async fn a_phone_reads_the_conversation_of_a_command_terminal_without_a_database() {
    let asking = Asking::new();
    let put = |id: &str, step: &str, texts: &[&str]| {
        let line = |text: &&str| {
            let entry = json!({ "kind": "user", "uuid": text, "ts": 1, "text": text });
            format!("{entry}\n")
        };
        let text: String = texts.iter().map(line).collect();
        asking.now(&[json!(step), json!(format!("/t/{id}.jsonl")), json!(text)]);
    };
    let ask = async |method: &str, conversation: Option<&str>, more: Value| {
        let mut params = json!({
            "projectId": "gone", "sessionId": "terminal", "syncId": "one", "remoteTargets": [],
            "commandTerminal": {
                "sessionType": "claude_agent", "agentSessionId": conversation, "cwd": "/w",
                "cliTarget": null, "transcriptPath": null,
            },
        });
        let more = more.as_object().unwrap().clone();
        params.as_object_mut().unwrap().extend(more);
        asking.worker.handle(method, params).await.unwrap()
    };
    let window = "transcript.window";
    let (seed, diff) = (json!({ "mode": "seed" }), json!({ "mode": "diff" }));
    let sync = "transcript.mobileSync";

    let empty = ask(window, None, json!({ "limit": 3 })).await;
    assert_eq!(
        (&empty["totalEntries"], &empty["limit"]),
        (&json!(0), &json!(3))
    );
    let seeded = ask(sync, None, seed).await;
    assert_eq!(seeded["payloads"], json!([]));

    put("talk", "file", &["First"]);
    let page = ask(window, Some("talk"), json!({})).await;
    assert_eq!(page["totalEntries"], 1);
    let first = ask(sync, Some("talk"), diff.clone()).await;
    // What was sent at the start is known, so this is a change and no new beginning.
    assert_eq!(first["payloads"][0]["mode"], "delta");
    assert_eq!(first["payloads"][0]["seen"], json!([0, page["revision"]]));
    put("talk", "append", &["Second"]);
    let second = ask(sync, Some("talk"), diff).await;
    assert_eq!(second["payloads"][0]["totalEntries"], 2);

    // Without it the session is looked for in the project.
    let params = json!({ "projectId": "gone", "sessionId": "terminal", "remoteTargets": [] });
    assert!(asking.worker.handle(window, params).await.is_err());
}

#[tokio::test]
async fn the_map_and_the_answers_made_from_it() {
    LocalSet::new().run_until(replay("methods-maps")).await;
}

#[tokio::test]
async fn the_vectors_and_the_summaries() {
    LocalSet::new().run_until(replay("methods-records")).await;
}

#[tokio::test]
async fn what_the_usage_page_reads() {
    LocalSet::new().run_until(replay("methods-usage")).await;
}

#[tokio::test]
async fn the_index_and_the_archive_of_conversations() {
    LocalSet::new().run_until(replay("methods-indexing")).await;
}

#[tokio::test]
async fn the_upkeep_and_its_jobs() {
    LocalSet::new().run_until(replay("methods-upkeep")).await;
}

#[tokio::test]
async fn the_reads_of_conversations() {
    LocalSet::new().run_until(replay("methods-reads")).await;
}
