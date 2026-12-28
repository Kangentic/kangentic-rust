//! The start of a project's sessions, driven with the steps `fixtures/record/startup.ts` drove the original with.
//! No agent, git or host is real.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::error::Error;
use std::io::{self, ErrorKind};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::future::{BoxFuture, LocalBoxFuture};
use indexmap::IndexMap;
use kangentic_accounts::accounts::{BackgroundStop, SpawnAccounts};
use kangentic_accounts::report::caught_of;
use kangentic_accounts::startup::{
    AutoSpawnOptions, FirstAgent, FirstAgentStarter, ListedSession, LostSessionScope, McpEndpoint,
    PreflightFailure, PrepareInput, PreparedSpawn, RemoteRejoin, ResumeSuspendedOptions, StartedSession,
    StartupApp, StartupParts, StartupProject, StartupResume, StartupSessions, StartupSettings, StartupTurns,
    StartupWorkflows, StartupWorktrees, SuspendedPlaceholder, auto_spawn_tasks, prepare_agent_spawn,
    recap_from, resume_suspended_sessions,
};
use kangentic_activity_tracking::IntervalSweep;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_agent_launch::disk::Disk as _;
use kangentic_agent_launch::launch::{
    CreateSessionRequest, FreshAgentSessionId, FreshLaunch, FreshSessionAgent, RemoteFileDeclaration,
    SessionIdRead, ShimLauncher, cli_version_tag, resolve_fresh_agent_session_id,
};
use kangentic_agent_launch::plan_approval::PlanApprovalSpawns;
use kangentic_agent_launch::prompt::{ExpiredConversationRecapSources, RecapGitState};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ChokepointReporter, RanForBucket};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_database::{Stamps, project_in_memory};
use kangentic_db_repositories::{
    FailureLog, RepositoryError, SessionRepository, SoftAccess, SwimlaneRepository, TaskRepository,
    WorkflowRepository,
};
use kangentic_port_fixtures::Case;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_remote_hosts::disk::{Disk as HostDisk, DiskFile, WritableFile};
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::host_agent_probe::{HostAgentProbe, HostAgentStatus};
use kangentic_remote_hosts::host_file_sync::{HostFileSync, HostFileSyncDeps, HostFileSyncs};
use kangentic_remote_hosts::host_files::HostFiles;
use kangentic_remote_hosts::host_script::HostScriptRunner;
use kangentic_remote_hosts::host_transfer::HostCommandAccess;
use kangentic_remote_hosts::rejoin_sessions::{
    AgentOfRecord, RecordAdopterHost, RemoteSessionAdoption, SessionOutputPaths,
};
use kangentic_remote_hosts::remote_launch::{
    LaunchAgent as HostAgent, LaunchHosts, LocalCli, RemoteLaunchResolver, SpawnCliInput, resolve_spawn_cli,
};
use kangentic_remote_hosts::report::{ReportSource, Reporter};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HelperSessionRecord, HelperSnapshot, HostCommandRequest, HostCommandResult, HostFileWrite, HostInfo,
    HostWriteResult, JsonPatchRequest, JsonPatchResult, PathPresence, ReadFileResult, RemoveFilesResult,
};
use kangentic_shared_content::error_reporting::handled_error_copy::{error_code_of, error_name_of};
use kangentic_shared_types::{
    AgentLaunchOptionInfo, AppConfig, ExitSequenceStep, ProjectRemote, ResolvedExecutionTarget,
    ResumeAccountMatch, Secret, Session, SessionRecord, SessionUsage, Task, Workflow, WorkflowState,
};
use kangentic_transition_engine::agent::{
    Agent, Asked, ConversationProof, GoneConversation, ResumePromptDelivery, StatusFile,
};
use kangentic_transition_engine::cleanup_outside::TaskLock;
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::session_disk::SessionDisk;
use kangentic_transition_engine::session_paths::session_output_paths;
use kangentic_transition_engine::spawn_preamble::SpawnPreambleProjectDefaults;
use kangentic_transition_engine::transition_engine::{
    FreshConversation, LaunchAgent, PulledFiles, ResolvedAccount, ResumedConversation, SpawnCommandOptions,
    StartAccounts, StartCli, StartHosts,
};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::fake_disk::FakeDisk;
use crate::script::{Sent, assign, text};
use crate::startup_worktrees::{FakeClock, NOW, NotAsked, World, plain, read, worktrees_of};
use crate::{each_case, lock};

type Work<'work> = &'work mut dyn FnMut(&Connection, &dyn Stamps) -> Result<(), RepositoryError>;

const PROJECT: &str = "project-1";
const REPO: &str = "/repo";
const MIRROR: &str = "/config/mirror";
const SESSIONS: &str = "/repo/.kangentic/sessions";

#[test]
fn starts_the_agents_of_a_board_as_the_original() {
    each_case("startup-auto-spawn", compare);
}

#[test]
fn resumes_the_sessions_of_a_project_as_the_original() {
    each_case("startup-resume", compare);
}

#[test]
fn starts_sessions_on_a_host_as_the_original() {
    each_case("startup-hosts", compare);
}

#[test]
fn prepares_a_start_as_the_original() {
    each_case("startup-prepare", compare);
}

#[test]
fn starts_mixed_boards_as_the_original() {
    each_case("startup-mixed", compare);
}

#[test]
fn starts_nothing_while_the_app_quits_as_the_original() {
    each_case("startup-shutdown", compare);
}

fn on_one_thread<Answer>(work: impl Future<Output = Answer>) -> Answer {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        // One thread for the disk does its work in order, which `settle` relies on.
        .max_blocking_threads(1)
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, work)
}

/// Another part of the app starts the task's agent while a start asks whether its worktree can be made again.
struct StartedMeanwhile {
    worktrees: Rc<dyn StartupWorktrees>,
    rows: Rc<Rows>,
    asked: Rc<Cell<bool>>,
}

impl StartupWorktrees for StartedMeanwhile {
    fn is_taken<'a>(&'a self, cwd: &'a str, task: &'a Task) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        self.worktrees.is_taken(cwd, task)
    }

    fn may_have_worktree<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
        worktrees_enabled: bool,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(async move {
            let started = "UPDATE tasks SET session_id = 'other' WHERE id = ?1";
            self.rows.connection.execute(started, [&task.id]).unwrap();
            self.asked.set(true);
            self.worktrees
                .may_have_worktree(task, project_path, worktrees_enabled)
                .await
        })
    }

    fn local_branch_sha<'a>(
        &'a self,
        project_path: &'a str,
        branch_name: &'a str,
    ) -> LocalBoxFuture<'a, Option<String>> {
        self.worktrees.local_branch_sha(project_path, branch_name)
    }
}

/// The original asks and acts in one turn, so no recording can have this.
#[test]
fn leaves_a_task_with_a_lost_worktree_that_was_started_meanwhile() {
    for fixture in ["startup-auto-spawn", "startup-resume"] {
        let met = Cell::new(0);
        each_case(fixture, |case| {
            let steps: Vec<Value> = case.argument(2);
            let sql: String = case.argument(0);
            if steps.len() != 1 || !sql.contains("worktrees/lost") {
                return;
            }
            let asked = Rc::new(Cell::new(false));
            let (done, worktree) = on_one_thread(async {
                let mut startup = Startup::new(case);
                startup.parts.worktrees = Rc::new(StartedMeanwhile {
                    worktrees: Rc::clone(&startup.parts.worktrees),
                    rows: Rc::clone(&startup.rows),
                    asked: Rc::clone(&asked),
                });
                let startup = Rc::new(startup);
                let done = run_startup(Rc::clone(&startup), case).await.0;
                let worktree = "SELECT worktree_path FROM tasks WHERE id = 'a'";
                let worktree = startup.rows.connection.query_row(worktree, [], |row| row.get(0));
                (done, worktree.unwrap())
            });
            if !asked.get() {
                return;
            }
            met.set(met.get() + 1);
            let worktree: Option<String> = worktree;
            assert_eq!(worktree.as_deref(), Some("/repo/.kangentic/worktrees/lost"));
            for told in done[0]["told"].as_array().unwrap() {
                let name = told[0].as_str().unwrap();
                assert!(!["placeholder", "branchSha", "spawn"].contains(&name), "{done}");
            }
        });
        assert!(met.get() >= 2, "{fixture} has {} such cases", met.get());
    }
}

