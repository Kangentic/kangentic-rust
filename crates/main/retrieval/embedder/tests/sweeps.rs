//! The sweeps of the records and the commit search against recordings of the original: the same steps on a
//! database with the same tables, with the same answers of git.

use crate::common;

use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::{RecordedStamps, Shared, StillClock, no_timer, query};
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecCommand, ExecOutput};
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_database::SystemStamps;
use kangentic_port_fixtures::Case;
use kangentic_retrieval_embedder::branch::DefaultBranch;
use kangentic_retrieval_embedder::change::ChangeReader;
use kangentic_retrieval_embedder::code::{
    BRANCH_SIZE_TTL_MS, BranchCodeStatus, batches_by_size, branch_size_of, code_status,
};
use kangentic_retrieval_embedder::commit::{COMMIT_HITS, CommitEntry, search_commits};
use kangentic_retrieval_embedder::sweep::Sweeps;
use kangentic_retrieval_embedder::task::read_task_record_sources;
use kangentic_retrieval_index::branch_git::{BranchGit, BranchGitError, BranchHead, TreeEntry};
use kangentic_retrieval_index::retrieval_service::{
    BranchReading, BranchSize, CodeStatus, CodeStatusInput,
};
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef};
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn load(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}

#[derive(Clone, Default)]
struct Branch {
    head: Option<BranchHead>,
    commits: Vec<CommitEntry>,
    ancestors: Vec<String>,
    files: Vec<(TreeEntry, Option<String>)>,
    fails: Option<String>,
}

/// Answers as the script says, and notes what it was asked.
#[derive(Default)]
struct ScriptedGit {
    branch: Mutex<Branch>,
    calls: Mutex<Vec<Value>>,
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "ref")]
    reference: String,
    sha: String,
}

impl ScriptedGit {
    fn change(&self, change: &Value) {
        let mut branch = self.branch.lock().unwrap();
        for (name, value) in change.as_object().unwrap() {
            let value = value.clone();
            match name.as_str() {
                "head" => {
                    let head: Option<Head> = serde_json::from_value(value).unwrap();
                    branch.head = head.map(|Head { reference, sha }| BranchHead { reference, sha });
                }
                "commits" => branch.commits = serde_json::from_value(value).unwrap(),
                "ancestors" => branch.ancestors = serde_json::from_value(value).unwrap(),
                "fails" => branch.fails = serde_json::from_value(value).unwrap(),
                "files" => branch.files = value.as_array().unwrap().iter().map(file).collect(),
                _ => panic!("git has no {name}"),
            }
        }
    }

    fn note(&self, call: Value) -> Branch {
        self.calls.lock().unwrap().push(call);
        self.branch.lock().unwrap().clone()
    }
}

/// `[path, blob, content, size]`, the last two of which may be missing.
fn file(entry: &Value) -> (TreeEntry, Option<String>) {
    let text = |index: usize| entry[index].as_str().map(str::to_owned);
    let content = text(2);
    let entry = TreeEntry {
        path: text(0).unwrap(),
        blob: text(1).unwrap(),
        size: entry.get(3).map_or(
            content.as_ref().map_or(0, |content| content.len() as u64),
            |size| size.as_u64().unwrap(),
        ),
    };
    (entry, content)
}

fn failed(branch: &Branch, what: &str) -> Result<(), BranchGitError> {
    if branch.fails.as_deref() == Some(what) {
        return Err(BranchGitError::CatFile { code: Some(128) });
    }
    Ok(())
}

impl DefaultBranch for ScriptedGit {
    async fn read_head(&self, path: &str, base: &str) -> Option<BranchHead> {
        self.note(json!(["head", path, base])).head
    }

    async fn read_log(
        &self,
        path: &str,
        head: &str,
        since: Option<&str>,
        max: usize,
    ) -> Result<Vec<CommitEntry>, BranchGitError> {
        let branch = self.note(json!(["log", path, head, since, max]));
        failed(&branch, "log")?;
        let is_last = |commit: &CommitEntry| Some(commit.sha.as_str()) == since;
        let stop = branch.commits.iter().position(is_last);
        let count = stop.unwrap_or(branch.commits.len());
        Ok(branch.commits.into_iter().take(count).collect())
    }

