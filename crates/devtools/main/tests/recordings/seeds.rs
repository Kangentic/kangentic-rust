//! What each seed leaves in real databases and repositories, and what it asks of the search index.
//!
//! The cases of the demo's graph are those of `tests/unit/seed-knowledge-graph-demo.test.ts`. The other
//! originals have no test of this, so theirs follow from the code.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::{env, fs};

use async_trait::async_trait;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecCommand, ExecOutput, HostExecRequest,
};
use kangentic_database::Stamps;
use kangentic_devtools::preview::clones::{PreviewCloneParts, PreviewClones, PreviewGit};
use kangentic_devtools::scroll_latency::HostError;
use kangentic_devtools::seed::{
    Chance, CurrentProject, MirrorIndex, RealApp, SeedApp, SeedIndex, SeedParts, SeededTurns,
    Seeds, SystemChance, WriteDocuments, WrittenChunks,
};
use kangentic_shared_types::{
    DevSeedKnowledgeGraphDemoPlan, DevSeedKnowledgeGraphOptions, DevSeedKnowledgeGraphRealOptions,
    DevSeedKnowledgeGraphRealOutcome, Number, Project,
};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::fakes::{At, Log, START, TestData, memory};
use crate::preview_clones::{Agents, git, repository, text};

/// Keeps what the worker was asked for.
#[derive(Default)]
pub struct Index {
    calls: Mutex<Vec<String>>,
    /// The project each of those calls named.
    projects: Mutex<Vec<String>>,
    pub documents: Mutex<Vec<WriteDocuments>>,
    mirrors: Mutex<Vec<MirrorIndex>>,
    pub turns: Mutex<Vec<(String, Vec<SeededTurns>)>>,
    /// Runs in the middle of a write.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Index {
    fn note(&self, call: &str, project_id: &str) {
        self.calls.lock().unwrap().push(call.to_owned());
        self.projects.lock().unwrap().push(project_id.to_owned());
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

const WRITTEN: WrittenChunks = WrittenChunks {
    chunks: 90,
    pending_chunks: 7,
};

#[async_trait]
impl SeedIndex for Index {
    async fn write_documents(&self, write: WriteDocuments) -> Result<WrittenChunks, HostError> {
        self.note("write", &write.project_id);
        if let Some(act) = self.meanwhile.lock().unwrap().take() {
            act();
        }
        self.documents.lock().unwrap().push(write);
        Ok(WRITTEN)
    }

    async fn mirror_index(&self, mirror: MirrorIndex) -> Result<WrittenChunks, HostError> {
        self.note("mirror", &mirror.project_id);
        if let Some(act) = self.meanwhile.lock().unwrap().take() {
            act();
        }
        self.mirrors.lock().unwrap().push(mirror);
        Ok(WRITTEN)
    }

    async fn record_turns(
        &self,
        project_id: &str,
        sessions: Vec<SeededTurns>,
    ) -> Result<(), HostError> {
        self.turns
            .lock()
            .unwrap()
            .push((project_id.to_owned(), sessions));
        Ok(())
    }

    async fn build_graph_now(&self, project_id: &str) -> Result<(), HostError> {
        self.note("build", project_id);
        Ok(())
    }

    async fn sweep_tasks(&self, project_id: &str) -> Result<(), HostError> {
        self.note("sweep", project_id);
        Ok(())
    }

    async fn purge_commits(&self, project_id: &str) -> Result<(), HostError> {
        self.note("purge", project_id);
        Ok(())
    }

    fn mark_dirty(&self, project_id: &str) {
        self.note("dirty", project_id);
    }

    fn refresh_records(&self, project_id: &str) {
        self.note("refresh", project_id);
    }
}

#[derive(Default)]
pub struct App {
    pub project: Mutex<Option<CurrentProject>>,
    mcp_is_on: bool,
}

impl SeedApp for App {
    fn current_project(&self) -> Option<CurrentProject> {
        self.project.lock().unwrap().clone()
    }

    fn embedding_model(&self) -> Option<String> {
        None
    }

    fn session_type(&self, agent: &str) -> Option<String> {
        let known = ["claude", "codex", "copilot"].contains(&agent);
        known.then(|| format!("{agent}_agent"))
    }

    fn mcp_token(&self) -> Option<String> {
        self.mcp_is_on.then(|| "launch-token".to_owned())
    }

    fn mcp_url(&self, project_id: &str) -> Option<String> {
        self.mcp_is_on
            .then(|| format!("http://127.0.0.1:4000/mcp/{project_id}"))
    }
}

/// Goes through the numbers from 0 up to 1 in steps that never repeat soon.
#[derive(Default)]
struct Steps(AtomicU32);

impl Chance for Steps {
    fn next(&self) -> f64 {
        let step = self.0.fetch_add(1, Ordering::Relaxed);
        f64::from(step.wrapping_mul(2_654_435_769)) / 4_294_967_296.0
    }
}

pub struct Rig {
    pub test: TestData,
    pub app: Arc<App>,
    pub index: Arc<Index>,
    pub off_main: Arc<OffMain>,
    pub clones: PreviewClones,
    pub seeds: Seeds,
}

impl Rig {
    pub fn new() -> Self {
        Self::with(false, None)
    }

    fn with(mcp_is_on: bool, real_app: Option<RealApp>) -> Self {
        let files = Arc::new(SystemFiles);
        Self::of(TestData::new(), files, mcp_is_on, real_app)
    }

    /// With this app, and these files in the clones.
    fn of(
        test: TestData,
        files: Arc<dyn Files>,
        mcp_is_on: bool,
        real_app: Option<RealApp>,
    ) -> Self {
        let platform = Platform::current();
        let off_main = Arc::new(OffMain::new(Arc::new(SystemProcesses), platform, None));
        let clones = PreviewClones::new(PreviewCloneParts {
            app: test.data.clone(),
            git: PreviewGit {
                off_main: Arc::clone(&off_main),
                environment: process_environment(),
                platform,
            },
            agents: Arc::new(Agents::default()),
            files,
            clock: Arc::new(At(START)),
        });
        let app = Arc::new(App {
            mcp_is_on,
            ..App::default()
        });
        let index = Arc::new(Index::default());
        let seeds = Seeds::new(SeedParts {
            clones: clones.clone(),
            app: Arc::clone(&app) as Arc<dyn SeedApp>,
            index: Arc::clone(&index) as Arc<dyn SeedIndex>,
            chance: Arc::new(Steps::default()),
            transcripts: Arc::new(SystemFiles),
            home: text(&test.folder.path().join("home")),
            time_zone: TimeZone::get("America/New_York").unwrap(),
            real_app,
        });
        Self {
            test,
            app,
            index,
            off_main,
            clones,
            seeds,
        }
    }

    /// Makes a project and puts it on screen.
    pub fn open(&self, name: &str) -> Project {
        let project = self.test.add_project(name);
        *self.app.project.lock().unwrap() = Some(CurrentProject {
            id: project.id.clone(),
            path: project.path.clone(),
        });
        project
    }

    /// The rows of a query in a project's database, each as a list.
    pub fn rows(&self, project_id: &str, query: &str) -> Value {
        rows(
            &self.test.data.databases.project(project_id).unwrap(),
            query,
        )
    }

    fn project_names(&self) -> Vec<String> {
        let projects = self
            .test
            .data
            .with_projects(|projects| projects.list())
            .unwrap();
        projects.into_iter().map(|project| project.name).collect()
    }
}

fn rows(connection: &Connection, query: &str) -> Value {
    let mut statement = connection.prepare(query).unwrap();
    let columns = statement.column_count();
    let rows = statement.query_map([], |row| {
        let cells = (0..columns).map(|column| {
            Ok(match row.get(column)? {
                rusqlite::types::Value::Null => Value::Null,
                rusqlite::types::Value::Integer(number) => json!(number),
                rusqlite::types::Value::Real(number) => json!(Number::new(number)),
                rusqlite::types::Value::Text(text) => json!(text),
                rusqlite::types::Value::Blob(bytes) => json!(bytes),
            })
        });
        cells
            .collect::<rusqlite::Result<Vec<Value>>>()
            .map(Value::from)
    });
    rows.unwrap()
        .collect::<rusqlite::Result<Vec<Value>>>()
        .unwrap()
        .into()
}

fn options<T: serde::de::DeserializeOwned>(options: Value) -> T {
    serde_json::from_value(options).unwrap()
}

// runs-here: it starts only git, in repositories of its own.
#[tokio::test]
async fn seeds_changes_only_in_the_clones_of_the_preview() {
    let rig = Rig::new();
    let clone = Path::new(&rig.clones.root().unwrap()).join("project-1");
    let outside = rig.test.folder.path().join("outside");
    for folder in [&clone, &outside] {
        repository(folder);
        git(folder, &["commit", "--allow-empty", "-m", "first"]);
    }
    let refused = rig.seeds.git_changes(&[text(&outside)]).await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        "No ephemeral preview repo to seed - open a project or an active task first"
    );

    let targets = [
        text(&outside),
        text(&clone),
        text(&clone.with_file_name("no-clone")),
    ];
    let seeded = rig.seeds.git_changes(&targets).await.unwrap();
    // The run that found nothing has its number too.
    let expected = json!({ "repos": 1, "dir": "seed-2", "commits": 11, "committed": 13, "staged": 4, "working": 12 });
    assert_eq!(serde_json::to_value(&seeded).unwrap(), expected);
    assert!(!outside.join("seed-2").exists());

    let lines =
        |args: &[&str]| -> Vec<String> { git(&clone, args).lines().map(str::to_owned).collect() };
    let log = lines(&[
        "log",
        "--reverse",
        "--skip=0",
        "--format=%an <%ae>|%at|%cn|%ct|%s",
    ]);
    assert_eq!(log.len(), 12);
    let at = |ago_ms: i64| (START - ago_ms) / 1000;
    let ada = at(48 * 3_600_000);
    assert_eq!(
        log[1],
        format!(
            "Ada Lin <ada@kangentic.local>|{ada}|Kangentic Dev|{ada}|chore(seed): scaffold small fixtures 2"
        )
    );
    let dev = at(288_000);
    assert_eq!(
        log[11],
        format!(
            "Kangentic Dev <dev@kangentic.local>|{dev}|Kangentic Dev|{dev}|test(seed): baseline files 2"
        )
    );
    assert_eq!(lines(&["ls-tree", "-r", "--name-only", "HEAD"]).len(), 13);
    let staged = lines(&["diff", "--cached", "--name-status", "-M"]);
    assert_eq!(
        staged,
        [
            "A\tseed-2/staged-add.ts",
            "D\tseed-2/staged-del.ts",
            "M\tseed-2/staged-mod.ts",
            "R100\tseed-2/staged-old.ts\tseed-2/staged-new.ts",
        ]
    );
    let changed = lines(&["diff", "--name-only"]);
    let untracked = lines(&["ls-files", "--others"]);
    assert_eq!((changed.len(), untracked.len()), (9, 3));
    assert_eq!(
        fs::read(clone.join("seed-2/blob.bin")).unwrap(),
        [0, 1, 2, 255, 0, 127, 16, 0]
    );
    assert!(
        fs::read(clone.join("seed-2/logo.png"))
            .unwrap()
            .starts_with(b"\x89PNG")
    );
}

#[tokio::test]
async fn seeds_a_graph_of_made_up_conversations() {
    let rig = Rig::new();
    let seed = options::<DevSeedKnowledgeGraphOptions>(
        json!({ "documentCount": 7, "chunksPerDocument": 4, "embeddingBacklog": 6 }),
    );
    let refused = rig.seeds.knowledge_graph(&seed).await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Open a project first to seed the knowledge graph"
    );