fn compare(case: &Case) {
    let answered = on_one_thread(async { run_startup(Rc::new(Startup::new(case)), case).await });
    case.assert_returns(&answered.0);
    case.assert_files(&answered.1);
}

/// Lets every task that is ready run, and the disk finish what it was asked.
async fn settle() {
    for _ in 0..40 {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        tokio::task::spawn_blocking(|| ()).await.unwrap();
    }
}

fn caught(error: &AnyError) -> Caught {
    caught_of(&**error)
}

/// As the hosts of a start give it.
fn host_failed(error: &HostError) -> Caught {
    Caught::named(error.name(), error.message())
}

fn of_host(error: &AnyError) -> HostError {
    HostError::new(error.to_string())
}

/// With its keys in order.
fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let mut members: Vec<_> = members.into_iter().collect();
            members.sort_by(|(left, _), (right, _)| left.cmp(right));
            let members = members.into_iter().map(|(name, value)| (name, sorted(value)));
            Value::Object(members.collect())
        }
        value => value,
    }
}

/// With the ids that were made up on the way counted in the order they are seen.
fn renamed(value: &Value) -> Value {
    const MADE_UP: &str = "00000000-0000-4000-8000-";
    let text = value.to_string();
    let mut parts = text.split(MADE_UP);
    let mut renamed = parts.next().unwrap().to_owned();
    let mut seen: Vec<&str> = Vec::new();
    for part in parts {
        let (id, rest) = part.split_at(12);
        let index = seen.iter().position(|known| *known == id).unwrap_or_else(|| {
            seen.push(id);
            seen.len() - 1
        });
        renamed.push_str(&format!("id-{}{rest}", index + 1));
    }
    serde_json::from_str(&renamed).unwrap()
}

/// What only a start asks of it.
impl World {
    fn lists(&self, name: &str, entry: &str) -> bool {
        self.fact(name)
            .as_array()
            .unwrap()
            .iter()
            .any(|known| known == entry)
    }

    fn sessions(&self) -> Vec<ListedSession> {
        let sessions = self.fact("sessions");
        let listed = sessions.as_array().unwrap().iter().map(|session| ListedSession {
            id: text(session, "id"),
            task_id: text(session, "taskId"),
            status: read(session["status"].clone()),
        });
        listed.collect()
    }

    fn start_session(&self, id: &str, task_id: &str, status: &str) -> StartedSession {
        let session = json!({ "id": id, "taskId": task_id, "status": status });
        let mut facts = lock(&self.facts);
        facts["sessions"].as_array_mut().unwrap().push(session);
        StartedSession {
            id: id.to_owned(),
            status: read(json!(status)),
        }
    }
}

#[derive(Default)]
struct CountedIds(AtomicU64);

impl Stamps for CountedIds {
    fn now(&self) -> String {
        NOW.to_owned()
    }

    fn new_id(&self) -> String {
        let number = self.0.fetch_add(1, Ordering::Relaxed) + 1;
        format!("00000000-0000-4000-8000-{number:012}")
    }
}

struct Rows {
    connection: Connection,
    stamps: Rc<CountedIds>,
}

impl ProjectRows for Rows {
    fn with(&self, work: Work<'_>) -> Result<(), RepositoryError> {
        work(&self.connection, &*self.stamps)
    }
}

/// Every row that is compared, by its table and its id.
fn rows_of(connection: &Connection) -> IndexMap<String, Map<String, Value>> {
    let tables = [
        ("tasks", "tasks"),
        ("sessions", "sessions"),
        ("intervals", "session_activity_intervals"),
    ];
    let mut all = IndexMap::new();
    for (label, table) in tables {
        let sql = format!("SELECT * FROM {table} ORDER BY rowid");
        let mut statement = connection.prepare(&sql).unwrap();
        let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let values = names.iter().enumerate().map(|(index, name)| {
                let value = match row.get_ref(index).unwrap() {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(number) => json!(number),
                    ValueRef::Real(number) => json!(kangentic_shared_types::Number::new(number)),
                    ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
                    ValueRef::Blob(_) => unreachable!("no blob in these tables"),
                };
                (name.clone(), value)
            });
            let values: Map<String, Value> = values.collect();
            let id = values["id"]
                .as_str()
                .map_or_else(|| values["id"].to_string(), str::to_owned);
            all.insert(format!("{label} {id}"), values);
        }
    }
    all
}

/// What changed in the rows. A new row lists what it has.
fn changes(
    before: &IndexMap<String, Map<String, Value>>,
    after: &IndexMap<String, Map<String, Value>>,
) -> Vec<Value> {
    let changed = after.iter().filter_map(|(key, row)| {
        let was = before.get(key);
        let columns = row.iter().filter(|(column, value)| match was {
            Some(was) => was[*column] != **value,
            None => !value.is_null(),
        });
        let columns: Map<String, Value> = columns
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        (!columns.is_empty()).then(|| json!([key, columns]))
    });
    changed.collect()
}

/// What an agent of the recorder is.
struct AgentCore {
    world: Arc<World>,
    spec: Value,
}

impl AgentCore {
    fn text(&self, name: &str) -> &str {
        self.spec[name].as_str().unwrap()
    }

    fn name(&self) -> &str {
        self.text("name")
    }

    fn has(&self, name: &str) -> bool {
        self.spec[name].as_bool().unwrap_or(false)
    }

    /// A call that answers at once. The agent's name comes before what it was asked.
    fn now(&self, call: &str, asked: &[Value]) -> Result<(), Caught> {
        let told = [json!(call), json!(self.name())]
            .into_iter()
            .chain(asked.iter().cloned());
        self.world
            .outside
            .now(told.collect())
            .map_err(|error| caught(&error))
    }

    fn later<Answer: Send + 'static>(
        &self,
        call: &str,
        asked: &[Value],
        answer: impl FnOnce() -> Answer + Send + 'static,
    ) -> Later<Result<Answer, AnyError>> {
        let told = [json!(call), json!(self.name())]
            .into_iter()
            .chain(asked.iter().cloned());
        self.world.outside.later(told.collect(), answer)
    }
}

impl FreshSessionAgent for AgentCore {
    type Failure = AnyError;

    fn supports_caller_session_id(&self) -> bool {
        false
    }

    fn can_create_session_id(&self) -> bool {
        self.has("createsId")
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<AnyError> {
        let (server, launch) = request
            .server
            .map_or((Value::Null, Value::Null), |(server, launch)| {
                let mut shown = json!({ "permissionMode": launch.permission_mode });
                if let Some(non_interactive) = launch.non_interactive {
                    shown["nonInteractive"] = json!(non_interactive);
                }
                if let Some(prompt) = launch.prompt {
                    shown["prompt"] = json!(prompt);
                }
                (json!(server.url), sorted(shown))
            });
        let asked = [
            json!(request.cli_path),
            json!(request.working_directory),
            json!(
                request
                    .place
                    .map(|place| if place.is_ssh() { "ssh" } else { "wsl" })
            ),
            server,
            launch,
        ];
        let id = format!("new-{}-talk", self.name());
        self.later("createId", &asked, move || {
            read(json!({ "agentSessionId": id, "outcome": "ok" }))
        })
    }

    fn abandon_fresh_session(&self, session_id: &str, server: &ResolvedExecutionTarget) {
        self.now("abandon", &[json!(session_id), json!(server.url)])
            .unwrap();
    }
}

struct Status;

impl StatusFile for Status {
    fn parse_status(&self, status: &str) -> Option<SessionUsage> {
        status
            .starts_with('{')
            .then(|| serde_json::from_str(status).unwrap())
    }
}

struct Parser(Arc<AgentCore>);

impl AgentParser for Parser {
    fn name(&self) -> Option<String> {
        Some(self.0.name().to_owned())
    }