    async fn is_ancestor(&self, path: &str, commit: &str, head: &str) -> bool {
        let branch = self.note(json!(["ancestor", path, commit, head]));
        branch.ancestors.iter().any(|ancestor| ancestor == commit)
    }

    async fn list_tree(&self, path: &str, commit: &str) -> Result<Vec<TreeEntry>, BranchGitError> {
        let branch = self.note(json!(["tree", path, commit]));
        failed(&branch, "tree")?;
        Ok(branch.files.into_iter().map(|(entry, _)| entry).collect())
    }

    async fn read_blobs(
        &self,
        path: &str,
        blobs: &[String],
    ) -> Result<IndexMap<String, Vec<u8>>, BranchGitError> {
        let branch = self.note(json!(["blobs", path, blobs]));
        failed(&branch, "blobs")?;
        let files = branch
            .files
            .into_iter()
            .filter(|(entry, _)| blobs.contains(&entry.blob));
        Ok(files
            .filter_map(|(entry, content)| Some((entry.blob, content?.into_bytes())))
            .collect())
    }
}

fn sweeps(database: &Shared) -> Sweeps<Shared> {
    Sweeps {
        projects: database.clone(),
        stamps: Arc::new(RecordedStamps),
        clock: Arc::new(StillClock::default()),
        timer: no_timer(),
        zone: TimeZone::UTC,
    }
}

fn reader() -> ChangeReader {
    ChangeReader {
        tools_for: Arc::new(|session_type| {
            let tool = |tool: &str| FileChangeTool {
                tool: tool.to_owned(),
                path_field: "file_path".to_owned(),
            };
            if session_type == "claude_agent" {
                vec![tool("Edit"), tool("Write")]
            } else {
                Vec::new()
            }
        }),
        platform: Platform::Windows,
    }
}

