use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, SshCliPlace, SshRoot, WslCliPlace, place_identity,
};
use kangentic_agent_common::agent::host_files::{
    HostAnswer, HostCommandRequest, HostCommandResult, HostFileContent, HostFileWrite,
    HostFilesChanged, JsonPatchRequest, JsonPatchResult, PathPresence, PlaceFiles, SshPlaceFiles,
};
use kangentic_agent_common::agent::wsl_distro::{NetworkingMode, WslDistroFacts};
use kangentic_agent_launch::prompt::ExpiredConversationRecapSources;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::outside::Later;
use kangentic_database::Stamps;
use kangentic_db_repositories::{RepositoryError, SessionRepository};
use kangentic_port_fixtures::Case;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls};
use kangentic_shared_types::{
    ConversationGoneRefusal, Number, ResumeTranscriptFacts, SessionRecord, SessionStartReport,
    SessionUsage, StoredCliTarget, SuspendedBy,
};
use kangentic_transition_engine::agent::{
    Agent, Asked, BackgroundMove, ConversationProof, GoneConversation, ResumePromptDelivery,
    StatusFile,
};
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::resume::expired_recap_sources::{ExpiredRecapSources, GitRuns};
use kangentic_transition_engine::resume::resume_conversation_guard::{
    Lineage, LineageRecord, ResumeConversation, ResumeConversationVerdict,
    assess_resume_conversation_with_evidence, owed_prompt_of, resolve_resume_lineage,
};
use kangentic_transition_engine::resume::resume_cwd_migration::{
    ResumeFolders, migrate_resume_cwd_if_renamed,
};
use kangentic_transition_engine::resume::resume_id_reconcile::{
    RecordedConversation, ResumeTarget, background_session_holding_conversation,
    reconcile_resume_agent_session_id,
};
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_transition_engine::sessions::session_lifecycle::{
    BrowserHolds, QueuedFreshStartFate, QueuedRecordKind, SessionEnd, SessionRows,
    queued_record_kind,
};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::time::{Instant, sleep};

use super::cases;
use super::disk::RecordedFiles;
use super::harness::{Log, TestRows, Written, assert_written, select, wait_for};

/// The browser panes of a session, whose lanes never close.
struct StuckBrowser(Log);

impl BrowserHolds for StuckBrowser {
    fn destroy_lanes(&self, session_id: &str) -> Result<(), Caught> {
        self.0.push(json!(["lanes", session_id]));
        Err(Caught::named("Error", "the window does not close"))
    }

    fn clear_pane_reasons(&self, session_id: &str) {
        self.0.push(json!(["reasons", session_id]));
    }

    fn release_overrides(&self, session_id: &str) {
        self.0.push(json!(["overrides", session_id]));
    }
}

#[derive(Deserialize)]
struct Extra {
    exit_code: Option<Number>,
    exited_at: Option<String>,
}

fn change_record(
    rows: SessionRows<'_>,
    browser: &StuckBrowser,
    method: &str,
    values: &[Value],
) -> Result<bool, RepositoryError> {
    let text = |index: usize| values[index].as_str().unwrap();
    let by =
        |index: usize| -> SuspendedBy { serde_json::from_value(values[index].clone()).unwrap() };
    let record = || -> SessionRecord { serde_json::from_value(values[0].clone()).unwrap() };
    match method {
        "exit" => {
            let given = values.get(1).cloned();
            let clears = given
                .as_ref()
                .is_some_and(|extra| extra.get("agent_session_id").is_some());
            let extra: Option<Extra> = given.map(|extra| serde_json::from_value(extra).unwrap());
            let end = SessionEnd {
                exit_code: extra.as_ref().and_then(|extra| extra.exit_code),
                exited_at: extra.as_ref().and_then(|extra| extra.exited_at.as_deref()),
                clear_agent_session_id: clears,
            };
            rows.mark_exited(browser, text(0), end)
        }
        "suspend" => rows.mark_suspended(text(0), by(1)),
        "suspendQueued" => rows.suspend_queued(text(0), by(1)),
        "settle" => {
            let fate = match text(2) {
                "keep" => QueuedFreshStartFate::Keep,
                _ => QueuedFreshStartFate::End,
            };
            rows.settle_queued(browser, &record(), by(1), fate)
        }
        "endKept" => rows.end_kept_fresh_start(&record()),
        "retire" => rows.retire(text(0)),
        "promote" => rows.promote(text(0)),
        "recover" => rows.recover_stale_session_id(text(0), text(1), text(2)),
        other => panic!("no method {other}"),
    }
}