    fn remove_hooks(&self, directory: &str, session_id: &str) -> Result<(), Caught> {
        self.0.now("release", &[json!(directory), json!(session_id)])
    }
}

struct FakeAgent {
    core: Arc<AgentCore>,
    launch_options: Vec<AgentLaunchOptionInfo>,
    remote_files: Option<RemoteFileDeclaration>,
}

impl FakeAgent {
    fn new(world: &Arc<World>, spec: Value) -> Rc<Self> {
        let launch_options = match &spec["launchOptions"] {
            Value::Null => Vec::new(),
            options => read(options.clone()),
        };
        // The declaration of an adapter is a constant, so what a case declares stays until the test ends.
        let remote_files = spec["hostFile"].as_str().map(|file| RemoteFileDeclaration {
            home: Box::leak(Box::new([&*file.to_owned().leak()])),
            project: &[],
            private: &[],
        });
        let world = Arc::clone(world);
        Rc::new(Self {
            core: Arc::new(AgentCore { world, spec }),
            launch_options,
            remote_files,
        })
    }

    fn exit_steps(&self) -> Option<Vec<ExitSequenceStep>> {
        let steps = &self.core.spec["exitSequence"];
        (!steps.is_null()).then(|| read(steps.clone()))
    }
}

/// An agent that is only asked for its name, and whether it stops sessions in the background.
pub fn agent_that_stops(name: &str, stops: bool) -> Rc<dyn LaunchAgent> {
    let world = Arc::new(World {
        outside: Arc::default(),
        facts: std::sync::Mutex::default(),
        disk: Arc::default(),
    });
    FakeAgent::new(&world, json!({ "name": name, "stopsBackgroundSessions": stops }))
}

impl Agent for FakeAgent {
    fn stops_background_sessions(&self) -> bool {
        self.core.has("stopsBackgroundSessions")
    }

    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        read(self.core.spec["resumePromptDelivery"].clone())
    }

    fn types_fresh_prompt(&self) -> bool {
        self.core.spec["freshPromptDelivery"] == "typed"
    }

    fn status_file(&self) -> Option<&dyn StatusFile> {
        self.core.has("readsStatus").then_some(&Status as &dyn StatusFile)
    }

    fn locate_session_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        _place: Option<&'a CliPlace>,
        _reported_path: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        let found = format!("/home/dev/{agent_session_id}.jsonl");
        let asked = [json!(agent_session_id), json!(cwd)];
        let located = self.core.later("locate", &asked, move || Some(found));
        Box::pin(async move { located.await.map_err(|error| caught(&error)) })
    }

    fn prove_conversation_gone<'a>(
        &'a self,
        conversation: GoneConversation<'a>,
    ) -> Option<Asked<'a, ConversationProof>> {
        let says = self.core.spec["gone"].clone();
        if says.is_null() {
            return None;
        }
        let asked = [
            json!(conversation.agent_session_id),
            json!(conversation.reported_paths),
        ];
        let proven = self.core.later("gone", &asked, move || match says.as_bool() {
            Some(true) => ConversationProof::Gone,
            Some(false) => ConversationProof::NotProven(None),
            None => ConversationProof::NotProven(Some(read(json!("root_unreadable")))),
        });
        Some(Box::pin(
            async move { proven.await.map_err(|error| caught(&error)) },
        ))
    }
}

impl LaunchAgent for FakeAgent {
    fn name(&self) -> &str {
        self.core.name()
    }

    fn display_name(&self) -> &str {
        self.core.text("displayName")
    }

    fn session_type(&self) -> &str {
        self.core.text("sessionType")
    }

    fn parser(&self) -> Rc<dyn AgentParser> {
        Rc::new(Parser(Arc::clone(&self.core)))
    }

    fn supports_plan_auto_approval(&self) -> bool {
        self.core.has("approvesPlans")
    }

    fn restores_permission_mode_on_resume(&self) -> bool {
        self.core.has("restoresMode")
    }

    fn supports_caller_session_id(&self) -> bool {
        false
    }

    fn tells_if_first_prompt_may_be_typed(&self) -> bool {
        self.core.has("typesFirstPrompt")
    }

    fn first_prompt_may_be_typed(&self, options: &SpawnCommandOptions) -> bool {
        self.core.has("typesFirstPrompt") && options.prompt.is_none()
    }

    fn launch_options(&self) -> &[AgentLaunchOptionInfo] {
        &self.launch_options
    }

    fn exit_sequence(&self) -> Vec<ExitSequenceStep> {
        self.exit_steps()
            .unwrap_or_else(|| vec![ExitSequenceStep::Keys("\u{3}".to_owned())])
    }

    fn remote_cli_name(&self) -> Option<&str> {
        self.core.spec["remoteCliName"].as_str()
    }

    fn remote_files(&self) -> Option<&RemoteFileDeclaration> {
        self.remote_files.as_ref()
    }

    fn detect<'a>(&'a self, _cli_path_override: Option<&'a str>) -> Asked<'a, AgentInfo> {
        unreachable!("the hosts look for the program")
    }

    fn ensure_trust<'a>(&'a self, cwd: &'a str, _target: Option<&'a CliTarget>) -> Asked<'a, ()> {
        let trusted = self.core.later("trust", &[json!(cwd)], || ());
        Box::pin(async move { trusted.await.map_err(|error| caught(&error)) })
    }

    fn fresh_session_id<'a>(
        &'a self,
        conversation: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, FreshAgentSessionId> {
        Box::pin(async move {
            let launch = FreshLaunch {
                permission_mode: conversation.permission_mode.known().unwrap(),
                non_interactive: conversation.non_interactive,
                prompt: conversation.prompt.map(str::to_owned),
            };
            resolve_fresh_agent_session_id(
                &self.core,
                &launch,
                conversation.cli_path,
                conversation.working_directory,
                conversation.place,
                conversation.server,
                conversation.signal.cancelled(),
            )
            .await
        })
    }

    fn abandon_fresh_session(&self, agent_session_id: &str, server: &ResolvedExecutionTarget) {
        FreshSessionAgent::abandon_fresh_session(&*self.core, agent_session_id, server);
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let mut shown = plain(options);
        let members = shown.as_object_mut().unwrap();
        // The original leaves it out for a session on the board.
        assert_eq!(members.shift_remove("nonInteractive"), Some(json!(false)));
        if let Some(target) = members.get_mut("cliTarget").filter(|target| !target.is_null()) {
            *target = target["kind"].clone();
        }
        self.core.now("command", &[sorted(shown)])?;
        if let (Some(file), Some(_)) = (self.core.spec["hostFile"].as_str(), &options.cli_target) {
            let disk = &self.core.world.disk;
            disk.put(&format!("{MIRROR}/{file}"), "{\"trusted\":true}");
        }
        let verb = if options.resume { "--resume" } else { "--start" };
        let id = options.session_id.as_deref().unwrap_or("-");
        Ok(format!("{} {verb} {id}", options.agent_path))
    }

    fn build_env(&self, options: &SpawnCommandOptions) -> Result<Option<Environment>, Caught> {
        self.core.now("env", &[json!(options.pty_session_id)])?;
        let env = &self.core.spec["env"];
        Ok((!env.is_null()).then(|| read(env.clone())))
    }
}