fn recorded(answer: Result<impl Serialize, IndexError>) -> Value {
    match answer {
        Ok(answer) => serde_json::to_value(answer).unwrap(),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

/// The steps of one recording.
struct Run {
    database: Shared,
    sweeps: Sweeps<Shared>,
    git: ScriptedGit,
}

impl Run {
    fn new() -> Self {
        let database = Shared::project();
        // The recordings had better-sqlite3's own setting for a database in memory.
        database.on(|connection| {
            connection
                .pragma_update(None, "foreign_keys", false)
                .unwrap()
        });
        Self {
            sweeps: sweeps(&database),
            database,
            git: ScriptedGit::default(),
        }
    }

    async fn step(&self, step: &[Value]) -> Value {
        let name = step[0].as_str().unwrap();
        let text = |index: usize| step.get(index).and_then(Value::as_str);
        let first = text(1).unwrap_or_default();
        // It says to go on this many times, and then to stop.
        let going = |index: usize| {
            let times = step
                .get(index)
                .and_then(Value::as_u64)
                .map_or(usize::MAX, |times| usize::try_from(times).unwrap());
            let asked = AtomicUsize::new(0);
            move || asked.fetch_add(1, Ordering::Relaxed) < times
        };
        self.git.calls.lock().unwrap().clear();
        let answer = match name {
            "sql" => {
                self.database
                    .on(|connection| connection.execute_batch(first).unwrap());
                Value::Null
            }
            "query" => self
                .database
                .on(|connection| query(connection, first).unwrap()),
            "git" => {
                self.git.change(&step[1]);
                Value::Null
            }
            "sources" => {
                let sources = self.database.on(read_task_record_sources);
                recorded(sources.map(|sources| sources.iter().map(source).collect::<Vec<_>>()))
            }
            "tasks" => recorded(self.sweeps.sweep_task_records(first, going(2)).await),
            "changes" => {
                let reader = reader();
                let changes = self
                    .sweeps
                    .sweep_change_records(first, text(2), &reader, going(3));
                recorded(Ok(changes.await))
            }
            "commits" => {
                let full = step[3].as_bool().unwrap();
                let commits = self.sweeps.sweep_commit_records(
                    &self.git,
                    first,
                    text(2),
                    "main",
                    full,
                    going(4),
                );
                recorded(commits.await)
            }
            "code" => {
                let full = step[3].as_bool().unwrap();
                let code = self.sweeps.sweep_code_records(
                    &self.git,
                    first,
                    text(2),
                    "main",
                    full,
                    going(4),
                );
                recorded(code.await)
            }
            "purge" => json!(self.sweeps.purge_code_records(first, going(2)).await),
            "search" => {
                let limit = usize::try_from(step[3].as_u64().unwrap()).unwrap();
                recorded(
                    self.database
                        .on(|connection| search_commits(connection, first, text(2), limit)),
                )
            }
            _ => panic!("no step {name}"),
        };
        if name == "commits" || name == "code" {
            let calls = self.git.calls.lock().unwrap().clone();
            return json!({ "answer": answer, "calls": calls });
        }
        answer
    }
}

/// A record of the board as the original has it. An item of the backlog has no summary at all there.
fn source(record: &kangentic_retrieval_embedder::task::TaskRecordSource) -> Value {
    let mut source = json!({
        "docId": record.doc_id, "taskId": record.task_id, "title": record.title, "description": record.description,
        "labels": record.labels, "createdAt": record.created_at, "updatedAt": record.updated_at,
    });
    if record.task_id.is_some() {
        source["summary"] = json!(record.summary);
        source["summaryAt"] = json!(record.summary_at);
    }
    source
}

async fn does_what_the_original_does(recording: &str) {
    for case in load(recording) {
        let run = Run::new();
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            answers.push(run.step(&step).await);
        }
        case.assert_returns(&answers);
    }
}

#[tokio::test]
async fn keeps_the_tasks_in_step_with_the_board() {
    does_what_the_original_does("sweep-tasks").await;
}

#[tokio::test]
async fn keeps_the_changed_files_in_step_with_the_conversations() {
    does_what_the_original_does("sweep-changes").await;
}

#[tokio::test]
async fn keeps_the_commits_in_step_with_the_branch() {
    does_what_the_original_does("sweep-commits").await;
}

#[tokio::test]
async fn keeps_the_code_in_step_with_the_branch() {
    does_what_the_original_does("sweep-code").await;
}

#[tokio::test]
async fn finds_commits_and_their_tasks() {
    assert_eq!(COMMIT_HITS, 10);
    does_what_the_original_does("search-commits").await;
}

fn entry(value: &Value) -> TreeEntry {
    TreeEntry {
        path: value["path"].as_str().unwrap().to_owned(),
        blob: value["blob"].as_str().unwrap().to_owned(),
        size: value["size"].as_u64().unwrap(),
    }
}

#[test]
fn reads_the_files_in_batches() {
    for case in load("batches") {
        let sizes = case.argument::<Vec<u64>>(0);
        let entries = (0..)
            .zip(sizes)
            .map(|(index, size): (usize, u64)| TreeEntry {
                path: index.to_string(),
                blob: String::new(),
                size,
            });
        let batches = batches_by_size(entries.collect(), case.argument(1));
        let batches = batches.iter().map(|batch| {
            let files = batch.iter().map(|entry| json!([entry.path, entry.size]));
            files.collect::<Vec<_>>()
        });
        case.assert_returns(&batches.collect::<Vec<_>>());
    }
}

fn size(size: &BranchSize) -> Value {
    json!({ "branch": size.branch, "files": size.files, "passages": size.passages })
}

#[test]
fn estimates_a_branch_by_its_bytes() {
    for case in load("branch-size") {
        let entries = case.argument::<Vec<Value>>(1).iter().map(entry).collect();
        case.assert_returns(&size(&branch_size_of(&case.argument::<String>(0), entries)));
    }
}

#[test]
fn says_how_far_the_code_is() {
    let number = |value: &Value| Number::new(value.as_f64().unwrap());
    for case in load("code-status") {
        let input = case.argument::<Value>(0);
        let branch_size = match input.get("branchSize") {
            None => BranchReading::Unread,
            Some(Value::Null) => BranchReading::NoCommit,
            Some(size) => BranchReading::Size(BranchSize {
                branch: size["branch"].as_str().unwrap().to_owned(),
                files: number(&size["files"]),
                passages: number(&size["passages"]),
            }),
        };
        let progress = &input["progress"];
        case.assert_returns(&code_status(&CodeStatusInput {
            on: input["on"].as_bool().unwrap(),
            documents: number(&progress["documents"]),
            chunks: number(&progress["chunks"]),
            embedded: number(&progress["embedded"]),
            branch_size,
            chunks_per_minute: input["chunksPerMinute"].as_f64().map(Number::new),
        }));
    }
}

#[derive(Default)]
struct HandClock(AtomicI64);

impl Clock for HandClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

// The cases of `createBranchSizes` in the original's `code-corpus.test.ts`.
#[tokio::test]
async fn answers_with_the_last_size_and_reads_an_old_one_again() {
    let (git, clock) = (
        Arc::new(ScriptedGit::default()),
        Arc::new(HandClock::default()),
    );
    let status = BranchCodeStatus::new(
        Arc::clone(&git),
        clock.clone(),
        tokio::runtime::Handle::current(),
    );
    let ask = || status.branch_size("p", "/mock/repo", "main");
    let reads = || git.calls.lock().unwrap().len();
    git.change(
        &json!({ "head": { "ref": "origin/main", "sha": "s" }, "files": [["src/a.ts", "b", "x", 12_920]] }),
    );
    let read = BranchReading::Size(BranchSize {
        branch: "origin/main".to_owned(),
        files: Number::from(1_u8),
        passages: Number::from(10_u8),
    });

    // Nobody waits, and two who ask at once read once.
    assert_eq!(
        (ask(), ask()),
        (BranchReading::Unread, BranchReading::Unread)
    );
    settle().await;
    assert_eq!((ask(), reads()), (read.clone(), 2));

    git.change(&json!({ "head": null }));
    clock.0.store(BRANCH_SIZE_TTL_MS - 1, Ordering::Relaxed);
    assert_eq!(ask(), read);
    settle().await;
    assert_eq!(reads(), 2);
    clock.0.store(BRANCH_SIZE_TTL_MS, Ordering::Relaxed);
    assert_eq!(ask(), read);
    settle().await;
    assert_eq!(ask(), BranchReading::NoCommit);

    // A failure of git reads as a branch without a commit.
    git.change(&json!({ "head": { "ref": "origin/main", "sha": "s" }, "fails": "tree" }));
    assert_eq!(
        status.branch_size("other", "/mock/repo", "main"),
        BranchReading::Unread
    );
    settle().await;
    assert_eq!(
        status.branch_size("other", "/mock/repo", "main"),
        BranchReading::NoCommit
    );

    // What a screen is told goes by the rules of the recording above.
    let input = CodeStatusInput {
        on: true,
        documents: Number::from(1_u8),
        chunks: Number::from(10_u8),
        embedded: Number::from(5_u8),
        branch_size: BranchReading::NoCommit,
        chunks_per_minute: None,
    };
    let told = status.status(&input);
    assert!(told.is_some());
    assert_eq!(told, code_status(&input));
}

#[tokio::test]
async fn asks_git_for_the_log_as_the_original_does() {
    let requests: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let asked = Arc::clone(&requests);
    let off_main = OffMain::new(Arc::new(SystemProcesses), Platform::current(), None);
    // It answers in place of git, so nothing is started.
    off_main.set_executor(Some(Arc::new(move |request, _| {
        let ExecCommand::File { file, args } = request.command else {
            panic!("not a program")
        };
        assert_eq!(file, "git");
        asked.lock().unwrap().push(args);
        let output = ExecOutput {
            stdout: format!(
                "{}\u{1f}1790000000\u{1f}feat: one\u{1f}Body\n\u{1e}\n",
                "a".repeat(40)
            ),
            stderr: String::new(),
        };
        Box::pin(std::future::ready(Ok(output)))
    })));
    let git = BranchGit::new(Arc::new(off_main));
    let commits = git
        .read_log("/mock/repo", "new", None, 5_000)
        .await
        .unwrap();
    assert_eq!(
        (commits.len(), commits[0].subject.as_str()),
        (1, "feat: one")
    );
    git.read_log("/mock/repo", "new", Some("old"), 7)
        .await
        .unwrap();
    assert!(git.is_ancestor("/mock/repo", "old", "new").await);
    let format = "--format=%H%x1f%ct%x1f%s%x1f%b%x1e";
    assert_eq!(
        *requests.lock().unwrap(),
        [
            vec!["log", "--first-parent", "--max-count=5000", format, "new"],
            vec!["log", "--first-parent", "--max-count=7", format, "old..new"],
            vec!["merge-base", "--is-ancestor", "old", "new"],
        ]
    );
}

/// Each look at it costs half of what one piece of work may take.
#[derive(Default)]
struct SlowClock(AtomicU64, StillClock);

impl kangentic_retrieval_index::store::write_budget::WorkClock for SlowClock {
    fn now(&self) -> f64 {
        Number::from(self.0.fetch_add(13, Ordering::Relaxed)).get()
    }

    fn sleep(&self, ms: f64) -> kangentic_config::outside::Later<()> {
        self.1.sleep(ms)
    }

    fn yield_turn(&self) -> kangentic_config::outside::Later<()> {
        self.1.yield_turn()
    }
}

#[tokio::test]
async fn lets_others_go_first_between_the_pages_of_a_long_conversation() {
    let database = Shared::project();
    database.on(|connection| {
        connection
            .execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 3999)
                 INSERT INTO memory_chunks (corpus, doc_id, seq, role, text, content_hash, token_estimate, created_at)
                 SELECT 'conversation', 'a1', i, 'user', 'x', 'h' || i, 1, 't' FROM n;
                 INSERT INTO memory_index_state (corpus, doc_id, indexed_at) VALUES ('conversation', 'a1', 't')",
            )
            .unwrap();
    });
    let clock = Arc::new(SlowClock::default());
    let sweeps = Sweeps {
        clock: clock.clone(),
        ..sweeps(&database)
    };
    let swept = sweeps
        .sweep_change_records("p", None, &reader(), || true)
        .await;
    assert_eq!(swept.indexed, 1);
    // Ten full pages, and a pause after every second one at the least.
    assert!(clock.1.yields.load(Ordering::Relaxed) >= 5);
}