/// The sessions by their row number, with their columns in order.
fn session_rows(connection: &Connection) -> BTreeMap<i64, BTreeMap<String, Value>> {
    let mut statement = connection
        .prepare("SELECT rowid AS row_number, * FROM sessions")
        .unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let value = |index: usize| -> rusqlite::Result<Value> {
            use rusqlite::types::ValueRef;
            Ok(match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Real(number) => json!(number),
                ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                ValueRef::Blob(bytes) => json!(bytes),
            })
        };
        let columns = columns.iter().enumerate().skip(1);
        let columns = columns.map(|(index, column)| Ok((column.clone(), value(index)?)));
        Ok((row.get(0)?, columns.collect::<rusqlite::Result<_>>()?))
    });
    rows.unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

#[test]
fn takes_a_session_record_from_state_to_state() {
    for case in cases("session-lifecycle") {
        let calls: Vec<Vec<Value>> = case.argument(0);
        let (setup, calls) = calls.split_first().unwrap();
        let statements: Vec<String> = setup[1..]
            .iter()
            .map(|statement| statement.as_str().unwrap().to_owned())
            .collect();
        let database = TestRows::with_rows(&statements);
        let rows: Rc<dyn ProjectRows> = database;
        let browser = StuckBrowser(Log::default());
        let mut left = Vec::new();
        for call in calls {
            let method = call[0].as_str().unwrap();
            let change = |connection: &Connection, stamps: &dyn Stamps| {
                let before = session_rows(connection);
                let sessions = SessionRepository::new(connection, stamps);
                let rows = SessionRows {
                    sessions: &sessions,
                    stamps,
                };
                let answer = change_record(rows, &browser, method, &call[1..])?;
                let mut changed = Vec::new();
                for (number, mut columns) in session_rows(connection) {
                    columns.retain(|column, value| before[&number][column] != *value);
                    if !columns.is_empty() {
                        changed.push(json!([number, columns]));
                    }
                }
                Ok((answer, changed))
            };
            let (answer, changed) = rows.read(change).unwrap();
            // Only a session that ends here gives its panes back.
            let let_go = browser.0.take();
            if matches!(method, "exit" | "settle")
                && json!(changed).to_string().contains("\"exited\"")
            {
                let id = call[1].get("id").unwrap_or(&call[1]);
                let expected = ["lanes", "reasons", "overrides"].map(|what| json!([what, id]));
                assert_eq!(let_go, expected);
            } else {
                assert!(let_go.is_empty());
            }
            let mut entry = Map::new();
            entry.insert("answer".to_owned(), json!(answer));
            if !changed.is_empty() {
                entry.insert("changed".to_owned(), json!({ "sessions": changed }));
            }
            left.push(entry);
        }
        case.assert_returns(&left);
    }
    for case in cases("queued-record-kind") {
        case.assert_returns(&match queued_record_kind(&case.argument(0)) {
            QueuedRecordKind::Resume => "resume",
            QueuedRecordKind::FreshStart => "fresh-start",
            QueuedRecordKind::Unnamed => "unnamed",
        });
    }
}

/// One task with one session in the given state.
fn one_session(status: &str) -> Rc<TestRows> {
    TestRows::with_rows(&[
        "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at) SELECT 'task-12345678', '', id, 0, '', '' FROM swimlanes LIMIT 1".to_owned(),
        format!("INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, status) VALUES ('record-12345678', 'task-12345678', 'claude_agent', '', '', '', '{status}')"),
    ])
}

fn with_sessions<Answer>(
    rows: &Rc<TestRows>,
    work: impl FnOnce(SessionRows<'_>) -> Answer,
) -> Answer {
    let rows: Rc<dyn ProjectRows> = rows.clone();
    let mut work = Some(work);
    rows.read(|connection, stamps| {
        let sessions = SessionRepository::new(connection, stamps);
        let work = work.take().unwrap();
        Ok(work(SessionRows {
            sessions: &sessions,
            stamps,
        }))
    })
    .unwrap()
}

#[test]
fn says_which_conversation_a_session_is_now_known_by() {
    let written = Written::listen();
    let rows = one_session("running");
    let report = |id: &str| {
        with_sessions(&rows, |sessions| {
            sessions.recover_stale_session_id("record-12345678", "task-12345678", id)
        })
        .unwrap()
    };
    assert!(report("first-conversation"));
    assert_written(
        &written.take(),
        "INFO [SESSION_LIFECYCLE] Captured agent session ID for task task-123: first-co",
    );
    assert!(report("second-conversation"));
    assert_written(
        &written.take(),
        "INFO [SESSION_LIFECYCLE] Stale ID recovery: task task-123 expected agent_session_id=first-co but agent reported second-c. Updating DB.",
    );
    assert!(!report("second-conversation"));
    assert!(written.take().is_empty());
}

#[test]
fn a_session_whose_new_state_cannot_be_written_stays_as_it_was_and_keeps_its_panes() {
    const REFUSE: &str = "CREATE TRIGGER refuse BEFORE UPDATE ON sessions \
        BEGIN SELECT RAISE(ABORT, 'the disk refuses'); END";
    let status = |rows: &TestRows| select(rows, "SELECT status FROM sessions")[0]["status"].clone();

    let running = one_session("running");
    running.execute(REFUSE);
    let browser = StuckBrowser(Log::default());
    let ended = with_sessions(&running, |sessions| {
        sessions.mark_exited(&browser, "record-12345678", SessionEnd::default())
    });
    assert!(ended.is_err());
    assert_eq!(status(&running), json!("running"));
    assert!(browser.0.take().is_empty());

    let waiting = one_session("queued");
    waiting.execute(REFUSE);
    let promoted = with_sessions(&waiting, |sessions| sessions.promote("record-12345678"));
    assert!(promoted.is_err());
    assert_eq!(status(&waiting), json!("queued"));
}

#[test]
fn a_pane_that_does_not_close_is_written_down_and_the_session_still_ends() {
    let written = Written::listen();
    let rows = one_session("running");
    let browser = StuckBrowser(Log::default());
    let ended = with_sessions(&rows, |sessions| {
        sessions.mark_exited(&browser, "record-12345678", SessionEnd::default())
    });
    assert!(ended.unwrap());
    let lines = written.take();
    assert_written(
        &lines,
        "WARN [browser-lane] Could not close lanes for session record-1: %",
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("the window does not close"))
    );
    assert_eq!(browser.0.take().len(), 3);
}