/// The accounts, where only the choice is made up.
struct FakeAccounts {
    world: Arc<World>,
    rules: SpawnAccounts,
}

impl StartAccounts for FakeAccounts {
    fn resolve<'a>(
        &'a self,
        agent_name: &'a str,
        chosen: Option<&'a str>,
        conversation: Option<Option<&'a str>>,
        resume: Option<ResumedConversation<'a>>,
    ) -> LocalBoxFuture<'a, Option<ResolvedAccount>> {
        let resume =
            resume.map(|resume| json!({ "agentSessionId": resume.agent_session_id, "cwd": resume.cwd }));
        let none = || json!("none");
        let told = json!([
            "account",
            agent_name,
            chosen.map_or_else(none, |id| json!(id)),
            conversation.map_or_else(none, |id| json!(id)),
            resume.unwrap_or_else(none),
        ]);
        let world = Arc::clone(&self.world);
        let account = self.world.outside.later(told, move || world.fact("account"));
        Box::pin(async move {
            let account = account.await.ok().filter(|account| !account.is_null())?;
            Some(ResolvedAccount {
                id: text(&account, "id"),
                agent: text(&account, "agent"),
                kind: read(account["kind"].clone()),
                env: read(account["env"].clone()),
            })
        })
    }

    fn conversation_account(
        &self,
        records: &[SessionRecord],
        agent_session_id: Option<&str>,
        is_resume: bool,
    ) -> Option<Option<String>> {
        self.rules
            .conversation_account(records, agent_session_id, is_resume)
    }

    fn resume_match(
        &self,
        conversation: Option<Option<&str>>,
        account: Option<&ResolvedAccount>,
    ) -> ResumeAccountMatch {
        self.rules.resume_match(conversation, account)
    }

    fn session_env(
        &self,
        agent_env: Option<Environment>,
        account: Option<&ResolvedAccount>,
    ) -> Option<Environment> {
        self.rules.session_env(agent_env, account)
    }

    fn stop_background_session(
        &self,
        agent: &Rc<dyn LaunchAgent>,
        agent_session_id: &str,
        cli_path: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Caught>> {
        self.rules
            .stop_background_session(agent, agent_session_id, cli_path)
    }
}

/// The host the project may be on.
struct HostWorld(Arc<World>);

struct FilesOnHost {
    world: Arc<World>,
    host: String,
}

impl HostCommandAccess for FilesOnHost {
    fn run_command(&self, _request: HostCommandRequest) -> Later<Result<HostCommandResult, HostError>> {
        unreachable!("not asked here")
    }
}

impl HostFiles for FilesOnHost {
    fn read_file(&self, host_path: &str) -> Later<Result<ReadFileResult, HostError>> {
        let told = json!(["readHostFile", self.host, host_path]);
        let file = self.world.outside.later(told, || ReadFileResult {
            exists: false,
            content: None,
        });
        Box::pin(async move { file.await.map_err(|error| of_host(&error)) })
    }

    fn json_patch(&self, _request: &JsonPatchRequest) -> Later<Result<JsonPatchResult, HostError>> {
        unreachable!("not asked here")
    }

    fn write_files(&self, files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult, HostError>> {
        let shown: Vec<Value> = files
            .iter()
            .map(|file| json!([file.path, file.content]))
            .collect();
        let written = files.len() as u64;
        let told = json!(["writeHostFiles", self.host, shown]);
        let result = self.world.outside.later(told, move || HostWriteResult {
            written,
            conflicts: None,
        });
        Box::pin(async move { result.await.map_err(|error| of_host(&error)) })
    }

    fn remove_files_as(
        &self,
        _paths: Vec<String>,
        _expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult, HostError>> {
        unreachable!("not asked here")
    }

    fn presence_of(&self, _paths: Vec<String>) -> Later<Result<Vec<PathPresence>, HostError>> {
        unreachable!("not asked here")
    }
}

fn files_on_host(world: &Arc<World>, host: &str) -> Arc<dyn HostFiles> {
    Arc::new(FilesOnHost {
        world: Arc::clone(world),
        host: host.to_owned(),
    })
}

impl LaunchHosts for HostWorld {
    fn remote_of_project_path(&self, _project_path: &str) -> Result<Option<ProjectRemote>, HostError> {
        Ok(self.0.text("host").map(|host_id| ProjectRemote {
            host_id,
            path: "/srv/repo".to_owned(),
        }))
    }

    fn host_info(&self, host_id: &str) -> Later<Result<HostInfo, HostError>> {
        let info = self.0.outside.later(json!(["hostInfo", host_id]), || HostInfo {
            home: "/home/dev".to_owned(),
            shell_path: "/usr/bin/zsh".to_owned(),
            shell_name: "zsh".to_owned(),
        });
        Box::pin(async move { info.await.map_err(|error| of_host(&error)) })
    }

    fn files(&self, host_id: &str) -> Arc<dyn HostFiles> {
        files_on_host(&self.0, host_id)
    }

    fn home_mirror(&self, _host_id: &str) -> String {
        MIRROR.to_owned()
    }

    fn probe_agent(&self, _host_id: &str, _cli_name: &str) -> Later<HostAgentProbe> {
        Box::pin(async {
            HostAgentProbe {
                status: HostAgentStatus::Found,
                version: None,
                detail: None,
            }
        })
    }

    fn host_name(&self, _host_id: &str) -> Result<Option<String>, HostError> {
        Ok(Some("Lab box".to_owned()))
    }

    fn is_host_removed(&self, _host_id: &str) -> Result<bool, HostError> {
        Ok(false)
    }

    fn is_host_updating(&self, _host_id: &str) -> bool {
        false
    }
}

/// The agent's program on this computer.
struct LocalAgent {
    world: Arc<World>,
    name: String,
}

impl LocalCli for LocalAgent {
    fn detect(&self, cli_path_override: Option<&str>) -> Later<Result<AgentInfo, HostError>> {
        let told = json!(["detect", self.name, cli_path_override]);
        let (world, name) = (Arc::clone(&self.world), self.name.clone());
        let chosen = cli_path_override.map(str::to_owned);
        let found = self.world.outside.later(told, move || {
            let path = chosen.or_else(|| world.fact("cliPaths")[&name].as_str().map(str::to_owned));
            AgentInfo {
                found: path.is_some(),
                version: path.as_ref().map(|_| format!("{name} 1.2.3")),
                path,
                cli_target: None,
                detection_error: None,
                unsupported_target: false,
                remembered: false,
            }
        });
        Box::pin(async move { found.await.map_err(|error| of_host(&error)) })
    }

    fn target_of<'a>(&'a self, _cli_path: &'a str) -> BoxFuture<'a, Result<Option<CliTarget>, HostError>> {
        Box::pin(async { Ok(None) })
    }
}

struct Pulled {
    syncs: HostFileSyncs,
    sync: HostFileSync,
}

impl PulledFiles for Pulled {
    fn push<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<(), Caught>> {
        Box::pin(async move {
            let pushed = self.syncs.push_for_spawn(Some(&self.sync), session_id, || ());
            pushed.await.map_err(|error| host_failed(&error))
        })
    }

    fn abandon(&self) {
        self.sync.abandon();
    }
}

struct FakeHosts {
    world: Arc<World>,
    resolver: RemoteLaunchResolver,
    syncs: HostFileSyncs,
}

impl StartHosts for FakeHosts {
    fn find_cli<'a>(
        &'a self,
        project_path: Option<&'a str>,
        cwd: &'a str,
        agent: &'a dyn LaunchAgent,
        cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Caught>> {
        Box::pin(async move {
            let local = LocalAgent {
                world: Arc::clone(&self.world),
                name: agent.name().to_owned(),
            };
            let input = SpawnCliInput {
                project_path,
                cwd,
                agent: HostAgent {
                    display_name: agent.display_name(),
                    remote_cli_name: agent.remote_cli_name(),
                },
                cli_path_override,
                require_remote: false,
            };
            let found = resolve_spawn_cli(Some(&self.resolver), &local, input).await;
            let found = found.map_err(|error| host_failed(&error))?;
            Ok(found.map(|cli| StartCli {
                cli_path: cli.cli_path,
                cli_target: cli.cli_target,
                remote: cli.remote_launch.map(|launch| launch.remote),
                version: cli.version,
            }))
        })
    }

    fn runs_on_host<'a>(
        &'a self,
        _project_path: Option<&'a str>,
        _cwd: &'a str,
        _agent: &'a dyn LaunchAgent,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        unreachable!("only a move on the board asks")
    }

    fn attachments_on_host<'a>(
        &'a self,
        _project_path: Option<&'a str>,
        _local_paths: &'a [String],
        _attachments_text: Option<String>,
        _signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        unreachable!("only a move on the board asks")
    }

