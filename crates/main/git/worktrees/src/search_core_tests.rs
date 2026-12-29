//! The recordings of `fixtures/recordings/search.ts`, and for the events the cases of
//! `tests/unit/search-everything-core.test.ts` and `stream-descriptor-release.test.ts`, over real databases in
//! a temp folder.

use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::ProjectAccess;
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;
use kangentic_git_core::error::PlainError;
use kangentic_port_fixtures::load;
use kangentic_shared_types::ValueLocation;
use serde::Deserialize;
use serde_json::json;

use super::*;
use crate::test_support::{FaultyDisk, TempFolder};

struct Folder(ValueLocation, String);

impl AgentPaths for Folder {
    fn location(&self) -> ValueLocation {
        self.0
    }
    fn shell_folder(&self) -> &str {
        &self.1
    }
    fn project_folder(&self) -> &str {
        &self.1
    }
    fn is_host_path(&self, _candidate: &str) -> bool {
        false
    }
    fn local_of_agent(&self, agent_path: &str) -> String {
        agent_path.to_owned()
    }
}

struct Fixture {
    folder: TempFolder,
    disk: FaultyDisk,
    parts: SearchParts,
}

impl Fixture {
    fn new() -> Self {
        let folder = TempFolder::new();
        let paths = AppPaths::new(&LaunchEnvironment {
            arguments: Vec::new(),
            data_dir: Some(folder.at("data")),
            app_data: Some(folder.at("settings")),
            home: folder.path(),
        })
        .unwrap();
        let disk = FaultyDisk::default();
        let databases = Databases::new(
            paths,
            Arc::new(LocalDisk),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        );
        let parts = SearchParts {
            databases: Arc::new(databases),
            disk: Arc::new(disk.clone()),
            platform: Platform::current(),
            agent_paths_of: Arc::new(|path, remote| match remote {
                None => Box::new(Folder(ValueLocation::Local, path.to_owned())),
                Some(remote) => Box::new(Folder(ValueLocation::Host, remote.path.clone())),
            }),
            events_path_of: Arc::new(|folder| Platform::current().join(&[folder, "events.jsonl"])),
            agent_name_of: Arc::new(|kind| {
                (kind == "claude_agent").then(|| "Claude Code".to_owned())
            }),
        };
        Self {
            folder,
            disk,
            parts,
        }
    }

    fn insert(&self, project: &str, statement: &str, values: impl rusqlite::Params) {
        let connection = self.parts.databases.project(project).unwrap();
        connection
            .execute_batch("PRAGMA foreign_keys = OFF")
            .unwrap();
        connection.execute(statement, values).unwrap();
    }

    fn add_task(
        &self,
        project: &str,
        id: &str,
        number: i64,
        title: &str,
        about: &str,
        archived: Option<&str>,
    ) {
        self.insert(
            project,
            "INSERT INTO tasks (id, display_id, title, description, archived_at, swimlane_id, position, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'lane', 0, '', '')",
            (id, number, title, about, archived),
        );
    }

    fn add_session(&self, project: &str, [id, task, kind, started, status]: [&str; 5]) {
        self.insert(
            project,
            "INSERT INTO sessions (id, task_id, session_type, started_at, status, command, cwd)
             VALUES (?1, ?2, ?3, ?4, ?5, '', '')",
            (id, task, kind, started, status),
        );
    }

    /// A project whose one task `t1` has a session `<id>-session` with these events.
    fn add_project_with_events(&self, id: &str, events: &str) -> Project {
        self.add_task(id, "t1", 1, "Some task", "", None);
        let session = format!("{id}-session");
        self.add_session(id, [&session, "t1", "claude_agent", "2026-05-01", "exited"]);
        self.write_events(id, &session, events);
        project(id, id, &self.folder.at(id), None)
    }

    fn write_events(&self, project: &str, session: &str, events: &str) {
        let file = format!("{project}/.kangentic/sessions/{session}/events.jsonl");
        self.folder.write(&file, events);
    }

    async fn search(&self, query: &str, projects: &[&Project]) -> Vec<SearchHit> {
        let input = SearchEverythingInput {
            query: query.to_owned(),
            projects: projects.iter().copied().cloned().collect(),
            ..SearchEverythingInput::default()
        };
        self.parts.run_search_everything(input).await.unwrap()
    }
}