const PROJECT: &str = "/projects/app";
const CWD: &str = "/projects/app/tree";

/// A host nothing is asked of here.
struct SilentHost;

impl SshPlaceFiles for SilentHost {
    fn read_file<'a>(&'a self, _: &'a str) -> HostAnswer<'a, HostFileContent> {
        unreachable!()
    }
    fn json_patch(&self, _: JsonPatchRequest) -> HostAnswer<'_, JsonPatchResult> {
        unreachable!()
    }
    fn write_files(&self, _: Vec<HostFileWrite>) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!()
    }
    fn remove_files(
        &self,
        _: Vec<String>,
        _: Option<indexmap::IndexMap<String, String>>,
    ) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!()
    }
    fn path_presence(&self, _: Vec<String>) -> HostAnswer<'_, Vec<PathPresence>> {
        unreachable!()
    }
    fn run_command(&self, _: HostCommandRequest) -> HostAnswer<'_, HostCommandResult> {
        unreachable!()
    }
    fn is_command_not_started(&self, _: &str) -> bool {
        unreachable!()
    }
}

/// The places of `resumes.ts`.
fn place_of(name: &str) -> CliPlace {
    let text = str::to_owned;
    let ssh = |host: &str, has_files: bool| {
        CliPlace::Ssh(SshCliPlace {
            host_id: text(host),
            home: text("/home/dev"),
            shell_name: text("bash"),
            local_home: text("/mirror/home"),
            roots: vec![SshRoot {
                local: text("/mirror/app"),
                host: text("/srv/app"),
            }],
            linux_cli_path: Some(text("claude")),
            files: has_files.then(|| PlaceFiles(Arc::new(SilentHost))),
        })
    };
    match name {
        "wsl" => CliPlace::Wsl(WslCliPlace {
            distro: text("Ubuntu"),
            facts: WslDistroFacts {
                distro: text("Ubuntu"),
                home_linux: text("/home/dev"),
                home_unc: text(r"\\wsl.localhost\Ubuntu\home\dev"),
                unc_root: text(r"\\wsl.localhost\Ubuntu"),
                interactive_path: text("/usr/bin"),
                env: indexmap::IndexMap::new(),
                networking_mode: NetworkingMode::Nat,
            },
            linux_cli_path: Some(text("/usr/bin/claude")),
        }),
        "ssh" => ssh("host-1", false),
        "ssh-files" => ssh("host-1", true),
        "ssh-other" => ssh("host-2", true),
        other => panic!("no place {other}"),
    }
}

fn identity_of(place: Option<&CliPlace>) -> Option<String> {
    place.map(place_identity)
}

fn no_answer<Answer>() -> Result<Answer, Caught> {
    Err(Caught::named("Error", "no answer"))
}

fn disk_of(case: &Case, platform: Platform) -> SessionDisk {
    SessionDisk {
        files: Arc::new(RecordedFiles::of(case.files())),
        platform,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MovingFacts {
    reads_status: bool,
    reads_starts: bool,
    confirms: Value,
    located: Option<String>,
    stops: Value,
    resolves: Option<String>,
}

struct MovingAgent {
    facts: MovingFacts,
    log: Log,
}

const THROWS: &str = "throws";

impl StatusFile for MovingAgent {
    fn parse_status(&self, status: &str) -> Option<SessionUsage> {
        serde_json::from_str(status).ok()
    }

    fn reads_session_starts(&self) -> bool {
        self.facts.reads_starts
    }

    fn parse_session_start(&self, hook_context: &str) -> Option<SessionStartReport> {
        serde_json::from_str(hook_context).ok()
    }

    fn confirms_background_move<'a>(
        &'a self,
        moved: BackgroundMove<'a>,
    ) -> Option<Asked<'a, bool>> {
        if self.facts.confirms.is_null() {
            return None;
        }
        Some(Box::pin(async move {
            let target = moved
                .cli_target
                .map(|target| serde_json::to_string(target).unwrap());
            let (from, to) = (moved.from_agent_session_id, moved.to_agent_session_id);
            self.log
                .push(json!(["confirm", moved.cwd, from, to, target]));
            match self.facts.confirms.as_array() {
                Some(confirmed) => Ok(confirmed.contains(&json!(to))),
                None => no_answer(),
            }
        }))
    }
}