    fn pull_files<'a>(
        &'a self,
        files: Option<&'a RemoteFileDeclaration>,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> LocalBoxFuture<'a, Result<Option<Rc<dyn PulledFiles>>, Caught>> {
        Box::pin(async move {
            let sync = self.syncs.pull_for(files, cwd, place).await;
            let sync = sync.map_err(|error| host_failed(&error))?;
            let syncs = self.syncs.clone();
            Ok(sync.map(|sync| Rc::new(Pulled { syncs, sync }) as Rc<dyn PulledFiles>))
        })
    }

    fn script_runner(
        &self,
        _project_path: Option<&str>,
        _local_folder: &str,
    ) -> Result<Option<HostScriptRunner>, Caught> {
        unreachable!("only a move on the board asks")
    }
}

struct NoReports;

impl Reporter for NoReports {
    fn report(
        &self,
        _source: ReportSource,
        _error: &HostError,
        _stage: &str,
        _ran_for: Option<RanForBucket>,
    ) -> bool {
        true
    }
}

impl HostDisk for FakeDisk {
    fn write_with_mode(&self, path: &str, contents: &[u8], _mode: u32) -> io::Result<()> {
        kangentic_agent_common::files::Files::write(self, path, contents)
    }

    fn append_with_mode(&self, _path: &str, _contents: &[u8], _mode: u32) -> io::Result<()> {
        unreachable!("no start appends to a copy")
    }

    fn create_private_directories(&self, path: &str) -> io::Result<()> {
        kangentic_agent_common::files::Files::create_directories(self, path)
    }

    fn open_to_read(&self, _path: &str) -> io::Result<Box<dyn DiskFile>> {
        unreachable!("no start opens a copy")
    }

    fn open_to_write(&self, _path: &str, _create: bool) -> io::Result<Box<dyn WritableFile>> {
        unreachable!("no start opens a copy")
    }
}

struct FakeSessions(Arc<World>);

impl StartupSessions for FakeSessions {
    fn sessions(&self) -> Vec<ListedSession> {
        self.0.sessions()
    }

    fn has_session_for_task(&self, task_id: &str) -> bool {
        self.sessions().iter().any(|session| session.task_id == task_id)
    }

    fn has_live_session(&self, task_id: &str) -> bool {
        let sessions = self.0.fact("sessions");
        sessions.as_array().unwrap().iter().any(|session| {
            session["taskId"] == task_id && (session["status"] == "running" || session["status"] == "queued")
        })
    }

    fn shell(&self) -> LocalBoxFuture<'_, Result<String, Caught>> {
        let world = Arc::clone(&self.0);
        let shell = self
            .0
            .outside
            .later(json!(["shell"]), move || world.text("shell").unwrap());
        Box::pin(async move { shell.await.map_err(|error| caught(&error)) })
    }

    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'_, Result<StartedSession, Caught>> {
        let mut shown = plain(&request.input);
        shown["hasParser"] = json!(request.agent.is_some());
        let world = Arc::clone(&self.0);
        let (id, task_id) = (request.input.id.unwrap(), request.input.task_id);
        let started = self.0.outside.later(json!(["spawn", sorted(shown)]), move || {
            match world.text("spawned").unwrap().as_str() {
                "aborted" => Err(Caught::named("AbortError", "ended")),
                status => Ok(world.start_session(&id, &task_id, status)),
            }
        });
        Box::pin(async move { started.await.map_err(|error| caught(&error))? })
    }

    fn register_suspended_placeholder(&self, placeholder: SuspendedPlaceholder) -> Result<(), Caught> {
        let mut shown = json!({
            "cwd": placeholder.cwd,
            "projectId": placeholder.project_id,
            "taskId": placeholder.task_id,
        });
        if let Some(reason) = placeholder.start_blocked_reason {
            shown["startBlockedReason"] = json!(reason);
        }
        if let Some(suspended_by) = placeholder.suspended_by {
            shown["suspendedBy"] = json!(suspended_by);
        }
        let told = json!(["placeholder", sorted(shown)]);
        self.0.outside.now(told).map_err(|error| caught(&error))?;
        let id = format!("paused-{}", placeholder.task_id);
        self.0.start_session(&id, &placeholder.task_id, "suspended");
        Ok(())
    }

    fn reannounce_open_turn(&self, session_id: &str) -> Result<(), Caught> {
        let told = json!(["reannounce", session_id]);
        self.0.outside.now(told).map_err(|error| caught(&error))
    }
}

struct FakeSettings(Arc<World>);

impl StartupSettings for FakeSettings {
    fn load(&self) -> Result<AppConfig, Caught> {
        let told = json!(["loadConfig"]);
        self.0.outside.now(told).map_err(|error| caught(&error))?;
        Ok(self.0.config())
    }

    fn effective(&self, project_path: &str) -> Result<AppConfig, Caught> {
        let told = json!(["config", project_path]);
        self.0.outside.now(told).map_err(|error| caught(&error))?;
        Ok(self.0.config())
    }
}

struct FakeApp {
    world: Arc<World>,
    is_shutting_down: Rc<Cell<bool>>,
    task_locks: RefCell<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl StartupApp for FakeApp {
    fn is_shutting_down(&self) -> bool {
        self.is_shutting_down.get()
    }

    fn lock_task<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, TaskLock> {
        let held = Arc::clone(
            self.task_locks
                .borrow_mut()
                .entry(task_id.to_owned())
                .or_default(),
        );
        Box::pin(async move { Box::new(held.lock_owned().await) as Box<dyn Any> })
    }

    fn is_board_spawn_in_flight(&self, task_id: &str) -> bool {
        self.world.lists("moving", task_id) || self.world.lists("resuming", task_id)
    }

    fn report_preflight_failure(&self, failure: PreflightFailure) {
        let agent = failure.agent.as_deref().unwrap_or("none");
        let version = cli_version_tag(failure.agent_cli_version.as_deref());
        let error = failure.error.as_ref().map(Caught::error);
        let (name, code) = (error.map(error_name_of), error.and_then(error_code_of));
        let told = json!(["preflight", failure.cause.as_str(), agent, version, name, code]);
        self.world.outside.tell(told);
    }

    fn caller_url(&self, server_url: Option<&str>, session_id: &str) -> Option<String> {
        let server_url = server_url.filter(|url| !url.is_empty())?;
        Some(format!("{server_url}/{session_id}"))
    }
}

struct FakeTurns {
    world: Arc<World>,
    recaps: Rc<RefCell<HashSet<String>>>,
}

impl StartupTurns for FakeTurns {
    fn note_typed(&self, project_id: &str, session_id: &str, text: &str) {
        let told = json!(["typed", project_id, session_id, text]);
        self.world.outside.tell(told);
    }