fn project(id: &str, name: &str, path: &str, remote: Option<&Value>) -> Project {
    let project = json!({
        "id": id, "name": name, "path": path, "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0,
        "last_opened": "", "created_at": "", "remote": remote
    });
    serde_json::from_value(project).unwrap()
}

fn event(detail: &str) -> String {
    json!({ "ts": 1_717_000_000_000_i64, "type": "tool_start", "tool": "Bash", "detail": detail })
        .to_string()
}

/// The piece of text of each event that was found.
fn snippets(hits: &[SearchHit]) -> Vec<&str> {
    let of_event = |hit: &'_ SearchHit| matches!(hit, SearchHit::SessionEvent { .. });
    let events = hits.iter().filter(|hit| of_event(hit));
    events
        .map(|hit| match hit {
            SearchHit::SessionEvent { snippet, .. } => snippet.as_str(),
            _ => "",
        })
        .collect()
}

#[test]
fn a_snippet_is_cut_around_its_match() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "search-snippet") {
        let text: String = case.argument(0);
        let snippet = build_snippet(&text, case.argument(1), case.argument(2));
        case.assert_returns(&json!({
            "snippet": snippet.text, "matchStart": snippet.match_start, "matchEnd": snippet.match_end
        }));
    }
}

#[test]
fn a_match_is_found_in_any_case() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "search-match") {
        let (text, needle): (String, String) = (case.argument(0), case.argument(1));
        let found = find_first_match(&text, &needle);
        case.assert_returns(&found.map(|(start, end)| json!({ "start": start, "end": end })));
    }
}

type TaskRecord = (String, i64, String, String, Option<String>);

#[derive(Deserialize)]
struct SeededProject {
    id: String,
    name: String,
    path: String,
    remote: Option<Value>,
    #[serde(default)]
    tasks: Vec<TaskRecord>,
    #[serde(default)]
    backlog: Vec<(String, String, String, i64)>,
    #[serde(default)]
    sessions: Vec<[String; 5]>,
}

impl SeededProject {
    fn project(&self) -> Project {
        project(&self.id, &self.name, &self.path, self.remote.as_ref())
    }