impl Agent for MovingAgent {
    fn types_fresh_prompt(&self) -> bool {
        false
    }

    fn stated_permission_mode_wins_on_resume(&self) -> bool {
        false
    }

    fn resume_keeps_session_model(&self) -> bool {
        false
    }

    fn can_verify_slash_submission(&self) -> bool {
        true
    }

    fn can_escalate_on_verification_failure(&self) -> bool {
        true
    }

    fn locate_resume_history_file<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, Option<String>>> {
        None
    }

    fn on_project_relocated<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, ()>> {
        None
    }

    fn prove_conversation_gone<'a>(
        &'a self,
        _: kangentic_transition_engine::agent::GoneConversation<'a>,
    ) -> Option<
        kangentic_transition_engine::agent::Asked<
            'a,
            kangentic_transition_engine::agent::ConversationProof,
        >,
    > {
        None
    }

    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        ResumePromptDelivery::CommandLine
    }

    fn status_file(&self) -> Option<&dyn StatusFile> {
        self.facts.reads_status.then_some(self as &dyn StatusFile)
    }

    fn stops_background_sessions(&self) -> bool {
        !self.facts.stops.is_null()
    }

    fn resolve_resumable_session_id<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, String>> {
        let resolved = self.facts.resolves.clone()?;
        Some(Box::pin(async move {
            self.log.push(json!([
                "resolve",
                agent_session_id,
                cwd,
                identity_of(place)
            ]));
            if resolved == THROWS {
                no_answer()
            } else {
                Ok(resolved)
            }
        }))
    }

    fn locate_session_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
        reported_path: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        Box::pin(async move {
            let asked = json!([
                "locate",
                agent_session_id,
                cwd,
                identity_of(place),
                reported_path
            ]);
            self.log.push(asked);
            match &self.facts.located {
                Some(located) if located == THROWS => no_answer(),
                located => Ok(located.clone()),
            }
        })
    }
}

/// A database whose changes are noted, and may fail.
struct NotedRows {
    rows: Rc<TestRows>,
    fails: bool,
    log: Log,
}

impl ProjectRows for NotedRows {
    fn with(
        &self,
        work: &mut dyn FnMut(&Connection, &dyn Stamps) -> Result<(), RepositoryError>,
    ) -> Result<(), RepositoryError> {
        self.rows.with(&mut |connection, stamps| {
            work(connection, stamps)?;
            let sql = "SELECT id, agent_session_id FROM sessions";
            let written = connection.query_row(sql, [], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            self.log.push(json!(["write", written.0, written.1]));
            Ok(())
        })?;
        if self.fails {
            return Err(RepositoryError::Failed("database is locked".to_owned()));
        }
        Ok(())
    }
}

#[test]
fn resumes_the_conversation_an_agent_moved_to() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        agent: MovingFacts,
        record_id: Option<String>,
        stored: Option<String>,
        cwd: Option<String>,
        project_path: Option<String>,
        database: Option<String>,
        place: Option<String>,
        cli_path: Option<String>,
    }
    let written = Written::listen();
    for case in cases("resume-id") {
        let input: Input = case.argument(0);
        let log = Log::default();
        let stops = input.agent.stops.clone();
        let agent = MovingAgent {
            facts: input.agent,
            log: log.clone(),
        };
        let statements = [
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at) SELECT 'task-1', '', id, 0, '', '' FROM swimlanes LIMIT 1".to_owned(),
            "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at) VALUES ('record-1', 'task-1', 'claude_agent', '', '', '')".to_owned(),
        ];
        let rows = input.database.map(|database| -> Rc<dyn ProjectRows> {
            Rc::new(NotedRows {
                rows: TestRows::with_rows(&statements),
                fails: database == "fails",
                log: log.clone(),
            })
        });
        let stop_log = log.clone();
        let stop = move |agent_session_id: &str, cli_path: &str| {
            stop_log.push(json!(["stop", agent_session_id, cli_path]));
            let stopped = stops.as_bool();
            async move { stopped.map_or_else(no_answer, Ok) }.boxed_local()
        };
        let place = input.place.as_deref().map(place_of);
        let answer = wait_for(reconcile_resume_agent_session_id(ResumeTarget {
            agent: &agent,
            disk: &disk_of(&case, Platform::Linux),
            record_id: input.record_id.as_deref(),
            stored_agent_session_id: input.stored.as_deref(),
            cwd: input.cwd.as_deref(),
            project_path: input.project_path.as_deref(),
            rows: rows.as_ref(),
            place: place.as_ref(),
            cli_path: input.cli_path.as_deref(),
            stop_background_session: &stop,
        }));
        case.assert_returns(&json!({ "answer": answer, "asked": log.take() }));
    }
    // Why a resume goes on with another id than the stored one, or does not, is only in the log.
    let lines = written.take();
    let reconcile = "[SESSION_LIFECYCLE] Resume-time reconcile";
    let target = "[SESSION_LIFECYCLE] Resume target";
    for line in [
        format!("WARN {reconcile} failed for record record-1: %"),
        format!("WARN {target} check failed for 11111111: %"),
        format!(
            "INFO {reconcile}: record record-1's status file last reported 22222222, but no SessionStart moved the conversation there. Keeping the stored id."
        ),
        format!(
            "INFO {reconcile}: record record-1's status file last reported 22222222, a background copy of the conversation. Keeping the stored id."
        ),
        format!(
            "INFO {reconcile}: record record-1 stored agent_session_id=11111111 but its status file last reported 22222222 (mid-session fork, e.g. /clear). Resuming the reported id."
        ),
        format!(
            "INFO {target}: no background session holding 33333333 was stopped. Resuming it anyway."
        ),
        format!(
            "INFO {target}: 33333333 moved into a background session and took no turn there, so it resumes as 11111111, the conversation it continued."
        ),
        format!(
            "INFO {target}: record record-1 stored 11111111, which moved into the background session 33333333. Following the move."
        ),
    ] {
        assert_written(&lines, &line);
    }
}