    fn mark_recap(&self, session_id: &str) {
        self.recaps.borrow_mut().insert(session_id.to_owned());
    }

    fn carry_interrupted_turn(&self, sessions: &SessionRepository<'_>, from_id: &str, to_id: &str) {
        sessions.carry_open_turn(from_id, to_id).unwrap();
    }
}

struct NoFailures;

impl FailureLog for NoFailures {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        unreachable!("{stage}: {error}");
    }

    fn degraded(&self, error: &(dyn Error + 'static), _access: SoftAccess) {
        unreachable!("{error}");
    }
}

/// The workflows of the project. The lookup across projects has recordings of its own.
struct FakeWorkflows(Rc<Rows>);

impl StartupWorkflows for FakeWorkflows {
    fn is_task_held_by_pause(&self, task: &Task, project_id: &str) -> bool {
        // A workflow that cannot be read holds nothing.
        let workflow = self.workflow_of_task(task, project_id).ok().flatten();
        workflow.is_some_and(|workflow| {
            let mut reopened = workflow.reopened_tasks.iter().flatten();
            workflow.state == WorkflowState::Paused && !reopened.any(|entry| entry.task_id == task.id)
        })
    }

    fn workflow_of_task(&self, task: &Task, _project_id: &str) -> Result<Option<Workflow>, Caught> {
        let Some(id) = task.workflow_id.as_deref().filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        let workflows = WorkflowRepository::new(&self.0.connection, &*self.0.stamps, &NoFailures);
        workflows.get_by_id(id).map_err(|error| caught_of(&error))
    }
}

struct RecapOfWorld(Arc<World>);

impl RecapOfWorld {
    fn read<T: DeserializeOwned + Send + 'static>(
        &self,
        told: Value,
        name: &'static str,
    ) -> impl Future<Output = Result<Option<T>, String>> + Send + use<T> {
        let world = Arc::clone(&self.0);
        let answer = self.0.outside.later(told, move || {
            let answer = world.fact("recap")[name].clone();
            (!answer.is_null()).then(|| read(answer))
        });
        async move { answer.await.map_err(|error| error.to_string()) }
    }
}

impl ExpiredConversationRecapSources for RecapOfWorld {
    type Failure = String;

    fn read_task_summary(
        &self,
        task_id: &str,
    ) -> impl Future<Output = Result<Option<String>, String>> + Send {
        self.read(json!(["summary", task_id]), "summary")
    }

    fn read_conversation_tail(
        &self,
        agent_session_id: &str,
        max_chars: usize,
    ) -> impl Future<Output = Result<Option<String>, String>> + Send {
        self.read(json!(["tail", agent_session_id, max_chars]), "tail")
    }

    fn read_git_state(
        &self,
        cwd: &str,
        base_branch: &str,
    ) -> impl Future<Output = Result<Option<RecapGitState>, String>> + Send {
        let state = self.read::<Value>(json!(["gitState", cwd, base_branch]), "git");
        async move {
            Ok(state.await?.map(|state| RecapGitState {
                branch: read(state["branch"].clone()),
                commits: read(state["commits"].clone()),
                changes: read(state["changes"].clone()),
            }))
        }
    }
}

struct Usage(Arc<World>);

impl UsageEvents for Usage {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        let props = plain(&props);
        // What the report of a failed start counts belongs to that report.
        if props["reason"] == "unknown_agent" || props["reason"] == "cli_not_found" {
            self.0.outside.tell(json!(["count", name, props]));
        }
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

/// Takes the agents that still run on a host back.
struct Adopter(Arc<World>);

impl RecordAdopterHost for Adopter {
    fn agent_by_session_type(&self, session_type: &str) -> Option<AgentOfRecord> {
        let agents = self.0.fact("agents");
        let mut agents = agents.as_array().unwrap().iter();
        let agent = agents.find(|agent| session_type == format!("{}_agent", text(agent, "name")))?;
        let steps = &agent["exitSequence"];
        Some(AgentOfRecord {
            name: text(agent, "name"),
            display_name: text(agent, "displayName"),
            remote_cli_name: agent["remoteCliName"].as_str().map(str::to_owned),
            exit_sequence: (!steps.is_null()).then(|| read(steps.clone())),
        })
    }

    fn session_output_paths(&self, session_directory: &str) -> SessionOutputPaths {
        let paths = session_output_paths(Platform::Linux, session_directory);
        SessionOutputPaths {
            status_output_path: paths.status_output_path,
            events_output_path: paths.events_output_path,
        }
    }

    fn adopt_remote_session(
        &self,
        adoption: RemoteSessionAdoption,
    ) -> Later<Result<Option<Session>, HostError>> {
        let mut shown = plain(&adoption);
        shown["hasParser"] = json!(true);
        let world = Arc::clone(&self.0);
        let adopted = self.0.outside.later(json!(["adopt", sorted(shown)]), move || {
            if world.fact("adopts") == false {
                return None;
            }
            let (id, task_id) = (adoption.input.id.unwrap(), adoption.input.task_id);
            world.start_session(&id, &task_id, "running");
            Some(read(json!({
                "id": id, "taskId": task_id, "projectId": PROJECT, "pid": null, "status": "running",
                "shell": "", "cwd": REPO, "startedAt": NOW, "exitCode": null, "resuming": false,
                "agentSessionId": null,
            })))
        });
        Box::pin(async move { adopted.await.map_err(|error| of_host(&error)) })
    }
}

/// The app of one case.
struct Startup {
    parts: StartupParts,
    is_shutting_down: Rc<Cell<bool>>,
    world: Arc<World>,
    rows: Rc<Rows>,
    recaps: Rc<RefCell<HashSet<String>>>,
}

impl Startup {
    fn new(case: &Case) -> Self {
        let world = World::of(case);
        let is_shutting_down = Rc::new(Cell::new(false));
        let stamps = Rc::new(CountedIds::default());
        let connection = project_in_memory(&*stamps).unwrap();
        connection.execute_batch(&case.argument::<String>(0)).unwrap();
        let rows = Rc::new(Rows {
            connection,
            stamps: Rc::clone(&stamps),
        });

        let agents = world.fact("agents");
        let agents = agents.as_array().unwrap().iter().map(|spec| {
            let mut spec = spec.clone();
            spec["sessionType"] = json!(format!("{}_agent", text(&spec, "name")));
            FakeAgent::new(&world, spec)
        });
        let agents: Vec<Rc<FakeAgent>> = agents.collect();
        let find_agent = move |name: &str| {
            let agent = agents.iter().find(|agent| agent.core.name() == name)?;
            Some(Rc::clone(agent) as Rc<dyn LaunchAgent>)
        };

        let (of_files, of_accounts) = (Arc::clone(&world), Arc::clone(&world));
        let syncs = HostFileSyncs::new(HostFileSyncDeps {
            files: Arc::new(move |host: &str| files_on_host(&of_files, host)),
            disk: Arc::<FakeDisk>::clone(&world.disk),
            platform: Platform::Linux,
            clock: Arc::new(|| u64::try_from(FakeClock.now_ms()).unwrap()),
            log: Arc::new(|_| ()),
            reporter: Arc::new(NoReports),
        });
        let accounts = FakeAccounts {
            world: of_accounts,
            rules: SpawnAccounts {
                service: Arc::default(),
                stop: Arc::new(|_: BackgroundStop| unreachable!("no agent here keeps a session")),
            },
        };

        let plan_approvals = Arc::new(PlanApprovalSpawns::new());
        let of_plans = Arc::clone(&world);
        plan_approvals.set_mode_resolver(move |_, _| {
            let mode = of_plans.fact("planMode");
            Ok((!mode.is_null()).then(|| read(mode)))
        });
        let settling = syncs.clone();
        let holds = CommandHolds {
            plan_approvals,
            reporter: Arc::new(ChokepointReporter::new("handler_step", Arc::new(Sent::default()))),
            settle_host_files: Box::new(move |session_id| {
                drop(tokio::spawn(settling.settle(session_id)));
            }),
        };
        let off_main = Arc::new(OffMain::new(Arc::new(NotAsked), Platform::Linux, None));
        let shims = ShimLauncher::new(
            Arc::clone(&off_main),
            Arc::<FakeDisk>::clone(&world.disk),
            Arc::new(Environment::default),
            Platform::Linux,
        );
        let recaps = Rc::new(RefCell::default());
        let of_recaps = Arc::clone(&world);
        let parts = StartupParts {
            rows: Rc::<Rows>::clone(&rows),
            stamps,
            agents: Rc::new(find_agent),
            sessions: Rc::new(FakeSessions(Arc::clone(&world))),
            settings: Rc::new(FakeSettings(Arc::clone(&world))),
            accounts: Rc::new(accounts),
            hosts: Rc::new(FakeHosts {
                world: Arc::clone(&world),
                resolver: resolver_of(&world),
                syncs,
            }),
            worktrees: Rc::new(worktrees_of(&world, &off_main)),
            workflows: Rc::new(FakeWorkflows(Rc::clone(&rows))),
            app: Rc::new(FakeApp {
                world: Arc::clone(&world),
                is_shutting_down: Rc::clone(&is_shutting_down),
                task_locks: RefCell::default(),
            }),
            turns: Rc::new(FakeTurns {
                world: Arc::clone(&world),
                recaps: Rc::clone(&recaps),
            }),
            recap_of_project: Rc::new(move |_| recap_from(RecapOfWorld(Arc::clone(&of_recaps)))),
            holds: Rc::new(holds),
            shims: Arc::new(shims),
            disk: SessionDisk {
                files: Arc::<FakeDisk>::clone(&world.disk),
                platform: Platform::Linux,
            },
            usage: Arc::new(Usage(Arc::clone(&world))),
            interval_sweep: Rc::new(RefCell::new(IntervalSweep::default())),
            clock: Arc::new(FakeClock),
            time_zone: jiff::tz::TimeZone::UTC,
            is_packaged: true,
        };
        Self {
            parts,
            is_shutting_down,
            world,
            rows,
            recaps,
        }
    }