#[tokio::test]
async fn ends_when_the_project_is_closed_in_between() {
    let database = Shared::project();
    let git = ScriptedGit::default();
    git.change(
        &json!({ "head": { "ref": "main", "sha": "s" }, "files": [["src/a.ts", "b", "x"]] }),
    );
    let sweeps = sweeps(&database);
    // It is asked for the first time once git has answered, and the project is gone by then.
    let closes = || {
        database.close();
        true
    };
    let swept = sweeps
        .sweep_code_records(&git, "p", Some("/mock/repo"), "main", true, closes)
        .await;
    assert!(matches!(swept, Err(IndexError::Closed(_))));
}

/// The search worker runs them beside its other requests, on any of its threads.
#[test]
fn can_run_on_any_thread() {
    fn check(_: impl Send) {}
    let (database, git, reader) = (Shared::project(), ScriptedGit::default(), reader());
    let sweeps = sweeps(&database);
    let on = || true;
    check(sweeps.sweep_task_records("p", on));
    check(sweeps.sweep_change_records("p", None, &reader, on));
    check(sweeps.sweep_commit_records(&git, "p", None, "main", true, on));
    check(sweeps.sweep_code_records(&git, "p", None, "main", true, on));
    check(sweeps.purge_code_records("p", on));
}

/// The lines this thread writes to the log.
#[derive(Clone, Default)]
struct Said(Arc<Mutex<Vec<String>>>);