struct RenamedAgent {
    facts: Value,
    log: Log,
}

impl RenamedAgent {
    fn locate<'a>(
        &'a self,
        step: &'a str,
        located: &'a Value,
        (id, cwd, place): (&'a str, &'a str, Option<&'a CliPlace>),
    ) -> Asked<'a, Option<String>> {
        Box::pin(async move {
            self.log.push(json!([step, id, cwd, identity_of(place)]));
            match located.as_str() {
                Some(THROWS) => no_answer(),
                located => Ok(located.map(str::to_owned)),
            }
        })
    }
}

impl Agent for RenamedAgent {
    fn types_fresh_prompt(&self) -> bool {
        false
    }

    fn stated_permission_mode_wins_on_resume(&self) -> bool {
        false
    }

    fn resume_keeps_session_model(&self) -> bool {
        false
    }

    fn can_verify_slash_submission(&self) -> bool {
        true
    }

    fn can_escalate_on_verification_failure(&self) -> bool {
        true
    }

    fn stops_background_sessions(&self) -> bool {
        false
    }

    fn resolve_resumable_session_id<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, String>> {
        None
    }

    fn prove_conversation_gone<'a>(
        &'a self,
        _: kangentic_transition_engine::agent::GoneConversation<'a>,
    ) -> Option<
        kangentic_transition_engine::agent::Asked<
            'a,
            kangentic_transition_engine::agent::ConversationProof,
        >,
    > {
        None
    }

    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        ResumePromptDelivery::CommandLine
    }

    fn locate_session_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
        reported_path: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        assert_eq!(reported_path, None);
        self.locate(
            "locate",
            &self.facts["located"],
            (agent_session_id, cwd, place),
        )
    }

    fn locate_resume_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, Option<String>>> {
        let located = self.facts.get("locatesForResume")?;
        Some(self.locate(
            "locate for a resume",
            located,
            (agent_session_id, cwd, place),
        ))
    }

    fn on_project_relocated<'a>(
        &'a self,
        old_path: &'a str,
        new_path: &'a str,
    ) -> Option<Asked<'a, ()>> {
        let relocates = self.facts.get("relocates")?;
        Some(Box::pin(async move {
            self.log.push(json!(["relocate", old_path, new_path]));
            if relocates == THROWS {
                no_answer()
            } else {
                Ok(())
            }
        }))
    }
}

#[test]
fn takes_a_conversation_along_to_the_new_name_of_its_folder() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        agent: Value,
        agent_session_id: Option<String>,
        old_cwd: Option<String>,
        new_cwd: String,
        project_path: Option<String>,
        place: Option<String>,
    }
    for (name, platform) in [
        ("resume-folder", Platform::Linux),
        ("resume-folder-on-windows", Platform::Windows),
    ] {
        for case in cases(name) {
            let input: Input = case.argument(0);
            let agent = RenamedAgent {
                facts: input.agent,
                log: Log::default(),
            };
            let place = input.place.as_deref().map(place_of);
            wait_for(migrate_resume_cwd_if_renamed(ResumeFolders {
                agent: &agent,
                platform,
                agent_session_id: input.agent_session_id.as_deref(),
                old_cwd: input.old_cwd.as_deref(),
                new_cwd: &input.new_cwd,
                project_path: input.project_path.as_deref(),
                place: place.as_ref(),
            }));
            case.assert_returns(&agent.log.take());
        }
    }
}