    fn project(&self) -> StartupProject {
        let defaults = self.world.fact("defaults");
        let default = |name: &str| defaults[name].as_str().map(str::to_owned);
        let mcp = self.world.fact("mcp");
        StartupProject {
            id: PROJECT.to_owned(),
            path: REPO.to_owned(),
            defaults: SpawnPreambleProjectDefaults {
                default_agent: default("agent"),
                default_model: default("model"),
                default_effort: default("effort"),
            },
            profiles: read(self.world.fact("profiles")),
            mcp: (!mcp.is_null()).then(|| McpEndpoint {
                url: format!("{}/{PROJECT}", text(&mcp, "url")),
                token: Secret::from(text(&mcp, "token")),
            }),
        }
    }

    async fn auto(&self, values: &[Value]) -> Result<Value, AnyError> {
        let lost = &values[0];
        let scope = (!lost.is_null()).then(|| LostSessionScope {
            task_ids: read(lost["tasks"].clone()),
            lost_session_ids: read(lost["sessions"].clone()),
        });
        let world = Arc::clone(&self.world);
        let start_first_agent = move |agent: FirstAgent| -> LocalBoxFuture<'static, Result<(), Caught>> {
            let task = json!({ "id": agent.task_id, "title": agent.title });
            let told = json!(["firstAgent", task, agent.swimlane_id]);
            let started = world.outside.later(told, || ());
            Box::pin(async move { started.await.map_err(|error| caught(&error)) })
        };
        let starts = self.world.fact("startsFirstAgents") == true;
        let options = AutoSpawnOptions {
            lost_scope: scope.as_ref(),
            start_first_agent: starts.then_some(&start_first_agent as &FirstAgentStarter),
        };
        auto_spawn_tasks(&self.parts, &self.project(), options).await?;
        Ok(Value::Null)
    }

    async fn resume(&self, values: &[Value]) -> Result<Value, AnyError> {
        let only: Option<HashSet<String>> = read(values[0].clone());
        let more = values.get(1).cloned().unwrap_or_default();
        let outside = &self.world.outside;
        let of_snapshot = Arc::clone(&self.world);
        let rejoin = (more["rejoins"] == true).then(|| RemoteRejoin {
            snapshot: Arc::new(move |host| snapshot_of(&of_snapshot, host)),
            host: Arc::new(Adopter(Arc::clone(&self.world))),
            resolver: Some(resolver_of(&self.world)),
            reporter: Arc::new(NoReports),
        });
        let options = ResumeSuspendedOptions {
            only_session_ids: only.as_ref(),
            on_conversation_expired: Some(&|notice| outside.now(json!(["expired", notice])).unwrap()),
            board_default_base_branch: more["base"].as_str(),
            rejoin_remote: rejoin.as_ref(),
            resume_regardless: more["regardless"] == true,
            on_owed_prompt_replayed: Some(&|replay| {
                let shown = json!({
                    "projectId": replay.project_id, "taskId": replay.task_id,
                    "sessionId": replay.session_id, "prompt": replay.prompt,
                });
                outside.now(json!(["replayed", shown])).unwrap();
            }),
            on_messages_owed: Some(&|owed| {
                let shown = json!({
                    "projectId": owed.project_id, "taskId": owed.task_id,
                    "sessionId": owed.session_id, "messages": owed.messages,
                });
                outside.now(json!(["owed", shown])).unwrap();
            }),
        };
        resume_suspended_sessions(&self.parts, &self.project(), options).await?;
        Ok(Value::Null)
    }

    async fn prepare(&self, values: &[Value]) -> Result<Value, AnyError> {
        let (task_id, lane_id) = (values[0].as_str().unwrap(), values[1].as_str());
        let resume = &values[2];
        let more = values.get(3).cloned().unwrap_or_default();
        let (connection, stamps) = (&self.rows.connection, &*self.rows.stamps);
        let mut task = TaskRepository::new(connection, stamps)
            .get_by_id(task_id)?
            .unwrap();
        let lanes = SwimlaneRepository::new(connection, stamps);
        let lane = lane_id.map(|id| lanes.get_by_id(id)).transpose()?.flatten();
        let given = |name: &str| resume[name].as_str().map(str::to_owned);
        let input = PrepareInput {
            task: &mut task,
            swimlane: lane.as_ref(),
            cwd: more["cwd"].as_str().unwrap_or(REPO),
            project: &self.project(),
            config: &self.world.config(),
            shell: &self.world.text("shell").unwrap(),
            resume: (!resume.is_null()).then(|| StartupResume {
                agent_session_id: text(resume, "agentSessionId"),
                record_id: given("recordId"),
                record_cwd: given("recordCwd"),
                record_permission_mode: given("recordPermissionMode"),
                session_type: given("sessionType"),
                isolated_swimlane_id: given("isolatedSwimlaneId"),
                owed_prompt: given("owedPrompt"),
            }),
            recap: &(self.parts.recap_of_project)(PROJECT),
            board_default_base_branch: more["base"].as_str(),
            has_session_record: more["hasRecord"].as_bool().unwrap_or(!resume.is_null()),
        };
        Ok(match prepare_agent_spawn(&self.parts, input).await? {
            Ok(prepared) => shown_start(&prepared),
            Err(refusal) => json!({ "ok": false, "reason": refusal.as_str() }),
        })
    }