impl Said {
    /// Listens on this thread until the guard goes.
    fn listen(&self) -> tracing::subscriber::DefaultGuard {
        use tracing_subscriber::layer::SubscriberExt as _;
        kangentic_port_fixtures::keep_every_line();
        tracing::subscriber::set_default(tracing_subscriber::registry().with(self.clone()))
    }

    fn all(&self) -> String {
        self.0.lock().unwrap().join("\n")
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Said {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        struct Message(String);
        impl tracing::field::Visit for Message {
            fn record_debug(&mut self, _: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0 = format!("{} {value:?}", self.0);
            }
        }
        let mut message = Message(String::new());
        event.record(&mut message);
        self.0.lock().unwrap().push(message.0);
    }
}

fn commit(sha: &str) -> Value {
    // The day before the recorded time, so that a task is still looked for.
    json!({ "sha": sha, "committedMs": 1_798_000_000_000_i64, "subject": "work", "body": "" })
}

/// A branch of one commit that is indexed, and then tied to a task that was deleted since.
async fn commit_of_a_deleted_task() -> Run {
    let run = Run::new();
    let head = json!({ "ref": "refs/heads/main", "sha": "a1" });
    run.step(&[
        json!("git"),
        json!({ "head": head, "commits": [commit("a1")] }),
    ])
    .await;
    sweep_commits(&run, || true).await;
    run_sql(
        &run,
        "UPDATE memory_chunks SET task_id = 'gone' WHERE corpus = 'commit'",
    );
    run
}

async fn sweep_commits(run: &Run, going: impl Fn() -> bool + Send + Sync) -> Value {
    let swept = run
        .sweeps
        .sweep_commit_records(&run.git, "p", Some("/repo"), "main", true, going)
        .await;
    recorded(swept)
}

fn run_sql(run: &Run, sql: &str) {
    run.database
        .on(|connection| connection.execute_batch(sql).unwrap());
}

fn tasks_of_commits(run: &Run) -> Value {
    run.database.on(|connection| {
        query(
            connection,
            "SELECT task_id FROM memory_chunks WHERE corpus = 'commit'",
        )
        .unwrap()
    })
}

/// The commit still names the deleted task, so the next sweep finds it again.
#[tokio::test]
async fn a_commit_that_could_not_be_untied_is_tried_again() {
    let run = commit_of_a_deleted_task().await;
    run_sql(
        &run,
        "CREATE TRIGGER keep BEFORE UPDATE ON memory_index_state
         BEGIN SELECT RAISE(ABORT, 'kept'); END",
    );
    assert_eq!(sweep_commits(&run, || true).await["relinked"], 0);
    assert_eq!(tasks_of_commits(&run), json!([{ "task_id": "gone" }]));
    run_sql(&run, "DROP TRIGGER keep");
    assert_eq!(sweep_commits(&run, || true).await["relinked"], 1);
    assert_eq!(tasks_of_commits(&run), json!([{ "task_id": null }]));
}

/// What fails on the way is logged, and the sweep ends as it would.
#[tokio::test]
async fn a_sweep_logs_what_it_could_not_do_for_the_commits_of_deleted_tasks() {
    let said = Said::default();
    let _listening = said.listen();

    let run = commit_of_a_deleted_task().await;
    run_sql(&run, "ALTER TABLE tasks RENAME TO renamed");
    assert_eq!(sweep_commits(&run, || true).await["relinked"], 0);
    assert!(
        said.all().contains("could not be unlinked"),
        "{}",
        said.all()
    );

    let run = commit_of_a_deleted_task().await;
    run_sql(
        &run,
        "CREATE TRIGGER keep BEFORE INSERT ON memory_meta BEGIN SELECT RAISE(ABORT, 'kept'); END",
    );
    assert_eq!(sweep_commits(&run, || true).await["relinked"], 1);
    assert!(
        said.all().contains("relink marker could not be reset"),
        "{}",
        said.all()
    );

    // Told to stop once the commit is untied, and then the count cannot be asked for.
    let run = commit_of_a_deleted_task().await;
    let asked = AtomicUsize::new(0);
    let stops = || {
        let times = asked.fetch_add(1, Ordering::Relaxed);
        if times == 2 {
            run_sql(&run, "ALTER TABLE tasks RENAME TO renamed");
        }
        times < 2
    };
    assert_eq!(sweep_commits(&run, stops).await["relinked"], 1);
    assert!(
        said.all().contains("could not be counted"),
        "{}",
        said.all()
    );
}

/// A branch whose one commit has no task, and a conversation that names its subject.
async fn commit_of_a_talked_about_task() -> Run {
    let run = commit_of_a_deleted_task().await;
    let conversation = CorpusDocumentRef {
        corpus: "conversation".to_owned(),
        doc_id: "c".to_owned(),
        session_id: None,
        task_id: Some("t7".to_owned()),
        agent_session_id: None,
        meta_json: None,
    };
    let chunk = ChunkInput {
        seq: 0,
        text: "I will add the export button now".to_owned(),
        content_hash: "hash".to_owned(),
        token_estimate: 8,
        role: "assistant".to_owned(),
        ts_start: None,
        ts_end: None,
        turn_uuid_start: None,
        turn_uuid_end: None,
    };
    run.database.on(|connection| {
        RetrievalStore::new(connection)
            .upsert_document(&conversation, &[chunk], 0, &SystemStamps)
            .unwrap();
    });
    run_sql(
        &run,
        "UPDATE memory_chunks SET task_id = NULL, text = 'add the export button'
         WHERE corpus = 'commit';
         UPDATE memory_chunks SET ts_start = 1000 WHERE corpus = 'conversation';
         -- A search is made when a conversation came into the index, which its state says.
         INSERT INTO memory_index_state (corpus, doc_id, indexed_at)
         VALUES ('conversation', 'c', '2026-12-30T00:00:00.000Z')",
    );
    run
}

/// A read that fails ties nothing and says nothing was looked at, so the next sweep ties the commit.
#[tokio::test]
async fn a_search_for_the_task_of_a_commit_that_fails_is_made_again() {
    let run = commit_of_a_talked_about_task().await;
    assert_eq!(sweep_commits(&run, || true).await["relinked"], 1);
    assert_eq!(tasks_of_commits(&run), json!([{ "task_id": "t7" }]));

    for column in ["indexed_at", "source_mtime_ms"] {
        let run = commit_of_a_talked_about_task().await;
        let rename = "ALTER TABLE memory_index_state RENAME COLUMN";
        run_sql(&run, &format!("{rename} {column} TO renamed"));
        let swept = sweep_commits(&run, || true).await;
        assert_eq!(swept["relinked"], 0, "{column}: {swept}");
        run_sql(&run, &format!("{rename} renamed TO {column}"));
        assert_eq!(
            sweep_commits(&run, || true).await["relinked"],
            1,
            "{column}"
        );
    }
}

/// A commit whose subject cannot be read is named in the log, and the sweep ends as it would.
#[tokio::test]
async fn a_commit_whose_subject_cannot_be_read_is_logged() {
    let said = Said::default();
    let _listening = said.listen();

    let run = commit_of_a_talked_about_task().await;
    run_sql(
        &run,
        "UPDATE memory_chunks SET text = x'00' WHERE corpus = 'commit'",
    );
    let swept = sweep_commits(&run, || true).await;
    assert_eq!(swept["relinked"], 0, "{swept}");
    assert!(said.all().contains("failed to prepare"), "{}", said.all());
}

/// The mark of what was read stays, so that the commits that are left are removed later.
#[tokio::test]
async fn a_sweep_stopped_while_it_removes_reads_the_branch_again() {
    let run = commit_of_a_deleted_task().await;
    let head = json!({ "ref": "refs/heads/main", "sha": "b2" });
    run.step(&[
        json!("git"),
        json!({ "head": head, "commits": [commit("b2")] }),
    ])
    .await;
    // Git answered, the new commit is written, and the old one is being removed.
    let asked = AtomicUsize::new(0);
    let swept = sweep_commits(&run, || asked.fetch_add(1, Ordering::Relaxed) < 5).await;
    assert_eq!(swept["removed"], 1, "{swept}");
    let again = run
        .step(&[json!("commits"), json!("p"), json!("/repo"), json!(true)])
        .await;
    let calls = again["calls"].as_array().unwrap();
    assert!(calls.iter().any(|call| call[0] == "log"), "{again}");
}

// The limit holds over both ways of finding a commit: by its hash and by its words.
#[tokio::test]
async fn a_search_by_hash_and_words_stops_at_the_limit() {
    let run = Run::new();
    let named = |sha: &str, subject: &str| json!({ "sha": sha, "committedMs": 1_798_000_000_000_i64, "subject": subject, "body": "" });
    let head = json!({ "ref": "refs/heads/main", "sha": "abcdef1a" });
    let commits = json!([
        named("abcdef1a", "first"),
        named("b2", "revert abcdef1"),
        named("c3", "redo abcdef1"),
    ]);
    run.step(&[json!("git"), json!({ "head": head, "commits": commits })])
        .await;
    sweep_commits(&run, || true).await;
    let found = run
        .database
        .on(|connection| search_commits(connection, "abcdef1", None, 2))
        .unwrap();
    assert_eq!(found.len(), 2);
}

#[tokio::test]
async fn a_code_index_that_cannot_be_read_is_not_said_to_be_cleared() {
    let said = Said::default();
    let _listening = said.listen();
    let run = Run::new();
    run_sql(&run, "DROP TABLE memory_index_state");
    assert!(!run.sweeps.purge_code_records("p", || true).await);
    assert!(
        said.all().contains("code index could not be cleared"),
        "{}",
        said.all()
    );
}