    fn seed(&self, fixture: &Fixture) {
        for (id, number, title, description, archived) in &self.tasks {
            fixture.add_task(
                &self.id,
                id,
                *number,
                title,
                description,
                archived.as_deref(),
            );
        }
        for row in &self.backlog {
            let statement =
                "INSERT INTO backlog_tasks (id, title, description, position, created_at, updated_at)
                             VALUES (?1, ?2, ?3, ?4, '', '')";
            fixture.insert(&self.id, statement, (&row.0, &row.1, &row.2, row.3));
        }
        for row in &self.sessions {
            fixture.add_session(&self.id, row.each_ref().map(String::as_str));
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeededHit {
    chunk_id: Number,
    project_id: String,
    project_name: String,
    session_id: String,
    task_id: Option<String>,
    task_title: String,
    agent_name: String,
    role: String,
    turn_uuid: Option<String>,
    turn_ts: Option<Number>,
    snippet: String,
    match_start: Number,
    match_end: Number,
    score: Number,
    match_kind: SearchHitConversationMatchKind,
    match_count: Number,
}

impl From<SeededHit> for TranscriptSearchHit {
    fn from(hit: SeededHit) -> Self {
        Self {
            chunk_id: hit.chunk_id,
            project_id: hit.project_id,
            project_name: hit.project_name,
            session_id: hit.session_id,
            task_id: hit.task_id,
            task_title: hit.task_title,
            agent_name: hit.agent_name,
            role: hit.role,
            turn_uuid: hit.turn_uuid,
            turn_ts: hit.turn_ts,
            snippet: hit.snippet,
            match_start: hit.match_start,
            match_end: hit.match_end,
            score: hit.score,
            match_kind: hit.match_kind,
            match_count: hit.match_count,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scenario {
    query: String,
    projects: Vec<SeededProject>,
    #[serde(default)]
    include_project_hits: bool,
    findable: Option<Vec<SeededProject>>,
    conversation: Option<Vec<SeededHit>>,
}

type Asked = Arc<Mutex<Vec<ConversationSearchRequest>>>;

fn answering(
    asked: &Asked,
    answer: Result<Vec<TranscriptSearchHit>, Cause>,
) -> SearchConversations {
    let asked = Arc::clone(asked);
    Arc::new(move |request| {
        asked.lock().unwrap().push(request);
        let answer = answer.clone();
        Box::pin(async move { answer })
    })
}

#[tokio::test]
async fn finds_what_the_original_found() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "search-everything") {
        let scenario: Scenario = case.argument(0);
        let fixture = Fixture::new();
        for project in &scenario.projects {
            project.seed(&fixture);
        }
        let projects_of = |all: &[SeededProject]| all.iter().map(SeededProject::project).collect();
        let conversations = scenario.conversation.map(|hits| ConversationSearch {
            search: answering(
                &Asked::default(),
                Ok(hits.into_iter().map(Into::into).collect()),
            ),
            embed_wait_ms: None,
            task_id: None,
        });
        let input = SearchEverythingInput {
            query: scenario.query,
            projects: projects_of(&scenario.projects),
            include_project_hits: scenario.include_project_hits,
            projects_for_project_hits: scenario.findable.as_deref().map(projects_of),
            conversation_search: conversations,
        };
        // The recording has the keys of a hit in order of their names, because no hit is written as JSON.
        let hits = fixture.parts.run_search_everything(input).await.unwrap();
        let mut hits = serde_json::to_value(hits).unwrap();
        hits.sort_all_objects();
        case.assert_returns(&hits);
    }
}

#[tokio::test]
async fn finds_what_an_agent_did() {
    let fixture = Fixture::new();
    let alpha =
        fixture.add_project_with_events("alpha", &format!("{}\n", event("npm run frobnicate")));
    fixture.add_session(
        "alpha",
        ["newer", "gone", "some_other", "2026-05-02", "exited"],
    );
    fixture.write_events(
        "alpha",
        "newer",
        r#"{"ts":5,"type":"prompt","detail":"Frobnicate"}"#,
    );
    // A session with no events file is passed over.
    fixture.add_session(
        "alpha",
        ["bare", "t1", "claude_agent", "2026-05-03", "exited"],
    );
    let hits = fixture.search("frobnicate", &[&alpha]).await;
    let expected = json!([
        {
            "kind": "session_event", "projectId": "alpha", "projectName": "alpha", "taskId": "gone",
            "taskTitle": "(unknown task)", "sessionId": "newer", "agentName": "some_other", "eventTs": 5,
            "eventKey": "newer-5", "eventType": "prompt", "snippet": "Frobnicate", "matchStart": 0,
            "matchEnd": 10
        },
        {
            "kind": "session_event", "projectId": "alpha", "projectName": "alpha", "taskId": "t1",
            "taskTitle": "Some task", "sessionId": "alpha-session", "agentName": "Claude Code",
            "eventTs": 1_717_000_000_000_i64, "eventKey": "alpha-session-1717000000000",
            "eventType": "tool_start", "snippet": "Bash: npm run frobnicate", "matchStart": 14, "matchEnd": 24
        }
    ]);
    assert_eq!(serde_json::to_value(&hits).unwrap(), expected);
}

#[tokio::test]
async fn a_line_that_is_no_event_is_passed_over() {
    let fixture = Fixture::new();
    let mut lines: Vec<String> = [
        "null",
        "42",
        r#""needle""#,
        "[1,2]",
        "{ needle",
        "",
        r#"{"ts":1}"#,
    ]
    .map(str::to_owned)
    .into();
    // `JSON.parse` takes neither of these around it.
    lines.push(format!("\u{feff}{}", event("needle")));
    lines.push(format!("{}\u{a0}", event("needle")));
    lines.push(event("needle one"));
    // A hook cut this one inside an emoji.
    lines.push(r#"{"ts":1,"type":"a","tool":7,"detail":"needle \ud83d"}"#.to_owned());
    lines.push(event("needle three"));
    lines.push(r#"{"ts":1,"type":"a","tool":"needle four"}"#.to_owned());
    let alpha = fixture.add_project_with_events("alpha", &lines.join("\r\n"));
    let found = fixture.search("needle", &[&alpha]).await;
    assert_eq!(
        snippets(&found),
        [
            "Bash: needle one",
            "needle \u{fffd}",
            "Bash: needle three",
            "needle four"
        ]
    );
}

/// `readline` of Node 24 ends a line at these two as well, so an event with one in it is lost.
#[tokio::test]
async fn a_line_separator_inside_an_event_splits_it() {
    let fixture = Fixture::new();
    let lines = [
        event("needle \u{2028} lost"),
        event("needle \u{85} kept"),
        event("needle \u{2029} lost"),
    ];
    let alpha = fixture.add_project_with_events("alpha", &lines.join("\n"));
    let found = fixture.search("needle", &[&alpha]).await;
    assert_eq!(snippets(&found), ["Bash: needle \u{85} kept"]);
}

#[tokio::test]
async fn events_stop_at_their_cap() {
    let fixture = Fixture::new();
    let many = vec![event("needle"); 2_000].join("\n");
    let alpha = fixture.add_project_with_events("alpha", &many);
    fixture.add_session(
        "alpha",
        ["older", "t1", "claude_agent", "2026-04-01", "exited"],
    );
    fixture.write_events("alpha", "older", &event("needle"));
    fixture.add_task("alpha", "t2", 2, "The needle task", "", None);
    let found = fixture.search("needle", &[&alpha]).await;
    assert_eq!(snippets(&found).len(), 50);
    assert_eq!(found.len(), 51, "the task has room of its own");
    assert_eq!(
        fixture.disk.calls("open").len(),
        1,
        "the older session is not read"
    );
}

/// A bug of the original's, kept: the error of one file ends the scan of its project, although it means to pass
/// over the file.
#[tokio::test]
async fn a_file_that_fails_ends_the_events_of_its_project_alone() {
    let mut fixture = Fixture::new();
    let alpha = fixture.add_project_with_events("alpha", &event("needle"));
    fixture.add_session(
        "alpha",
        ["busy", "t1", "claude_agent", "2026-06-01", "exited"],
    );
    let beta = fixture.add_project_with_events("beta", &event("needle in beta"));
    let busy = Platform::current().join(&["busy", "events.jsonl"]);
    fixture.disk.fail_always("open", &busy, "EBUSY");
    let found = fixture.search("needle", &[&alpha, &beta]).await;
    assert_eq!(snippets(&found), ["Bash: needle in beta"]);

    // One that may not be read is no failure, where the system says so before it is opened.
    for code in ["EPERM", "ELOOP", "ENAMETOOLONG"] {
        fixture.disk.heal();
        fixture.disk.fail_always("open", &busy, code);
        for (platform, expected) in [
            (Platform::Linux, 1),
            (Platform::MacOs, 1),
            (Platform::Windows, 0),
        ] {
            fixture.parts.platform = platform;
            let found = fixture.search("needle", &[&alpha]).await;
            assert_eq!(snippets(&found).len(), expected, "{code} {platform:?}");
        }
    }
}

#[cfg(windows)]
#[tokio::test]
async fn a_network_share_out_of_reach_costs_only_its_own_events() {
    let fixture = Fixture::new();
    let alpha = fixture.add_project_with_events("alpha", &event("needle"));
    fixture.add_session(
        "alpha",
        ["away", "t1", "claude_agent", "2026-06-01", "exited"],
    );
    fixture
        .disk
        .fail_always("open", r"away\events.jsonl", "UNKNOWN");
    let found = fixture.search("needle", &[&alpha]).await;
    assert_eq!(snippets(&found), ["Bash: needle"]);
}

#[tokio::test]
async fn sessions_that_cannot_be_read_cost_only_their_events() {
    let fixture = Fixture::new();
    let alpha = fixture.add_project_with_events("alpha", &event("needle"));
    fixture.add_task("alpha", "t2", 2, "needle", "", None);
    let beta = fixture.add_project_with_events("beta", &event("needle in beta"));
    let drop_table = |table: &str| {
        let connection = fixture.parts.databases.project("alpha").unwrap();
        connection
            .execute_batch(&format!("PRAGMA foreign_keys = OFF; DROP TABLE {table}"))
            .unwrap();
    };
    drop_table("sessions");
    let found = fixture.search("needle", &[&alpha, &beta]).await;
    assert_eq!(found.len(), 2, "the task of alpha and the event of beta");
    assert_eq!(snippets(&found), ["Bash: needle in beta"]);

    drop_table("backlog_tasks");
    let input = SearchEverythingInput {
        query: "needle".to_owned(),
        projects: vec![alpha],
        ..SearchEverythingInput::default()
    };
    let failed = fixture.parts.run_search_everything(input).await;
    assert!(matches!(failed, Err(SearchError::Read(_))));
}

#[tokio::test]
async fn conversations_are_asked_for_once_and_may_fail() {
    let fixture = Fixture::new();
    let alpha = fixture.add_project_with_events("alpha", &event("needle"));
    let asked = Asked::default();
    let search = |embed_wait_ms, task_id: Option<&str>| {
        let input = SearchEverythingInput {
            query: " Needle ".to_owned(),
            projects: vec![alpha.clone()],
            conversation_search: Some(ConversationSearch {
                search: answering(&asked, Err(Arc::new(PlainError::new("no index")))),
                embed_wait_ms,
                task_id: task_id.map(str::to_owned),
            }),
            ..SearchEverythingInput::default()
        };
        fixture.parts.run_search_everything(input)
    };
    assert_eq!(
        snippets(&search(None, None).await.unwrap()),
        ["Bash: needle"]
    );
    search(Some(5_000), Some("t1")).await.unwrap();
    let request = ConversationSearchRequest {
        query: "Needle".to_owned(),
        projects: vec![alpha.clone()],
        limit: 20,
        task_id: None,
        embed_wait_ms: 400,
    };
    let of_task = ConversationSearchRequest {
        task_id: Some("t1".to_owned()),
        embed_wait_ms: 5_000,
        ..request.clone()
    };
    assert_eq!(*asked.lock().unwrap(), [request, of_task]);
}

/// Each project that is scanned at that moment may add one more, as in the original.
#[tokio::test]
async fn all_projects_share_the_cap_of_the_events() {
    let fixture = Fixture::new();
    let many = vec![event("needle"); 40].join("\n");
    let alpha = fixture.add_project_with_events("alpha", &many);
    let beta = fixture.add_project_with_events("beta", &many);
    let found = fixture.search("needle", &[&alpha, &beta]).await;
    let count = snippets(&found).len();
    assert!((50..=51).contains(&count), "{count}");
}

#[tokio::test]
async fn a_file_that_fails_partway_keeps_what_was_found_and_ends_its_project() {
    let fixture = Fixture::new();
    let padding = vec![event("nothing"); 2_000].join("\n");
    let events = format!(
        "{}\n{padding}\n{}",
        event("needle first"),
        event("needle last")
    );
    let alpha = fixture.add_project_with_events("alpha", &events);
    fixture.add_session(
        "alpha",
        ["older", "t1", "claude_agent", "2026-04-01", "exited"],
    );
    fixture.write_events("alpha", "older", &event("needle older"));
    let all = fixture.search("needle", &[&alpha]).await;
    assert_eq!(
        snippets(&all),
        [
            "Bash: needle first",
            "Bash: needle last",
            "Bash: needle older"
        ]
    );

    // The first piece is read, and the second is not.
    let (name, disk) = ("events.jsonl", fixture.disk.clone());
    fixture.disk.on("pread", name, || ());
    fixture.disk.on("pread", name, move || {
        disk.fail_always("pread", name, "EBUSY")
    });
    let found = fixture.search("needle", &[&alpha]).await;
    assert_eq!(snippets(&found), ["Bash: needle first"]);
}

/// What has no room left is not even asked for: these projects have no database that could answer.
#[tokio::test]
async fn a_project_without_room_is_not_read() {
    let fixture = Fixture::new();
    for number in 0..PER_KIND_CAP.task {
        let number = i64::try_from(number).unwrap();
        fixture.add_task("alpha", &format!("t{number}"), number, "needle", "", None);
    }
    let alpha = project("alpha", "alpha", &fixture.folder.at("alpha"), None);
    let beta = fixture.add_project_with_events("beta", &event("needle"));
    fixture.add_task("beta", "t2", 2, "needle", "", None);
    let found = fixture.search("needle", &[&alpha, &beta]).await;
    let tasks = found
        .iter()
        .filter(|hit| matches!(hit, SearchHit::Task { .. }));
    assert_eq!(tasks.count(), PER_KIND_CAP.task);

    let is_read = |session_event: usize| {
        let found = Mutex::new(Found {
            hits: Vec::new(),
            budget: Budget {
                session_event,
                ..PER_KIND_CAP
            },
        });
        let scanned = fixture
            .parts
            .push_session_event_hits(&beta, "needle", &found);
        scanned.unwrap();
        lock(&found).hits.len()
    };
    assert_eq!((is_read(1), is_read(0)), (1, 0));
}