    async fn call(&self, step: &Value) -> Result<Value, AnyError> {
        let values = step["values"].as_array().unwrap();
        match step["call"].as_str().unwrap() {
            "auto" => self.auto(values).await,
            "resume" => self.resume(values).await,
            "prepare" => self.prepare(values).await,
            other => unreachable!("no call {other}"),
        }
    }

    /// Every folder of the project.
    fn folders(&self) -> BTreeSet<String> {
        let mut folders = BTreeSet::new();
        let mut unread = vec![REPO.to_owned()];
        while let Some(folder) = unread.pop() {
            for (name, kind) in self.world.disk.entries_in(&folder).unwrap_or_default() {
                if kind == EntryKind::Directory {
                    unread.push(format!("{folder}/{name}"));
                }
            }
            folders.insert(folder);
        }
        folders
    }

    /// Lets no folder of a session be made from now on.
    fn refuse_folders(&self) {
        let next = self.rows.stamps.0.load(Ordering::Relaxed) + 1;
        for number in next..next + 10 {
            let folder = format!("{SESSIONS}/00000000-0000-4000-8000-{number:012}");
            self.world
                .disk
                .fail("write", &folder, ErrorKind::PermissionDenied);
        }
    }

    /// The sessions of the rows whose first turn answers a recap.
    fn recapped(&self, rows: &IndexMap<String, Map<String, Value>>) -> Vec<String> {
        let recaps = self.recaps.borrow();
        let ids = rows.keys().filter_map(|key| key.strip_prefix("sessions "));
        ids.filter(|id| recaps.contains(*id)).map(str::to_owned).collect()
    }

    /// What was noted of the commands that were built.
    fn noted(&self, commands: &[String]) -> Map<String, Value> {
        let noted = commands.iter().filter_map(|id| {
            let session = self.parts.holds.plan_approvals.get(id)?;
            let shown = json!({
                "bypassAvailable": session.bypass_available,
                "sessionDir": session.session_dir,
            });
            Some((id.clone(), shown))
        });
        noted.collect()
    }
}

fn resolver_of(world: &Arc<World>) -> RemoteLaunchResolver {
    RemoteLaunchResolver {
        hosts: Arc::new(HostWorld(Arc::clone(world))),
        platform: Platform::Linux,
    }
}

fn snapshot_of(world: &Arc<World>, host: &str) -> Later<Result<HelperSnapshot, HostError>> {
    let facts = Arc::clone(world);
    let snapshot = world.outside.later(json!(["snapshot", host]), move || {
        let ids: Vec<String> = read(facts.fact("alive"));
        let sessions = ids.into_iter().map(|session_id| HelperSessionRecord {
            alive: !session_id.starts_with("dead"),
            session_id,
            task_id: None,
            project_id: PROJECT.to_owned(),
            pid: 1,
            exit_code: None,
            wire_pty_id: None,
            in_alt_screen: false,
        });
        HelperSnapshot {
            owner_epoch: 1,
            daemon_pid: 1,
            daemon_started_at: NOW.to_owned(),
            sessions: sessions.collect(),
            running: None,
        }
    });
    Box::pin(async move { snapshot.await.map_err(|error| of_host(&error)) })
}

fn shown_start(prepared: &PreparedSpawn) -> Value {
    let data = json!({
        "agent": prepared.agent,
        "command": prepared.command,
        "cwd": prepared.cwd,
        "sessionRecordId": prepared.session_record_id,
        "agentSessionId": prepared.agent_session_id,
        "sessionIdCreation": prepared.session_id_creation,
        "mintedAgentSessionId": prepared.minted_agent_session_id,
        "permissionMode": prepared.permission_mode,
        "statusOutputPath": prepared.status_output_path,
        "eventsOutputPath": prepared.events_output_path,
        "extraEnv": prepared.extra_env,
        "accountId": prepared.account_id,
        "accountKind": prepared.account_kind,
        "appliedModel": prepared.applied_model,
        "appliedEffort": prepared.applied_effort,
        "shell": prepared.shell,
        "cliTarget": prepared.cli_target,
        "remote": prepared.remote,
        "resumed": prepared.resumed,
        "rematchedRecordId": prepared.rematched_record_id,
        "prompt": prepared.prompt,
        "owedPromptReplayed": prepared.owed_prompt_replayed,
        "startOver": prepared.start_over.map(|reason| reason.as_str()),
        "expiredLastActiveAt": prepared.expired_last_active_at,
        "inputInAlternateScreen": prepared.input_in_alternate_screen,
        "agentCliVersion": prepared.agent_cli_version,
        "agentCliPath": prepared.agent_cli_path,
        "resumeEvidence": prepared.resume_evidence,
    });
    json!({ "ok": true, "adapter": prepared.adapter.name(), "data": sorted(data) })
}

/// Drives the start of an app with the steps, and gives what each did.
async fn run_startup(startup: Rc<Startup>, case: &Case) -> (Value, BTreeMap<String, String>) {
    let world = &startup.world;
    let connection = &startup.rows.connection;
    let mut rows = rows_of(connection);
    let mut folders = startup.folders();
    let mut recaps = Vec::new();
    let mut noted = Map::new();
    let mut commands: Vec<String> = Vec::new();
    let mut steady = Vec::new();
    for step in case.argument::<Vec<Value>>(2) {
        if !step["call"].is_null() {
            let (keep, kept) = oneshot::channel();
            let asked = Rc::clone(&startup);
            tokio::task::spawn_local(async move { drop(keep.send(asked.call(&step).await)) });
            world.outside.answer(Ok(async move { kept.await? }));
        } else if !step["set"].is_null() {
            assign(&mut lock(&world.facts), &step["set"]);
        } else if let Some(sql) = step["sql"].as_str() {
            connection.execute_batch(sql).unwrap();
        } else if let Some(path) = step["write"].as_str() {
            world.disk.put(path, step["text"].as_str().unwrap());
        } else if let Some(path) = step["remove"].as_str() {
            let inside = format!("{path}/");
            for file in world.disk.files().into_keys() {
                if file == path || file.starts_with(&inside) {
                    world.disk.remove(&file);
                }
            }
        } else if step["noFolders"] == true {
            startup.refuse_folders();
        } else if step["shutdown"] == true {
            startup.is_shutting_down.set(true);
        } else {
            assert!(world.outside.step(&step), "no step {step}");
        }
        settle().await;

        let mut taken = world.outside.take();
        for told in taken["told"].as_array().unwrap() {
            let id = told[2]["ptySessionId"].as_str().filter(|_| told[0] == "command");
            if let Some(id) = id.filter(|id| !commands.iter().any(|known| known == id)) {
                commands.push(id.to_owned());
            }
        }
        let rows_now = rows_of(connection);
        let folders_now = startup.folders();
        let new: Vec<&String> = folders_now.difference(&folders).collect();
        // The original makes a folder with the ones above it in one call.
        let is_last = |folder: &String| !new.iter().any(|other| other.starts_with(&format!("{folder}/")));
        let made: Vec<&&String> = new.iter().filter(|folder| is_last(folder)).collect();
        let recaps_now = startup.recapped(&rows_now);
        let noted_now = startup.noted(&commands);
        taken.insert("rows".to_owned(), json!(changes(&rows, &rows_now)));
        if !made.is_empty() {
            taken.insert("made".to_owned(), json!(made));
        }
        if recaps_now != recaps {
            taken.insert("recaps".to_owned(), json!(recaps_now));
        }
        if noted_now != noted {
            taken.insert("noted".to_owned(), json!(noted_now));
        }
        steady.push(Value::Object(taken));
        (rows, folders, recaps, noted) = (rows_now, folders_now, recaps_now, noted_now);
    }
    (renamed(&Value::Array(steady)), world.disk.files())
}