#[test]
fn finds_the_background_session_of_a_conversation() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        agent: MovingFacts,
        agent_session_id: String,
        cwd: Option<String>,
        place: Option<String>,
    }
    for case in cases("background-session") {
        let input: Input = case.argument(0);
        let agent = MovingAgent {
            facts: input.agent,
            log: Log::default(),
        };
        let place = input.place.as_deref().map(place_of);
        let target: Option<StoredCliTarget> = place
            .as_ref()
            .map(kangentic_agent_common::agent::cli::cli_target::to_stored_cli_target);
        let answer = wait_for(background_session_holding_conversation(
            RecordedConversation {
                agent: &agent,
                disk: &disk_of(&case, Platform::Linux),
                project_path: PROJECT,
                record_id: "record-1",
                agent_session_id: &input.agent_session_id,
                cwd: input.cwd.as_deref(),
                cli_target: target.as_ref(),
            },
        ));
        let story = answer.map(|answer| json!({ "answer": answer, "asked": agent.log.take() }));
        case.assert_result(&story.map_err(|error| error.error().message.clone()));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GuardFacts {
    reads_status: Option<bool>,
    gone: Option<Value>,
    #[serde(default)]
    gone_without_path: bool,
    gone_on_host: Option<Value>,
    facts: Option<Value>,
}

struct GuardAgent {
    facts: GuardFacts,
    log: Log,
}

impl StatusFile for GuardAgent {
    fn parse_session_start(&self, _: &str) -> Option<kangentic_shared_types::SessionStartReport> {
        None
    }

    fn confirms_background_move<'a>(
        &'a self,
        _: kangentic_transition_engine::agent::BackgroundMove<'a>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, bool>> {
        None
    }

    fn parse_status(&self, status: &str) -> Option<SessionUsage> {
        serde_json::from_str(status).ok()
    }
}

impl Agent for GuardAgent {
    fn types_fresh_prompt(&self) -> bool {
        false
    }

    fn stated_permission_mode_wins_on_resume(&self) -> bool {
        false
    }

    fn resume_keeps_session_model(&self) -> bool {
        false
    }

    fn can_verify_slash_submission(&self) -> bool {
        true
    }

    fn can_escalate_on_verification_failure(&self) -> bool {
        true
    }

    fn stops_background_sessions(&self) -> bool {
        false
    }

    fn resolve_resumable_session_id<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, String>> {
        None
    }

    fn locate_resume_history_file<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a kangentic_agent_common::agent::cli::cli_target::CliPlace>,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, Option<String>>> {
        None
    }

    fn on_project_relocated<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> Option<kangentic_transition_engine::agent::Asked<'a, ()>> {
        None
    }

    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        ResumePromptDelivery::CommandLine
    }

    fn status_file(&self) -> Option<&dyn StatusFile> {
        (self.facts.reads_status != Some(false)).then_some(self as &dyn StatusFile)
    }

    fn locate_session_history_file<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliPlace>,
        _: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        unreachable!()
    }

    fn prove_conversation_gone<'a>(
        &'a self,
        of: GoneConversation<'a>,
    ) -> Option<Asked<'a, ConversationProof>> {
        let gone = self.facts.gone.clone()?;
        Some(Box::pin(async move {
            let (id, paths, place) = (
                of.agent_session_id,
                of.reported_paths,
                identity_of(of.place),
            );
            self.log.push(json!(["gone", id, paths, of.cwd, place]));
            if gone == THROWS {
                return no_answer();
            }
            let refused_by = gone.get("refusedBy").map(|step| {
                serde_json::from_value::<ConversationGoneRefusal>(step.clone()).unwrap()
            });
            let is_gone = gone.get("gone").unwrap_or(&gone) == true;
            Ok(if is_gone {
                ConversationProof::Gone
            } else {
                ConversationProof::NotProven(refused_by)
            })
        }))
    }

    fn proves_conversation_gone_without_reported_path(&self) -> bool {
        self.facts.gone_without_path
    }

    fn prove_conversation_gone_on_host<'a>(
        &'a self,
        agent_session_id: &'a str,
        reported_host_paths: &'a [String],
        place: &'a SshCliPlace,
    ) -> Option<Asked<'a, bool>> {
        let gone = self.facts.gone_on_host.clone()?;
        Some(Box::pin(async move {
            let place = place_identity(&CliPlace::Ssh(place.clone()));
            let asked = json!(["gone on host", agent_session_id, reported_host_paths, place]);
            self.log.push(asked);
            gone.as_bool().map_or_else(no_answer, Ok)
        }))
    }

    fn describe_resume_transcript<'a>(
        &'a self,
        transcript_path: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, ResumeTranscriptFacts>> {
        let facts = self.facts.facts.clone()?;
        Some(Box::pin(async move {
            self.log
                .push(json!(["facts", transcript_path, cwd, identity_of(place)]));
            serde_json::from_value(facts).or_else(|_| no_answer())
        }))
    }
}