    let project = rig.open("one");
    let seeded = serde_json::to_value(rig.seeds.knowledge_graph(&seed).await.unwrap()).unwrap();
    let write = rig.index.documents.lock().unwrap().remove(0);
    assert_eq!(
        seeded,
        json!({
            "documents": 7, "chunks": 90, "pendingChunks": 7, "clusters": 6, "tasks": 3,
            "dimensions": write.dimensions, "modelTag": write.model_tag,
        })
    );
    assert_eq!(rig.index.calls(), ["write", "build", "dirty"]);
    assert_eq!(
        *rig.index.projects.lock().unwrap(),
        vec![project.id.clone(); 3]
    );

    // The newest conversations wait for the embedding, and each waits with its last chunks.
    let waiting = |document: usize| -> Vec<bool> {
        let vectors = &write.documents[document].vectors;
        vectors.iter().map(Option::is_none).collect()
    };
    assert_eq!(waiting(6), [true; 4]);
    assert_eq!(waiting(5), [false, false, true, true]);
    assert_eq!(waiting(4), [false; 4]);
    let vectors = write
        .documents
        .iter()
        .flat_map(|document| &document.vectors);
    assert!(
        vectors
            .flatten()
            .all(|vector| vector.len() == write.dimensions)
    );

    let query = "SELECT title, labels FROM tasks ORDER BY display_id";
    let expected = json!([
        ["[DEV SEED] terminal work 1", r#"["terminal","backend"]"#],
        ["[DEV SEED] database work 2", r#"["database","frontend"]"#],
        ["[DEV SEED] renderer work 3", r#"["renderer","backend"]"#],
    ]);
    assert_eq!(rig.rows(&project.id, query), expected);
    let query =
        "SELECT s.id, s.agent_session_id, s.task_id, s.cwd, s.status, s.started_at, t.display_id
                 FROM sessions s JOIN tasks t ON t.id = s.task_id ORDER BY s.rowid";
    let expected: Vec<Value> = (write.documents.iter().zip([1, 1, 1, 2, 2, 2, 3]))
        .map(|(document, ticket)| {
            json!([
                document.session_id,
                document.agent_session_id,
                document.task_id,
                project.path,
                "exited",
                "2026-01-01T00:00:00.000Z",
                ticket,
            ])
        })
        .collect();
    assert_eq!(rig.rows(&project.id, query), Value::from(expected));
    let [first, .., last] = &write.documents[..] else {
        panic!("no documents")
    };
    assert_eq!(
        first.meta_json,
        r#"{"devSeed":"knowledge-graph","cluster":"terminal"}"#
    );
    assert!(
        last.chunks[3]
            .text
            .starts_with("[DEV SEED] renderer conversation 6, chunk 3. ")
    );
    assert_eq!(
        (&*last.chunks[2].role, &*last.chunks[3].role),
        ("user", "assistant")
    );
}

/// `seedKnowledgeGraph` looks for no graph that is there. Each press adds one, and the ones before it stay.
#[tokio::test]
async fn a_second_graph_comes_beside_the_first() {
    let rig = Rig::new();
    let project = rig.open("one");
    let seed = options::<DevSeedKnowledgeGraphOptions>(
        json!({ "documentCount": 7, "chunksPerDocument": 1, "embeddingBacklog": 0 }),
    );
    let query = "SELECT t.id, s.id, s.agent_session_id FROM sessions s JOIN tasks t ON t.id = s.task_id ORDER BY s.rowid";
    rig.seeds.knowledge_graph(&seed).await.unwrap();
    let first = rig.rows(&project.id, query);
    rig.seeds.knowledge_graph(&seed).await.unwrap();
    let both = rig.rows(&project.id, query);
    let (first, both) = (first.as_array().unwrap(), both.as_array().unwrap());
    assert_eq!((first.len(), both.len()), (7, 14));
    assert_eq!(both[..7], first[..]);
    let different = |column: usize| {
        let ids: HashSet<&str> = both.iter().filter_map(|row| row[column].as_str()).collect();
        ids.len()
    };
    assert_eq!([0, 1, 2].map(different), [6, 14, 14]);
}

/// The documents go to the project the seed began in. The graph is built for the one on screen by then.
#[tokio::test]
async fn builds_the_graph_of_the_project_that_is_open_after_the_write() {
    let rig = Rig::new();
    let next = rig.open("next");
    let began = rig.open("began");
    let (app, switched) = (Arc::clone(&rig.app), next.id.clone());
    *rig.index.meanwhile.lock().unwrap() = Some(Box::new(move || {
        let project = CurrentProject {
            id: switched,
            path: next.path,
        };
        *app.project.lock().unwrap() = Some(project);
    }));
    let seed = options(json!({ "documentCount": 1, "chunksPerDocument": 1 }));
    rig.seeds.knowledge_graph(&seed).await.unwrap();
    assert_eq!(rig.index.calls(), ["write", "build", "dirty"]);
    let projects = rig.index.projects.lock().unwrap().clone();
    assert_eq!(projects, [began.id, next.id.clone(), next.id]);
}

#[tokio::test]
async fn goes_on_with_a_conversation_until_the_project_changes() {
    let rig = Rig::new();
    let first = rig.open("one");
    let started = rig.seeds.large_conversation(Number::from(3)).await.unwrap();
    let path = Path::new(&started.file_path);
    assert!(path.starts_with(rig.test.folder.path().join("home").join(".claude")));
    let lines = || -> Vec<Value> {
        let text = fs::read_to_string(path).unwrap();
        assert!(text.ends_with("}\n"));
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };
    let before = lines().len();

    // Somebody's half line gets an end first.
    let mut torn = fs::read_to_string(path).unwrap();
    assert_eq!(torn.pop(), Some('\n'));
    fs::write(path, torn).unwrap();
    let more = rig.seeds.large_conversation(Number::from(2)).await.unwrap();
    assert_eq!(
        (&more.session_id, &more.file_path),
        (&started.session_id, &started.file_path)
    );
    assert_eq!((more.turns_added, more.total_turns), (2.into(), 5.into()));
    let ids: Vec<Value> = lines().iter().map(|line| line["uuid"].clone()).collect();
    assert_eq!(ids[before], "dev-seed-1-3-user");
    assert_eq!(
        ids.iter()
            .map(Value::to_string)
            .collect::<HashSet<_>>()
            .len(),
        ids.len()
    );
    let query = "SELECT s.id, s.task_id, t.title FROM sessions s JOIN tasks t ON t.id = s.task_id";
    let title = "[DEV SEED] Large conversation stress test";
    let expected = json!([[started.session_id, started.task_id, title]]);
    assert_eq!(rig.rows(&first.id, query), expected);

    // No turns still add their empty line.
    let before = fs::read_to_string(path).unwrap();
    let nothing = rig.seeds.large_conversation(Number::from(0)).await.unwrap();
    assert_eq!(
        (nothing.turns_added, nothing.total_turns),
        (0.into(), 5.into())
    );
    assert_eq!(fs::read_to_string(path).unwrap(), format!("{before}\n"));

    rig.open("two");
    let other = rig.seeds.large_conversation(Number::from(1)).await.unwrap();
    assert_ne!(other.file_path, started.file_path);
    assert_eq!(other.total_turns, 1.0);
    assert!(
        fs::read_to_string(&other.file_path)
            .unwrap()
            .contains("dev-seed-2-0-user")
    );

    // Back in the first project, a new conversation begins.
    let on_screen = CurrentProject {
        id: first.id.clone(),
        path: first.path.clone(),
    };
    *rig.app.project.lock().unwrap() = Some(on_screen);
    let again = rig.seeds.large_conversation(Number::from(1)).await.unwrap();
    assert_ne!(again.file_path, started.file_path);
    let text = fs::read_to_string(&again.file_path).unwrap();
    assert!(text.contains("dev-seed-3-0-user"));
}

#[tokio::test]
async fn starts_a_conversation_only_on_a_board_with_a_to_do_column() {
    let rig = Rig::new();
    let refusal = async || {
        let refused = rig.seeds.large_conversation(Number::from(1)).await;
        refused.unwrap_err().to_string()
    };
    assert_eq!(
        refusal().await,
        "Open a project first to seed a large conversation"
    );
    let project = rig.open("one");
    let database = rig.test.data.databases.project(&project.id).unwrap();
    let forget = "UPDATE swimlanes SET role = NULL WHERE role = 'todo'";
    assert_eq!(database.execute(forget, []).unwrap(), 1);
    drop(database);
    assert_eq!(
        refusal().await,
        "No To Do column to seed a large conversation task into"
    );
}

#[tokio::test]
async fn seeds_the_usage_of_every_project() {
    let rig = Rig::new();
    let refused = rig.seeds.usage_data(Number::from(5)).await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        "No registered projects to seed usage data into"
    );

    let ids: BTreeSet<String> = ["one", "two"]
        .map(|name| rig.test.add_project(name).id)
        .into();
    let seeded = rig.seeds.usage_data(Number::from(20)).await.unwrap();
    assert_eq!((seeded.days, seeded.projects), (20.into(), 2.into()));
    let recorded = rig.index.turns.lock().unwrap();
    assert_eq!(
        recorded
            .iter()
            .map(|(id, _)| id.clone())
            .collect::<BTreeSet<_>>(),
        ids
    );

    let (mut sessions, mut turns) = (0_u32, 0);
    for (project_id, ledger) in recorded.iter() {
        let query = "SELECT session_record_id, session_started_at, lines_added IS NOT NULL
                     FROM usage_history ORDER BY session_record_id";
        let stored = rig.rows(project_id, query);
        let stored = stored.as_array().unwrap();
        let mut in_ledger: Vec<&str> = ledger
            .iter()
            .map(|session| session.session_id.as_str())
            .collect();
        in_ledger.sort_unstable();
        assert_eq!(
            stored
                .iter()
                .map(|row| row[0].as_str().unwrap())
                .collect::<Vec<_>>(),
            in_ledger
        );
        assert!(stored.iter().all(|row| row[2] == 1));
        assert!(
            stored
                .iter()
                .all(|row| row[1].as_str().unwrap() < "2026-01-01")
        );
        // One began within the last 70 minutes, so the live window shows something.
        assert!(
            stored
                .iter()
                .any(|row| row[1].as_str().unwrap() >= "2025-12-31T22:50")
        );
        for session in ledger {
            assert!((4..24).contains(&session.turns.len()));
            assert!(session.turns.iter().all(|turn| turn.ts <= START));
            assert!(session.turns.is_sorted_by_key(|turn| turn.ts));
            turns += session.turns.len();
        }
        sessions += u32::try_from(ledger.len()).unwrap();
    }
    assert_eq!(
        (seeded.sessions, seeded.turns),
        (sessions.into(), turns.into())
    );
    assert!(recorded[0].1.len() > recorded[1].1.len());
}

/// A valid project. Its tasks are out of the order of their tickets on purpose.
fn planned(rig: &Rig, key: &str) -> Value {
    let folder = rig
        .test
        .data
        .databases
        .paths()
        .guard()
        .test_projects_dir()
        .join(key);
    json!({
        "key": key, "name": format!("Sample {key}"), "path": text(&folder), "defaultAgent": "claude",
        "tasks": [
            { "key": "open", "title": "Open", "description": "On the board.", "labels": ["bug"], "displayId": 2, "done": false, "archived": false },
            { "key": "archived", "title": "Archived", "description": "", "labels": ["feature", "infra"], "displayId": 1, "done": true, "archived": true },
            { "key": "done", "title": "Done", "description": "", "labels": [], "displayId": 3, "done": true, "archived": false },
        ],
        "backlog": [
            { "title": "First idea", "description": "Maybe later.", "priority": 2, "labels": ["idea"] },
            { "title": "Second idea", "description": "", "priority": 0, "labels": [] },
        ],
        "sessions": [
            { "key": "with-claude", "taskKey": "archived", "agent": "claude", "agentSessionId": format!("history-{key}"), "cwd": "/claude" },
            { "key": "with-codex", "taskKey": "open", "agent": "codex", "agentSessionId": null, "cwd": "/codex" },
        ],
    })
}

fn plan(projects: &[Value]) -> DevSeedKnowledgeGraphDemoPlan {
    options(json!({ "projects": projects }))
}

/// A second board whose To Do and Done have the home board's names, with one column of its own.
fn bugfixes() -> Value {
    let column = |name: &str, role: Option<&str>| {
        json!({
            "name": name, "role": role, "color": "#6b7280", "icon": "layers", "description": null,
            "permissionMode": null, "autoSpawn": false, "agent": null,
        })
    };
    let diagnose = json!({
        "name": "Diagnose", "role": null, "color": "#a16207", "icon": "stethoscope",
        "description": "Find the root cause.", "permissionMode": "plan", "autoSpawn": true, "agent": "claude",
    });
    json!({
        "name": "Bugfixes",
        "columns": [column("To Do", Some("todo")), diagnose, column("Done", Some("done"))],
    })
}

#[test]
fn refuses_a_demo_plan_before_it_writes_anything() {
    let rig = Rig::new();
    let there = rig.test.add_project("already");
    let good = planned(&rig, "good");
    let refuse = |change: &dyn Fn(&mut Value), expected: &str| {
        let mut bad = planned(&rig, "bad");
        change(&mut bad);
        let plan = plan(&[good.clone(), bad]);
        let refused = rig
            .seeds
            .knowledge_graph_demo(&plan)
            .unwrap_err()
            .to_string();
        assert!(
            refused.starts_with(expected),
            "{refused}\nis not\n{expected}"
        );
        assert_eq!(rig.project_names(), ["already"]);
    };

    let separator = Platform::current().separator();
    let there = format!("{}{separator}", there.path);
    let taken = format!(
        "A project is already registered at {there}; restart the preview to seed the demo graph again"
    );
    refuse(&|bad| bad["path"] = json!(there), &taken);
    let shared = format!("{}{separator}", good["path"].as_str().unwrap());
    let twice = format!("Sample bad: the plan puts it at {shared}, where it also puts Sample good");
    refuse(&|bad| bad["path"] = json!(shared), &twice);
    refuse(
        &|bad| bad["key"] = json!("good"),
        "The plan carries project good twice",
    );
    refuse(
        &|bad| bad["sessions"][0]["agentSessionId"] = json!("history-good"),
        "The plan points two sessions at the history history-good, so the graph would draw that conversation twice",
    );
    refuse(
        &|bad| bad["tasks"][1]["key"] = json!("open"),
        "Sample bad: the plan carries task open twice",
    );
    refuse(
        &|bad| bad["sessions"][1]["key"] = json!("with-claude"),
        "Sample bad: the plan carries session with-claude twice",
    );
    refuse(
        &|bad| bad["sessions"][0]["agent"] = json!("no-such-agent"),
        "No adapter is registered for agent \"no-such-agent\"",
    );
    for (tickets, found) in [
        ([1, 2, 4], "(found #4 at position 3)"),
        ([2, 3, 4], "(found #2 at position 1)"),
        ([1, 1, 2], "(found #1 at position 2)"),
    ] {
        let expected = format!("Sample bad: the plan's tickets are not numbered 1 to 3 {found}");
        let number = |bad: &mut Value| {
            for (task, ticket) in tickets.iter().enumerate() {
                bad["tasks"][task]["displayId"] = json!(ticket);
            }
        };
        refuse(&number, &expected);
    }
    refuse(
        &|bad| bad["sessions"][1]["taskKey"] = json!("absent"),
        "Sample bad: session with-codex names task absent, which the plan does not carry",
    );
    refuse(
        &|bad| bad["tasks"][0]["lane"] = json!("Staging"),
        "Sample bad: the plan names a column \"Staging\" the new board does not have",
    );
    refuse(
        &|bad| bad["columnAgents"] = json!({ "QA": "claude" }),
        "Sample bad: the plan names a column \"QA\" the new board does not have",
    );
    refuse(
        &|bad| bad["columnAgents"] = json!({ "Code Review": "no-such-agent" }),
        "Sample bad: the plan names agent \"no-such-agent\" on Code Review, and no adapter is registered for it",
    );
    // JavaScript puts a name that is a whole number first, and the tasks are looked at before the agents.
    refuse(
        &|bad| bad["columnAgents"] = json!({ "QA": "claude", "7": "claude" }),
        "Sample bad: the plan names a column \"7\" the new board does not have",
    );
    type Change<'plan> = &'plan dyn Fn(&mut Value);
    let boards: [(Change<'_>, &str); 10] = [
        (
            &|bad| bad["homeBoardName"] = Value::Null,
            "the plan carries 2 boards and names no home board",
        ),
        (
            &|bad| bad["homeBoardName"] = json!(""),
            "the plan carries 2 boards and names no home board",
        ),
        (
            &|bad| bad["homeBoardName"] = json!("Bugfixes"),
            "the plan carries board \"Bugfixes\" twice",
        ),
        (
            &|bad| {
                let columns = bad["otherBoards"][0]["columns"].as_array_mut().unwrap();
                columns.pop();
            },
            "board \"Bugfixes\" has no done column",
        ),
        (
            &|bad| {
                let columns = bad["otherBoards"][0]["columns"].as_array_mut().unwrap();
                columns.remove(0);
            },
            "board \"Bugfixes\" has no todo column",
        ),
        (
            &|bad| {
                let columns = bad["otherBoards"][0]["columns"].as_array_mut().unwrap();
                columns.push(columns[1].clone());
            },
            "board \"Bugfixes\" carries column \"Diagnose\" twice",
        ),
        (
            &|bad| bad["otherBoards"][0]["columns"][1]["agent"] = json!("no-such-agent"),
            "the plan names agent \"no-such-agent\" on Diagnose, and no adapter is registered for it",
        ),
        (
            &|bad| bad["tasks"][0]["board"] = json!("Chores"),
            "the plan puts a task on board \"Chores\", which it does not carry",
        ),
        // Only the other board has this column, and only the home board the next one.
        (
            &|bad| bad["tasks"][0]["lane"] = json!("Diagnose"),
            "the plan names a column \"Diagnose\" the new board does not have",
        ),
        (
            &|bad| {
                bad["tasks"][0]["board"] = json!("Bugfixes");
                bad["tasks"][0]["lane"] = json!("Code Review");
            },
            "the plan names a column \"Code Review\" the new board does not have",
        ),
    ];
    for (change, expected) in boards {
        let change = |bad: &mut Value| {
            bad["homeBoardName"] = json!("Features");
            bad["otherBoards"] = json!([bugfixes()]);
            change(bad);
        };
        refuse(&change, &format!("Sample bad: {expected}"));
    }
    let two_faults = |bad: &mut Value| {
        bad["columnAgents"] = json!({ "QA": "claude" });
        bad["tasks"][2]["lane"] = json!("Staging");
        bad["sessions"][0]["agent"] = json!("no-such-agent");
    };
    refuse(
        &two_faults,
        "Sample bad: the plan names a column \"Staging\" the new board does not have",
    );
    // The port's own: a project outside the test folder.
    let outside = rig.test.folder.path().join("outside");
    let guard = rig.test.data.databases.paths().check_project(&outside);
    let refusal = guard.unwrap_err().to_string();
    assert!(!refusal.is_empty());
    refuse(&|bad| bad["path"] = json!(text(&outside)), &refusal);
}

/// Both boards have a To Do and a Done, so a search by the name alone puts a bug on Features.
#[test]
fn a_demo_plan_fills_the_other_boards_of_a_project() {
    let rig = Rig::new();
    let mut boards = planned(&rig, "boards");
    boards["homeBoardName"] = json!("Features");
    boards["otherBoards"] = json!([bugfixes()]);
    boards["sessions"] = json!([]);
    let task = |number: u32, title: &str, board: Option<&str>, lane: Option<&str>, done: bool| {
        let mut task = json!({
            "key": title, "title": title, "description": "", "labels": [], "displayId": number, "done": done,
            "archived": done,
        });
        for (field, value) in [("board", board), ("lane", lane)] {
            if let Some(value) = value {
                task[field] = json!(value);
            }
        }
        task
    };
    let bugs = Some("Bugfixes");
    boards["tasks"] = json!([
        task(1, "On Features", None, Some("To Do"), false),
        task(2, "On Bugfixes", bugs, Some("To Do"), false),
        task(3, "Being diagnosed", bugs, Some("Diagnose"), false),
        task(4, "Fixed", bugs, Some("Done"), true),
        task(5, "No column named", bugs, None, false),
    ]);
    let plan = plan(&[boards.clone()]);
    // The message keeps every field of a board.
    assert_eq!(
        serde_json::to_value(&plan).unwrap(),
        json!({ "projects": [boards] })
    );
    let seeded = rig.seeds.knowledge_graph_demo(&plan).unwrap();
    let id = &seeded.projects[0].project_id;

    let names = "SELECT name, is_home FROM boards ORDER BY position";
    assert_eq!(
        rig.rows(id, names),
        json!([["Features", 1], ["Bugfixes", 0]])
    );
    let columns =
        "SELECT w.name, w.role, w.is_archived, w.color, w.icon, w.description, w.permission_mode,
                          w.auto_spawn, w.agent_override
                   FROM swimlanes w JOIN boards b ON b.id = w.board_id
                   WHERE b.name = 'Bugfixes' ORDER BY w.position";
    let expected = json!([
        ["To Do", "todo", 0, "#6b7280", "layers", null, null, 0, null],
        [
            "Diagnose",
            null,
            0,
            "#a16207",
            "stethoscope",
            "Find the root cause.",
            "plan",
            1,
            "claude"
        ],
        ["Done", "done", 1, "#6b7280", "layers", null, null, 0, null],
    ]);
    assert_eq!(rig.rows(id, columns), expected);
    let places =
        "SELECT t.title, b.name, w.name FROM tasks t JOIN swimlanes w ON w.id = t.swimlane_id
                  JOIN boards b ON b.id = w.board_id ORDER BY t.display_id";
    let expected = json!([
        ["On Features", "Features", "To Do"],
        ["On Bugfixes", "Bugfixes", "To Do"],
        ["Being diagnosed", "Bugfixes", "Diagnose"],
        ["Fixed", "Bugfixes", "Done"],
        ["No column named", "Bugfixes", "To Do"],
    ]);
    assert_eq!(rig.rows(id, places), expected);
}

#[test]
fn a_demo_plan_names_the_first_board_of_a_project_with_no_other() {
    let rig = Rig::new();
    let mut named = planned(&rig, "named");
    named["homeBoardName"] = json!("Features");
    let seeded = rig.seeds.knowledge_graph_demo(&plan(&[named])).unwrap();
    let id = &seeded.projects[0].project_id;
    let names = "SELECT name, is_home FROM boards";
    assert_eq!(rig.rows(id, names), json!([["Features", 1]]));
}

#[test]
fn registers_the_projects_of_a_demo_plan() {
    let rig = Rig::with(true, None);
    let mut placed = planned(&rig, "placed");
    placed["columnAgents"] = json!({ "Code Review": "claude", "Merge": "copilot" });
    placed["tasks"][0]["lane"] = json!("Code Review");
    placed["tasks"][0]["branchName"] = json!("placed-review");
    placed["tasks"][0]["baseBranch"] = json!("main");
    placed["tasks"][0]["worktreePath"] = json!("/placed-worktree");
    placed["tasks"][2]["branchName"] = json!("only-a-branch");
    // Done wins over a column.
    placed["tasks"][1]["lane"] = json!("Merge");
    let plan = plan(&[planned(&rig, "plain"), placed]);
    let seeded = rig.seeds.knowledge_graph_demo(&plan).unwrap();
    let token = seeded
        .mcp_token
        .clone()
        .map(|token| serde_json::to_value(token).unwrap());
    assert_eq!(token, Some(json!("launch-token")));
    let mut names = rig.project_names();
    names.sort_unstable();
    assert_eq!(names, ["Sample placed", "Sample plain"]);

    for (planned, seeded) in plan.projects.iter().zip(&seeded.projects) {
        let id = &seeded.project_id;
        assert_eq!(seeded.key, planned.key);
        assert_eq!(
            seeded.mcp_url,
            Some(format!("http://127.0.0.1:4000/mcp/{id}"))
        );
        let is_placed = planned.key == "placed";
        let tasks =
            "SELECT t.display_id, t.title, t.labels, w.name, t.archived_at IS NOT NULL, t.branch_name,
                            t.base_branch, t.worktree_path
                     FROM tasks t JOIN swimlanes w ON w.id = t.swimlane_id ORDER BY t.display_id";
        let open = if is_placed {
            json!([
                2,
                "Open",
                r#"["bug"]"#,
                "Code Review",
                0,
                "placed-review",
                "main",
                "/placed-worktree"
            ])
        } else {
            json!([2, "Open", r#"["bug"]"#, "To Do", 0, null, null, null])
        };
        let expected = json!([
            [
                1,
                "Archived",
                r#"["feature","infra"]"#,
                "Done",
                1,
                null,
                null,
                null
            ],
            open,
            [
                3,
                "Done",
                "[]",
                "Done",
                0,
                is_placed.then_some("only-a-branch"),
                null,
                null
            ],
        ]);
        assert_eq!(rig.rows(id, tasks), expected);

        let agents = "SELECT name, agent_override FROM swimlanes WHERE agent_override IS NOT NULL ORDER BY position";
        let expected = if is_placed {
            json!([["Code Review", "claude"], ["Merge", "copilot"]])
        } else {
            json!([])
        };
        assert_eq!(rig.rows(id, agents), expected);
        let backlog =
            "SELECT title, description, priority, labels FROM backlog_tasks ORDER BY position";
        let expected = json!([
            ["First idea", "Maybe later.", 2, r#"["idea"]"#],
            ["Second idea", "", 0, "[]"]
        ]);
        assert_eq!(rig.rows(id, backlog), expected);

        let sessions =
            "SELECT id, task_id, session_type, agent_session_id, cwd, status, exit_code, started_at,
                               suspended_at, exited_at FROM sessions ORDER BY rowid";
        let now = "2026-01-01T00:00:00.000Z";
        let found = rig.rows(id, sessions);
        for (row, (key, task, kind, history, cwd)) in found.as_array().unwrap().iter().zip([
            (
                "with-claude",
                "archived",
                "claude_agent",
                json!(format!("history-{}", planned.key)),
                "/claude",
            ),
            ("with-codex", "open", "codex_agent", Value::Null, "/codex"),
        ]) {
            assert_eq!(seeded.session_keys[row[0].as_str().unwrap()], key);
            assert_eq!(seeded.task_keys[row[1].as_str().unwrap()], task);
            let rest = json!([kind, history, cwd, "exited", 0, now, now, now]);
            assert_eq!(row.as_array().unwrap()[2..], *rest.as_array().unwrap());
        }
        assert_eq!((seeded.session_keys.len(), seeded.task_keys.len()), (2, 3));
    }

    let off = Rig::new();
    let seeded = off
        .seeds
        .knowledge_graph_demo(&self::plan(&[planned(&off, "off")]));
    let seeded = seeded.unwrap();
    assert!(seeded.mcp_token.is_none() && seeded.projects[0].mcp_url.is_none());
}

/// Another install, with a project whose conversations are in its index.
fn real_install() -> (TestData, Project) {
    let install = TestData::new();
    let project = install.add_project("Real");
    let database = install.data.databases.project(&project.id).unwrap();
    let lanes = rows(
        &database,
        "SELECT id FROM swimlanes WHERE role IN ('todo', 'done') ORDER BY role DESC",
    );
    let (todo, done) = (lanes[0][0].as_str().unwrap(), lanes[1][0].as_str().unwrap());
    let sql = format!(
        r#"
        INSERT INTO tasks (id, title, description, swimlane_id, position, labels, display_id, archived_at, pr_number, pr_state, created_at, updated_at) VALUES
          ('t-first', 'First', 'What it is', '{todo}', 0, '["bug"]', 12, NULL, 34, 'merged', 'x', 'x'),
          ('t-done', 'Shipped', '', '{done}', 0, 'broken', 5, '2025-01-01', NULL, NULL, 'x', 'x'),
          ('t-quiet', 'Quiet', 'No conversation', '{todo}', 1, '[]', 7, NULL, NULL, NULL, 'x', 'x');
        INSERT INTO sessions (id, task_id, session_type, command, cwd, status, started_at, applied_model, model_display_name, applied_effort, total_cost_usd, total_duration_ms, total_input_tokens, total_output_tokens, tool_call_count, lines_added, lines_removed, files_changed) VALUES
          ('s-first', 't-first', 'codex_agent', '', '', 'exited', 'x', NULL, 'Opus', 'high', 1.5, NULL, 10, NULL, 3, 4, 1, 2),
          ('s-again', 't-first', 'claude_agent', '', '', 'exited', 'y', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, 6, 0, 5),
          ('s-quiet', 't-quiet', 'gemini_agent', '', '', 'exited', 'x', 'model', NULL, NULL, NULL, NULL, 7, 8, 9, NULL, NULL, NULL);
        "#
    );
    database.execute_batch(&sql).unwrap();
    drop(database);
    (install, project)
}

fn chunks(install: &TestData, project: &Project) {
    let database = install.data.databases.project(&project.id).unwrap();
    database
        .execute_batch(
            "CREATE TABLE memory_vec_conversation (id); INSERT INTO memory_meta VALUES ('vec_dims', '384');",
        )
        .unwrap();
    for (document, session, task, seq, ts, model) in [
        (
            "d-old",
            Some("s-first"),
            Some("t-first"),
            0,
            10,
            Some("small@384"),
        ),
        (
            "d-old",
            Some("s-first"),
            Some("t-first"),
            1,
            20,
            Some("small@384"),
        ),
        ("d-new", None, Some("t-done"), 0, 50, Some("small@384")),
        ("d-loose", None, None, 0, 30, Some("other@384")),
        ("d-unembedded", None, Some("t-quiet"), 0, 90, None),
    ] {
        let insert = "INSERT INTO memory_chunks (corpus, doc_id, session_id, task_id, seq, text, content_hash, role, token_estimate, created_at, ts_end, embedded_model)
                      VALUES ('conversation', ?, ?, ?, ?, 'text', 'hash', 'user', 1, 'x', ?, ?)";
        let row = rusqlite::params![document, session, task, seq, ts, model];
        database.execute(insert, row).unwrap();
    }
}

fn real_app(install: &TestData, project: &Project) -> RealApp {
    let checkout = Path::new(&project.path)
        .join(".kangentic")
        .join("worktrees")
        .join("78");
    RealApp {
        data_folder: text(&install.folder.path().join("data")),
        working_folder: text(&checkout),
    }
}

/// Conversations of tasks that are odd in one way each.
#[tokio::test]
async fn copies_what_is_odd_in_another_install() {
    let (install, source) = real_install();
    chunks(&install, &source);
    let database = install.data.databases.project(&source.id).unwrap();
    let change = |sql: &str| database.execute_batch(sql).unwrap();
    // An index of an earlier version.
    change("DROP TABLE memory_vec_conversation; CREATE TABLE memory_chunks_vec (id)");
    change(
        "UPDATE sessions SET applied_model = 'applied', total_cost_usd = NULL, total_duration_ms = 90 WHERE id = 's-first'",
    );
    for (document, session, task, ts) in [
        ("d-same-task", "s-again", "t-first", 40),
        ("d-gone-task", "s-gone", "t-gone", 7),
        ("d-empty-task", "", "", 6),
    ] {
        let insert = "INSERT INTO memory_chunks (corpus, doc_id, session_id, task_id, seq, text, content_hash, role, token_estimate, created_at, ts_end, embedded_model)
                      VALUES ('conversation', ?, ?, ?, 0, 'text', 'hash', 'user', 1, 'x', ?, 'small@384')";
        let row = rusqlite::params![document, session, task, ts];
        database.execute(insert, row).unwrap();
    }

    let rig = Rig::with(false, Some(real_app(&install, &source)));
    let project = rig.open("one");
    let target = rig.test.data.databases.project(&project.id).unwrap();
    let own = "INSERT INTO tasks (id, title, description, swimlane_id, position, display_id, created_at, updated_at)
               SELECT 'own-' || value, 'Own ' || value, '', (SELECT id FROM swimlanes WHERE role = 'todo'), value, value, 'x', 'x'
               FROM (SELECT 5 AS value UNION SELECT 6)";
    target.execute(own, []).unwrap();
    drop(target);

    for (dimensions, is_there) in [("none", false), ("0", false), ("384", true)] {
        change(&format!(
            "UPDATE memory_meta SET value = '{dimensions}' WHERE key = 'vec_dims'"
        ));
        if !is_there {
            let answer = unavailable(&rig, json!({})).await;
            assert!(answer.starts_with("The real project has no embedded index"));
        }
    }
    // The id finds it, and a name of blanks is none.
    for selector in [source.id.as_str(), "  "] {
        let limited = options(json!({ "sourceProject": selector, "documentLimit": 0 }));
        let answer = rig.seeds.knowledge_graph_from_real_index(limited).await;
        let answer = serde_json::to_value(answer.unwrap()).unwrap();
        let expected = "The real project has no embedded conversations to mirror";
        assert_eq!(answer, json!({ "unavailable": expected }));
    }

    let whole = options(json!({ "embeddingBacklog": 0 }));
    rig.seeds
        .knowledge_graph_from_real_index(whole)
        .await
        .unwrap();
    // The board's own come after those that were copied, in their order.
    let tasks = "SELECT display_id, title FROM tasks ORDER BY display_id";
    let expected = json!([
        [5, "Shipped"],
        [7, "Quiet"],
        [12, "First"],
        [13, "Own 5"],
        [14, "Own 6"],
        [15, "Conversations with no task"],
        [16, "Untitled task"],
        [17, "Conversations with no task"],
    ]);
    assert_eq!(rig.rows(&project.id, tasks), expected);
    let sessions = "SELECT s.agent_session_id, t.display_id, s.applied_model, s.model_display_name, s.total_cost_usd, s.total_duration_ms
                    FROM sessions s JOIN tasks t ON t.id = s.task_id WHERE s.agent_session_id IS NOT NULL ORDER BY s.rowid";
    let expected = json!([
        ["d-new", 5, null, null, null, null],
        ["d-same-task", 12, null, null, null, null],
        ["d-loose", 15, null, null, null, null],
        ["d-old", 12, "applied", "applied", 0, 90],
        ["d-gone-task", 16, null, null, null, null],
        ["d-empty-task", 17, null, null, null, null],
    ]);
    assert_eq!(rig.rows(&project.id, sessions), expected);

    let mirror = rig.index.mirrors.lock().unwrap().remove(0);
    let asked = rig.rows(
        &project.id,
        "SELECT agent_session_id, id, task_id FROM sessions WHERE agent_session_id IS NOT NULL ORDER BY rowid",
    );
    let documents = mirror.documents.iter().map(|document| {
        assert_eq!(document.pending, 0);
        json!([
            document.doc_id,
            document.preview_session_id,
            document.preview_task_id
        ])
    });
    assert_eq!(Value::from_iter(documents), asked);
    assert_eq!(
        (mirror.project_id, mirror.source_name, mirror.model_tag),
        (project.id, "Real".to_owned(), "small@384".to_owned())
    );
    assert_eq!(mirror.dimensions, 384.0);
}

async fn unavailable(rig: &Rig, seed: Value) -> String {
    let answer = rig
        .seeds
        .knowledge_graph_from_real_index(options(seed))
        .await;
    match answer.unwrap() {
        DevSeedKnowledgeGraphRealOutcome::DevSeedKnowledgeGraphRealUnavailable(answer) => {
            answer.unavailable
        }
        answer => panic!("{answer:?}"),
    }
}

#[tokio::test]
async fn copies_the_conversations_of_another_install() {
    let (install, source) = real_install();
    let rig = Rig::with(false, Some(real_app(&install, &source)));
    let project = rig.open("one");
    let nothing = unavailable(&rig, json!({})).await;
    assert_eq!(
        nothing,
        "The real project has no embedded index to mirror (semantic search may never have run there)"
    );
    chunks(&install, &source);
    let unknown = unavailable(&rig, json!({ "sourceProject": "Other" })).await;
    assert_eq!(
        unknown,
        "No real project matches \"Other\" (by id or name) in the real index.db"
    );
    let limited = unavailable(&rig, json!({ "documentLimit": 0 })).await;
    assert_eq!(
        limited,
        "The real project has no embedded conversations to mirror"
    );
    assert_eq!(rig.rows(&project.id, "SELECT id FROM tasks"), json!([]));

    let seed: DevSeedKnowledgeGraphRealOptions =
        options(json!({ "sourceProject": " rEAL ", "embeddingBacklog": 2 }));
    let seeded = rig
        .seeds
        .knowledge_graph_from_real_index(seed)
        .await
        .unwrap();
    let expected = json!({
        "sourceProject": "Real", "documents": 3, "chunks": 90, "tasks": 4, "dimensions": 384,
        "modelTag": "small@384", "pendingChunks": 7,
    });
    assert_eq!(serde_json::to_value(&seeded).unwrap(), expected);
    assert_eq!(
        rig.index.calls(),
        ["mirror", "build", "sweep", "dirty", "purge", "refresh"]
    );

    let tasks = "SELECT t.display_id, t.title, t.description, t.labels, w.role, t.archived_at IS NOT NULL, t.pr_number, t.pr_state
                 FROM tasks t JOIN swimlanes w ON w.id = t.swimlane_id ORDER BY t.display_id";
    let filler = "Mirrored from the real conversation index by the Test Harness.";
    let expected = json!([
        [5, "Shipped", filler, "[]", "done", 1, null, null],
        [7, "Quiet", "No conversation", "[]", "todo", 0, null, null],
        [
            12,
            "First",
            "What it is",
            r#"["bug"]"#,
            "todo",
            0,
            34,
            "merged"
        ],
        // It has no ticket there, so it comes after all that have one.
        [
            13,
            "Conversations with no task",
            filler,
            "[]",
            "todo",
            0,
            null,
            null
        ],
    ]);
    assert_eq!(rig.rows(&project.id, tasks), expected);
    let high_water = "SELECT value FROM project_meta WHERE key = 'display_id_high_water'";
    assert_eq!(rig.rows(&project.id, high_water), json!([["13"]]));

    let sessions =
        "SELECT s.agent_session_id, t.display_id, s.session_type, s.applied_model, s.applied_effort,
                           s.total_cost_usd, s.total_input_tokens, s.total_output_tokens, s.tool_call_count,
                           s.lines_added, s.lines_removed, s.files_changed
                    FROM sessions s JOIN tasks t ON t.id = s.task_id ORDER BY s.rowid";
    let expected = json!([
        [
            "d-new",
            5,
            "claude_agent",
            null,
            null,
            null,
            null,
            null,
            null,
            null,
            null,
            null
        ],
        [
            "d-loose",
            13,
            "claude_agent",
            null,
            null,
            null,
            null,
            null,
            null,
            null,
            null,
            null
        ],
        // What the whole task changed, on its first session.
        [
            "d-old",
            12,
            "codex_agent",
            "Opus",
            "high",
            1.5,
            10,
            0,
            3,
            10,
            1,
            5
        ],
        [
            null,
            7,
            "gemini_agent",
            "model",
            null,
            null,
            null,
            null,
            null,
            null,
            null,
            null
        ],
    ]);
    assert_eq!(rig.rows(&project.id, sessions), expected);

    let mirror = rig.index.mirrors.lock().unwrap().remove(0);
    let documents = mirror
        .documents
        .iter()
        .map(|document| (document.doc_id.as_str(), document.pending));
    assert_eq!(
        documents.collect::<Vec<_>>(),
        [("d-new", 1), ("d-loose", 1), ("d-old", 0)]
    );
    assert!(
        mirror
            .source_database
            .ends_with(&format!("{}.db", source.id))
    );

    // Without a name it is the project the checkout belongs to.
    let limited = options(json!({ "documentLimit": 1 }));
    let seeded = rig
        .seeds
        .knowledge_graph_from_real_index(limited)
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(&seeded).unwrap()["documents"], 1);
}

#[tokio::test]
async fn never_opens_the_daily_app() {
    let rig = Rig::new();
    rig.open("one");
    let nothing = unavailable(&rig, json!({})).await;
    assert_eq!(
        nothing,
        "No real parent project for this preview in the real index.db"
    );

    // A folder in the live one that is not there, so nothing could open even without the check.
    let settings = match Platform::current() {
        Platform::Windows => env::var("APPDATA").unwrap(),
        Platform::MacOs => format!("{}/Library/Application Support", env::var("HOME").unwrap()),
        Platform::Linux => format!("{}/.config", env::var("HOME").unwrap()),
    };
    let live = Path::new(&settings).join("kangentic").join("not-there");
    let real_app = RealApp {
        data_folder: text(&live),
        working_folder: text(rig.test.folder.path()),
    };
    let rig = Rig::with(false, Some(real_app));
    rig.open("one");
    let refused = rig
        .seeds
        .knowledge_graph_from_real_index(options(json!({})))
        .await;
    assert!(
        matches!(refused, Err(kangentic_devtools::seed::SeedError::Folder(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn finds_no_project_in_a_data_folder_with_no_index_and_makes_none_there() {
    let empty = tempfile::tempdir().unwrap();
    let real_app = RealApp {
        data_folder: text(empty.path()),
        working_folder: text(empty.path()),
    };
    let rig = Rig::with(false, Some(real_app));
    rig.open("one");
    assert_eq!(
        unavailable(&rig, json!({})).await,
        "No real parent project for this preview in the real index.db"
    );
    assert!(!empty.path().join("index.db").exists());
}

/// As in the original, which asks for the project on screen again after the copy.
#[tokio::test]
async fn builds_no_graph_once_the_project_is_closed_during_the_copy() {
    let (install, source) = real_install();
    chunks(&install, &source);
    let rig = Rig::with(false, Some(real_app(&install, &source)));
    rig.open("one");
    let app = Arc::clone(&rig.app);
    *rig.index.meanwhile.lock().unwrap() = Some(Box::new(move || {
        *app.project.lock().unwrap() = None;
    }));
    let seeded = rig
        .seeds
        .knowledge_graph_from_real_index(options(json!({})))
        .await;
    assert_eq!(
        serde_json::to_value(seeded.unwrap()).unwrap()["documents"],
        3
    );
    assert_eq!(rig.index.calls(), ["mirror"]);
}

/// A source that another version of the app wrote lacks what a query names. That is an error and not an
/// answer with less in it, and a read that fails leaves the board as it was.
#[tokio::test]
async fn says_which_part_of_another_install_could_not_be_read() {
    let (install, source) = real_install();
    chunks(&install, &source);
    let database = install.data.databases.project(&source.id).unwrap();
    let change = |sql: String| database.execute_batch(&sql).unwrap();
    let rig = Rig::with(false, Some(real_app(&install, &source)));
    let project = rig.open("one");
    let failure = async || {
        let answer = rig
            .seeds
            .knowledge_graph_from_real_index(options(json!({})))
            .await;
        format!("{:?}", answer.unwrap_err())
    };
    // What is read before the board is written, and then what is read after it.
    for (table, column, writes) in [
        ("memory_chunks", "ts_end", false),
        ("tasks", "description", false),
        ("sessions", "tool_call_count", false),
        ("sessions", "lines_added", true),
        ("tasks", "pr_state", true),
    ] {
        change(format!(
            "ALTER TABLE {table} RENAME COLUMN {column} TO moved"
        ));
        let error = failure().await;
        assert!(error.contains(column), "{column}: {error}");
        if !writes {
            assert_eq!(rig.rows(&project.id, "SELECT id FROM tasks"), json!([]));
        }
        change(format!(
            "ALTER TABLE {table} RENAME COLUMN moved TO {column}"
        ));
    }
    assert!(rig.index.calls().is_empty());

    // The clone's own database is one of an earlier version.
    let target = rig.test.data.databases.project(&project.id).unwrap();
    target
        .execute_batch("ALTER TABLE sessions RENAME COLUMN files_changed TO moved")
        .unwrap();
    drop(target);
    let error = failure().await;
    assert!(error.contains("files_changed"), "{error}");
}

#[tokio::test]
async fn leaves_the_numbers_of_the_tasks_when_they_cannot_all_be_taken_over() {
    let (install, source) = real_install();
    chunks(&install, &source);
    for (trigger, said) in [
        (
            "BEFORE UPDATE OF display_id ON tasks WHEN NEW.display_id < 0",
            "held aside",
        ),
        (
            "BEFORE INSERT ON project_meta WHEN NEW.value = '13'",
            "held counter",
        ),
    ] {
        let rig = Rig::with(false, Some(real_app(&install, &source)));
        let project = rig.open("one");
        let target = rig.test.data.databases.project(&project.id).unwrap();
        let sql = format!("CREATE TRIGGER held {trigger} BEGIN SELECT RAISE(ABORT, '{said}'); END");
        target.execute_batch(&sql).unwrap();
        drop(target);
        let answer = rig
            .seeds
            .knowledge_graph_from_real_index(options(json!({})))
            .await;
        let error = format!("{:?}", answer.unwrap_err());
        assert!(error.contains(said), "{error}");
        let numbers = "SELECT display_id FROM tasks ORDER BY display_id";
        assert_eq!(rig.rows(&project.id, numbers), json!([[1], [2], [3], [4]]));
        assert!(rig.index.calls().is_empty());
    }
}

#[tokio::test]
async fn seeds_no_graph_without_a_to_do_column_and_builds_none_once_the_project_is_closed() {
    let rig = Rig::new();
    let project = rig.open("one");
    let database = rig.test.data.databases.project(&project.id).unwrap();
    let todo = "SELECT id FROM swimlanes WHERE role = 'todo'";
    let lane = rows(&database, todo)[0][0].as_str().unwrap().to_owned();
    database
        .execute("UPDATE swimlanes SET role = NULL WHERE role = 'todo'", [])
        .unwrap();
    // The seed waits for the connection until nobody holds it.
    drop(database);
    let seed: DevSeedKnowledgeGraphOptions =
        options(json!({ "documents": 2, "chunksPerDocument": 2 }));
    let refused = rig.seeds.knowledge_graph(&seed).await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        "No To Do column to seed knowledge-graph tasks into"
    );
    let back = "UPDATE swimlanes SET role = 'todo' WHERE id = ?";
    let database = rig.test.data.databases.project(&project.id).unwrap();
    database.execute(back, [&lane]).unwrap();
    drop(database);

    let app = Arc::clone(&rig.app);
    *rig.index.meanwhile.lock().unwrap() = Some(Box::new(move || {
        *app.project.lock().unwrap() = None;
    }));
    rig.seeds.knowledge_graph(&seed).await.unwrap();
    assert_eq!(rig.index.calls(), ["write"]);
}

#[tokio::test]
async fn says_that_the_usage_could_not_be_kept() {
    let rig = Rig::new();
    let project = rig.test.add_project("one");
    let database = rig.test.data.databases.project(&project.id).unwrap();
    let trigger = "CREATE TRIGGER held BEFORE INSERT ON usage_history
                   BEGIN SELECT RAISE(ABORT, 'held history'); END";
    database.execute_batch(trigger).unwrap();
    drop(database);
    let refused = rig.seeds.usage_data(Number::from(5)).await.unwrap_err();
    let error = format!("{refused:?}");
    assert!(error.contains("held history"), "{error}");
    assert!(rig.index.turns.lock().unwrap().is_empty());
}

/// Gives every new row the same id, so that the second row of a table is refused.
struct OneId;

impl Stamps for OneId {
    fn now(&self) -> String {
        "2026-01-01T00:00:00.000Z".to_owned()
    }

    fn new_id(&self) -> String {
        "00000000-0000-4000-8000-000000000001".to_owned()
    }
}

#[test]
fn says_that_a_task_of_the_demo_could_not_be_kept() {
    let mut test = TestData::new();
    test.data.stamps = Arc::new(OneId);
    let rig = Rig::of(test, Arc::new(SystemFiles), false, None);
    let refused = rig
        .seeds
        .knowledge_graph_demo(&plan(&[planned(&rig, "twice")]));
    let error = format!("{:?}", refused.unwrap_err());
    assert!(
        error.contains("UNIQUE constraint failed: tasks.id"),
        "{error}"
    );
}

/// A file that cannot be removed is not taken for one that is gone already.
// runs-here: git is a closure here, which starts nothing.
#[tokio::test]
async fn gives_up_on_a_clone_whose_file_cannot_be_removed() {
    let log = Log::listen();
    let files = memory(&std::collections::BTreeMap::new());
    let rig = Rig::of(
        TestData::new(),
        Arc::clone(&files) as Arc<dyn Files>,
        false,
        None,
    );
    let platform = Platform::current();
    let root = rig.clones.root().unwrap();
    let clone = platform.join(&[&root, "project-1"]);
    let (held, gone) = (
        Arc::clone(&files),
        platform.join(&[&clone, "seed-1", "gone.ts"]),
    );
    // Held only from the last step of git on, so that the commits could still write it.
    let executor = move |request: HostExecRequest, _| {
        let ExecCommand::File { args, .. } = request.command else {
            panic!("a line of the shell")
        };
        if args[0] == "mv" {
            held.hold(&gone);
        }
        Box::pin(async { Ok(ExecOutput::default()) }) as _
    };
    rig.off_main.set_executor(Some(Arc::new(executor)));
    let refused = rig
        .seeds
        .git_changes(std::slice::from_ref(&clone))
        .await
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "No ephemeral preview repo to seed - open a project or an active task first"
    );
    let failed = log.holding("[DEV] Seed failed for ");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].starts_with("WARN"), "{failed:?}");
}

/// `Math.random()`: from 0 up to 1, all over that range. A seed that drew one number only would make one
/// kind of everything.
#[test]
fn draws_numbers_from_zero_up_to_one() {
    let drawn: Vec<f64> = (0..256).map(|_| SystemChance.next()).collect();
    assert!(drawn.iter().all(|number| (0.0..1.0).contains(number)));
    assert!(drawn.iter().any(|number| *number < 0.25));
    assert!(drawn.iter().any(|number| *number > 0.75));
}