/// A text is a session whose row is gone.
fn lineage_record(value: Value) -> LineageRecord {
    match value {
        Value::String(id) => LineageRecord::FolderOnly(id),
        row => LineageRecord::Row(Box::new(serde_json::from_value(row).unwrap())),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GuardInput {
    agent: GuardFacts,
    records: Vec<Value>,
    agent_session_id: String,
    project_path: Option<String>,
    resume_from_cwd: Option<String>,
}

#[test]
fn gives_up_a_conversation_only_on_proof() {
    let written = Written::listen();
    for (fixture, platform) in [
        ("resume-guard", Platform::Linux),
        ("resume-guard-on-windows", Platform::Windows),
    ] {
        for case in cases(fixture) {
            let input: GuardInput = case.argument(0);
            // Left out, or a place, or `null` for this computer.
            let place = case.raw_argument(0).unwrap().get("place");
            let place = place.map(|place| place.as_str().map(place_of));
            let log = Log::default();
            let agent = GuardAgent {
                facts: input.agent,
                log: log.clone(),
            };
            let disk = disk_of(&case, platform);
            let records: Vec<_> = input.records.into_iter().map(lineage_record).collect();
            let resume = ResumeConversation {
                agent: &agent,
                disk: &disk,
                agent_session_id: &input.agent_session_id,
                records: &records,
                cwd: CWD,
                project_path: input.project_path.as_deref(),
                place: place.as_ref().map(Option::as_ref),
                resume_from_cwd: input.resume_from_cwd.as_deref(),
            };
            let assessment = wait_for(assess_resume_conversation_with_evidence(resume));
            let asked = log.take();
            let lineage = Lineage {
                agent: &agent,
                disk: &disk,
                agent_session_id: &input.agent_session_id,
                records: &records,
                project_path: input.project_path.as_deref().unwrap_or_default(),
            };
            case.assert_returns(&json!({
                "assessment": assessment,
                "asked": asked,
                "hadTurns": wait_for(lineage.had_turns()),
                "transcriptsMissing": wait_for(lineage.transcripts_are_missing()),
                "owedPrompt": owed_prompt_of(&records),
            }));
        }
    }
    // A look that fails keeps the conversation, and only the log says that it failed.
    let lines = written.take();
    for line in [
        "WARN [SESSION_LIFECYCLE] Host conversation-gone probe failed for %",
        "WARN [SESSION_LIFECYCLE] Conversation-gone probe failed for %",
        "WARN [SESSION_LIFECYCLE] Resume conversation probe failed for record %",
    ] {
        assert_written(&lines, line);
    }
}

/// The recorder's disk answers every look. In the original's own test for this (`resume-conversation-guard.test.ts`,
/// "resumes when the file cannot be read for any reason but ENOENT") a refused look leaves it unknown.
#[test]
fn keeps_a_conversation_whose_file_cannot_be_looked_at() {
    let transcript = "/home/dev/a.jsonl";
    let usage = json!({
        "contextWindow": {
            "usedPercentage": 0, "usedTokens": 0, "cacheTokens": 0,
            "totalInputTokens": 0, "totalOutputTokens": 0, "contextWindowSize": 0,
        },
        "cost": { "totalCostUsd": 0, "totalDurationMs": 0 },
        "model": { "id": "", "displayName": "" },
        "transcriptPath": transcript,
    });
    let status = format!("{PROJECT}/.kangentic/sessions/record-1/status.json");
    let files = BTreeMap::from([(status, usage.to_string())]);
    let agent = GuardAgent {
        facts: serde_json::from_value(json!({ "gone": true })).unwrap(),
        log: Log::default(),
    };
    let records = [LineageRecord::FolderOnly("record-1".to_owned())];
    for (refused, verdict) in [
        (None, ResumeConversationVerdict::NeverStarted),
        (
            Some(ErrorKind::PermissionDenied),
            ResumeConversationVerdict::Unknown,
        ),
    ] {
        let files = RecordedFiles::of(&files);
        let disk = SessionDisk {
            files: Arc::new(match refused {
                Some(kind) => files.refuse(transcript, kind),
                None => files,
            }),
            platform: Platform::Linux,
        };
        let assessed = wait_for(assess_resume_conversation_with_evidence(
            ResumeConversation {
                agent: &agent,
                disk: &disk,
                agent_session_id: "conversation-1",
                records: &records,
                cwd: CWD,
                project_path: Some(PROJECT),
                place: None,
                resume_from_cwd: None,
            },
        ));
        assert_eq!(assessed.verdict, verdict);
    }
}

#[test]
fn collects_the_sessions_of_a_conversation() {
    for case in cases("resume-lineage") {
        let (records, retiring): (Vec<SessionRecord>, Option<String>) =
            (case.argument(0), case.argument(1));
        let resumed: String = case.argument(2);
        let found = resolve_resume_lineage(&records, retiring.as_deref(), &resumed);
        let lineage = found.lineage.iter().map(|record| match record {
            LineageRecord::Row(row) => json!(row),
            LineageRecord::FolderOnly(id) => json!(id),
        });
        case.assert_returns(&json!({
            "lineage": lineage.collect::<Vec<_>>(),
            "lastActiveAt": found.last_active_at,
        }));
    }
}

/// Answers after a while, and notes what it was asked.
#[derive(Clone, Default)]
struct Slow {
    after: Duration,
    read: Option<String>,
    fails: bool,
    asked: Arc<Mutex<Vec<Value>>>,
}

impl Slow {
    async fn answer(&self, asked: Value) -> Result<Option<String>, String> {
        self.asked.lock().unwrap().push(asked);
        sleep(self.after).await;
        if self.fails {
            return Err("no worker".to_owned());
        }
        Ok(self.read.clone())
    }
}

impl RetrievalCalls for Slow {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        let options = match timeout {
            CallTimeout::Interactive => Value::Null,
            other => json!(format!("{other:?}")),
        };
        let slow = self.clone();
        Box::pin(async move {
            let answer = slow.answer(json!([method, params, options])).await;
            answer.map(Value::from).map_err(CallError::Unavailable)
        })
    }

    fn notify_running(&self, method: &'static str, _: Value) {
        panic!("{method} waits for its answer");
    }

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

impl GitRuns for Slow {
    type Failure = String;

    async fn run(&self, _: &str, args: &[&str]) -> Result<String, String> {
        if args.contains(&"HEAD") {
            self.answer(json!(args))
                .await
                .map(Option::unwrap_or_default)
        } else {
            Ok(String::new())
        }
    }
}

#[test]
fn stops_waiting_for_a_recap_read() {
    for case in cases("recap-wait") {
        let (after, wait, fails): (u64, u64, bool) =
            (case.argument(0), case.argument(1), case.argument(2));
        let slow = Slow {
            after: Duration::from_millis(after),
            read: Some("read".to_owned()),
            fails,
            ..Slow::default()
        };
        let sources =
            ExpiredRecapSources::new(Arc::new(slow.clone()), slow.clone(), "project-1".to_owned());
        wait_for(async {
            let started = Instant::now();
            let is_git = wait == 3_000;
            let value = if is_git {
                let state = sources.read_git_state("/repo", "main").await.unwrap();
                state.and_then(|state| state.branch)
            } else {
                sources.read_task_summary("task-1").await.unwrap()
            };
            let waited = started.elapsed().as_millis();
            case.assert_returns(&json!([waited, value]));
        });
    }
}

#[test]
fn asks_the_search_worker_for_a_recap() {
    for case in cases("recap-worker") {
        let worker = Slow {
            after: Duration::from_millis(case.argument(0)),
            read: case.argument(1),
            fails: case.argument(2),
            ..Slow::default()
        };
        let sources = ExpiredRecapSources::new(
            Arc::new(worker.clone()),
            worker.clone(),
            "project-1".to_owned(),
        );
        wait_for(async {
            let answers = [
                sources.read_task_summary("task-1").await.unwrap(),
                sources
                    .read_conversation_tail("conversation-1", 40)
                    .await
                    .unwrap(),
                sources.read_task_summary("task-2").await.unwrap(),
            ];
            let asked = worker.asked.lock().unwrap().clone();
            case.assert_returns(&json!({ "asked": asked, "answers": answers }));
        });
    }
}

struct RecordedGit {
    answers: HashMap<String, Option<String>>,
    asked: Mutex<Vec<Vec<String>>>,
}

impl GitRuns for &RecordedGit {
    type Failure = &'static str;

    async fn run(&self, folder: &str, args: &[&str]) -> Result<String, &'static str> {
        let words = std::iter::once(&folder).chain(args);
        let asked = words.map(|word| (*word).to_owned()).collect();
        self.asked.lock().unwrap().push(asked);
        let answer = self.answers.get(&args.join(" ")).cloned();
        answer.flatten().ok_or("fatal: no")
    }
}

#[test]
fn reads_the_branch_for_a_recap() {
    for case in cases("recap-git-state") {
        let base: String = case.argument(0);
        let git = RecordedGit {
            answers: case.argument(1),
            asked: Mutex::default(),
        };
        let sources = ExpiredRecapSources::new(Arc::new(Slow::default()), &git, String::new());
        let state = wait_for(sources.read_git_state(CWD, &base)).unwrap();
        let state = state.map(
            |state| json!({ "branch": state.branch, "commits": state.commits, "changes": state.changes }),
        );
        case.assert_returns(&json!({ "state": state, "asked": *git.asked.lock().unwrap() }));
    }
}
