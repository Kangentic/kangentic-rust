//! The starts of an agent, told again on the port. Everything around it writes down what it is asked, as in
//! `fixtures/recordings/engine.ts`.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, CliTargets, SshCliPlace, SshRoot, WslShellSpec, WslTags,
};
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::node_path::ProcessDirectory;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;
use kangentic_agent_launch::launch::{
    CreateSessionRequest, FreshAgentSessionId, FreshLaunch, FreshSessionAgent,
    RemoteFileDeclaration, SessionIdRead, ShimLauncher, resolve_fresh_agent_session_id,
};
use kangentic_agent_launch::plan_approval::PlanApprovalSpawns;
use kangentic_agent_launch::prompt::{
    ExpiredConversationRecapInput, ExpiredConversationRecapSources, RecapGitState,
    RemoteAgentPaths, TaskVarsHost, TaskVarsInput, TemplateVars, WorkflowLines, WorkflowXmlInput,
    build_expired_conversation_recap, resolve_task_template_vars,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_database::Stamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_port_fixtures::Case;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_remote_hosts::files::host_script::{HostScriptRunner, host_script_runner};
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    AgentAccountKind, AgentExecutionServer, AgentLaunchOptionInfo, AgentProjectExecution,
    AutomationConfig, ConversationExpiredNotice, ExitSequenceStep, LaunchStartPath, ProjectRemote,
    ResolvedExecutionTarget, ResumeAccountMatch, Secret, SessionIdCreationOutcome, SessionRecord,
    SessionStartReport, SessionStatus, SessionUsage, SpawnRemote, Task,
};
use kangentic_transition_engine::StoredMode;
use kangentic_transition_engine::agent::{
    Agent, Asked, BackgroundMove, ResumePromptDelivery, StatusFile,
};
use kangentic_transition_engine::cleanup::cleanup_outside::SessionEnds;
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_transition_engine::spawn::early_agent::EarlyAgentHandle;
use kangentic_transition_engine::transition_engine::{
    AgentStart, AgentStarts, EarlyStart, FreshConversation, LaunchAgent, PulledFiles,
    RebuildCommand, ResolvedAccount, ResumedConversation, SpawnCommandOptions, SpawnOutcome,
    SpawnOverrides, StartAccounts, StartApp, StartCli, StartError, StartHosts, StartOptions,
    StartOverReason, StartParts, StartSessions, TransitionEngineConfig,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::cases;
use super::cleanup_world::{NOW_MS, PROJECT, SentReports};
use super::disk::RecordedFiles;
use super::harness::{
    CountedStamps, TestRows, TestThread, Written, assert_written, select, stated, wait_for,
};

const TASK: &str = "task-1234567890";
/// The card of every story, in the column that runs agents.
const CARD: &str = "INSERT INTO tasks (id, title, description, swimlane_id, position, created_at, updated_at, display_id)
    VALUES ('task-1234567890', 'Fix the login', 'It loses the text.', '00000000-0000-4000-8000-000000000003', 0, 't', 't', 12)";
const HOST: &str = "host-1234567";
const HOST_FOLDER: &str = "/home/dev/project";

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AgentFacts {
    cli: Option<Cli>,
    trust_fails: Option<String>,
    build_fails: Option<String>,
    input_box: Option<bool>,
    types_fresh_prompt: bool,
    types_resume_prompt: bool,
    caller_id: bool,
    creates: Option<Value>,
    restores_mode: bool,
    approves_plans: bool,
    exit_sequence: Option<Vec<ExitSequenceStep>>,
    env: Option<Environment>,
    launch_options: Vec<LaunchOption>,
    host_files: bool,
    /// No story has it, because their hosts are made up.
    remote_cli_name: Option<String>,
    /// The agent has background sessions, and reads them from its session starts. No story has it.
    #[serde(skip)]
    keeps_background: bool,
}

#[derive(Clone, Deserialize)]
struct Cli {
    found: bool,
    path: Option<String>,
    version: Option<String>,
}

#[derive(Clone, Deserialize)]
struct LaunchOption {
    id: String,
    default: bool,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct OutsideFacts {
    shell: Option<String>,
    host: Option<Value>,
    pull_fails: Option<String>,
    push_fails: Option<String>,
    account: Option<Account>,
    account_fails: Option<String>,
    spawns: Option<SessionStatus>,
    spawn_fails: Option<String>,
    transcript: Option<String>,
    head: Option<Value>,
    plan_mode: Option<StoredMode>,
    free_slots: Option<u32>,
    has_session: bool,
    column_full: bool,
    hidden: Option<bool>,
    at_input: Option<bool>,
    adopts: Option<bool>,
    reported_agent_session_id: Option<String>,
    dev_port: Option<u16>,
    /// Its scripts run on a host. No story of a start has it.
    scripts_on_host: bool,
    /// Files on top of the recorded ones. No story has them.
    #[serde(skip)]
    files: BTreeMap<String, String>,
}

impl OutsideFacts {
    pub fn for_automations(dev_port: Option<u16>, scripts_on_host: bool) -> Self {
        Self {
            dev_port,
            scripts_on_host,
            ..Self::default()
        }
    }
}

#[derive(Clone, Deserialize)]
struct Account {
    id: String,
    kind: AgentAccountKind,
    env: Environment,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
struct Overrides {
    agent: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    account_id: Option<String>,
    session_start_context: Option<String>,
    isolated_swimlane_id: Option<String>,
    force_fresh: bool,
    start_path: Option<LaunchStartPath>,
    resume_only: bool,
    keep_session_mode: bool,
    #[serde(deserialize_with = "stated")]
    owed_opening: Option<Option<String>>,
    carried_message_joins_template: bool,
    first_message: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
struct Start {
    permission: Option<StoredMode>,
    skip_template: bool,
    resume_prompt: Option<String>,
    agent: Option<String>,
    prefix: Option<String>,
    overrides: Overrides,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
struct Early {
    permission: Option<StoredMode>,
    agent: Option<String>,
    overrides: Overrides,
    start_path: Option<LaunchStartPath>,
    folder: Option<String>,
}

#[derive(Deserialize)]
struct Legacy {
    config: AutomationConfig,
    permission: Option<StoredMode>,
    agent: Option<String>,
    #[serde(default)]
    overrides: Overrides,
}

#[derive(Deserialize)]
struct Rebuild {
    model: Option<String>,
    effort: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Early(Box<Early>),
    Start(Box<Start>),
    Legacy(Box<Legacy>),
    Rebuild(Rebuild),
    Wait(u32),
    Sql(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Story {
    #[serde(default)]
    sql: Vec<String>,
    #[serde(default)]
    config: Map<String, Value>,
    #[serde(default)]
    agent: AgentFacts,
    #[serde(default)]
    outside: OutsideFacts,
    call_off_at: Option<String>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    permission_mode: StoredMode,
    project_path: Option<String>,
    project_id: String,
    project_name: Option<String>,
    design_guide: String,
    mcp_server_enabled: Option<bool>,
    browser_automation_enabled: Option<bool>,
    mcp_server_url: Option<String>,
    mcp_server_token: Option<Secret>,
    default_agent: String,
    cli_path_overrides: indexmap::IndexMap<String, Option<String>>,
    execution_servers: indexmap::IndexMap<String, AgentExecutionServer>,
    execution: indexmap::IndexMap<String, AgentProjectExecution>,
    launch_options: indexmap::IndexMap<String, indexmap::IndexMap<String, bool>>,
}

/// The settings of every story, with the story's own in their place. `undefined` takes one away.
fn config_of(case: &Case, own: Map<String, Value>) -> TransitionEngineConfig {
    let mut settings = json!({
        "permissionMode": "default", "projectPath": PROJECT, "projectId": "project-1", "projectName": "Repo",
        "designGuide": "", "mcpServerEnabled": true, "browserAutomationEnabled": false,
        "mcpServerUrl": "http://127.0.0.1:4000/mcp/project-1", "mcpServerToken": "token",
        "defaultAgent": "fake", "cliPathOverrides": {}, "executionServers": {}, "execution": {},
        "launchOptions": {},
    });
    let recorded = case.raw_argument(0).and_then(|story| story.get("config"));
    let stated = recorded.and_then(Value::as_object);
    for name in stated.into_iter().flat_map(Map::keys) {
        settings[name] = own.get(name).cloned().unwrap_or(Value::Null);
    }
    let config: Config = serde_json::from_value(settings).unwrap();
    TransitionEngineConfig {
        permission_mode: config.permission_mode,
        project_path: config.project_path,
        project_id: config.project_id,
        project_name: config.project_name,
        design_guide: config.design_guide,
        default_base_branch: "main".to_owned(),
        mcp_server_enabled: config.mcp_server_enabled,
        browser_automation_enabled: config.browser_automation_enabled,
        mcp_server_url: config.mcp_server_url,
        mcp_server_token: config.mcp_server_token,
        default_agent: config.default_agent,
        cli_path_overrides: config.cli_path_overrides,
        execution_servers: config.execution_servers,
        execution: config.execution,
        launch_options: config.launch_options,
    }
}

/// What was asked, in order. A start is called off as soon as the step it names is asked.
#[derive(Clone)]
pub struct Notes {
    log: Arc<Mutex<Vec<Value>>>,
    call_off_at: Option<String>,
    stop: CancellationToken,
}

impl Notes {
    pub fn new(call_off_at: Option<String>) -> Self {
        Self {
            log: Arc::default(),
            call_off_at,
            stop: CancellationToken::new(),
        }
    }

    /// `entry` is the step, and what it was asked with.
    pub fn note(&self, entry: Value) {
        let is_last =
            self.call_off_at.is_some() && entry[0].as_str() == self.call_off_at.as_deref();
        self.log.lock().unwrap().push(entry);
        if is_last {
            self.stop.cancel();
        }
    }

    pub fn entries(&self) -> Vec<Value> {
        self.log.lock().unwrap().clone()
    }
}

/// With its keys in order, as the recording has them.
pub fn sorted(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let members: BTreeMap<String, Value> = members.into_iter().collect();
            let members = members
                .into_iter()
                .map(|(key, member)| (key, sorted(member)));
            Value::Object(members.collect())
        }
        Value::Array(values) => values.into_iter().map(sorted).collect(),
        other => other,
    }
}

fn failure(message: &str) -> Caught {
    Caught::named("Error", message)
}

fn fails_with(message: Option<&String>) -> Result<(), Caught> {
    message.map_or(Ok(()), |message| Err(failure(message)))
}

fn kind_of(place: Option<&CliPlace>) -> Option<&'static str> {
    place.map(|place| if place.is_ssh() { "ssh" } else { "wsl" })
}

/// Makes ids off the main thread, as an adapter does.
struct IdMaker {
    notes: Notes,
    creates: Option<Value>,
}

impl FreshSessionAgent for IdMaker {
    type Failure = ();

    fn supports_caller_session_id(&self) -> bool {
        false
    }

    fn can_create_session_id(&self) -> bool {
        self.creates.is_some()
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<()> {
        let launch = request.server.as_ref().map(|(_, launch)| {
            let mut said = json!({ "permissionMode": launch.permission_mode });
            if let Some(non_interactive) = launch.non_interactive {
                said["nonInteractive"] = json!(non_interactive);
            }
            if let Some(prompt) = &launch.prompt {
                said["prompt"] = json!(prompt);
            }
            said
        });
        let url = request.server.as_ref().map(|(server, _)| &server.url);
        let place = kind_of(request.place.as_ref());
        let (cli_path, folder) = (&request.cli_path, &request.working_directory);
        self.notes
            .note(json!(["create-id", cli_path, folder, place, url, launch]));
        let answer = match self.creates.clone() {
            Some(Value::String(_)) | None => Err(()),
            Some(creation) => Ok(serde_json::from_value(creation).unwrap()),
        };
        Box::pin(async move { answer })
    }

    fn abandon_fresh_session(&self, session_id: &str, server: &ResolvedExecutionTarget) {
        self.notes
            .note(json!(["abandon-id", session_id, server.url]));
    }
}

struct FakeParser(&'static str, Notes);

impl AgentParser for FakeParser {
    fn name(&self) -> Option<String> {
        Some(self.0.to_owned())
    }

    fn remove_hooks(&self, directory: &str, session_id: &str) -> Result<(), Caught> {
        self.1.note(json!(["release", directory, session_id]));
        Ok(())
    }
}

struct FakeAgent {
    name: &'static str,
    facts: AgentFacts,
    launch_options: Vec<AgentLaunchOptionInfo>,
    notes: Notes,
    ids: Arc<IdMaker>,
    stamps: CountedStamps,
}

impl Agent for FakeAgent {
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
        self.facts.keeps_background
    }

    fn status_file(&self) -> Option<&dyn StatusFile> {
        self.facts
            .keeps_background
            .then_some(self as &dyn StatusFile)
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
        if self.facts.types_resume_prompt {
            ResumePromptDelivery::Typed
        } else {
            ResumePromptDelivery::CommandLine
        }
    }

    fn types_fresh_prompt(&self) -> bool {
        self.facts.types_fresh_prompt
    }

    fn locate_session_history_file<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliPlace>,
        _: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        Box::pin(async { Ok(None) })
    }
}

impl StatusFile for FakeAgent {
    fn parse_status(&self, _: &str) -> Option<SessionUsage> {
        None
    }

    fn reads_session_starts(&self) -> bool {
        true
    }

    fn parse_session_start(&self, hook_context: &str) -> Option<SessionStartReport> {
        serde_json::from_str(hook_context).ok()
    }

    fn confirms_background_move<'a>(&'a self, _: BackgroundMove<'a>) -> Option<Asked<'a, bool>> {
        None
    }
}

const HOST_FILES: RemoteFileDeclaration = RemoteFileDeclaration {
    home: &[".fake.json"],
    project: &[],
    private: &[],
};

impl LaunchAgent for FakeAgent {
    fn name(&self) -> &str {
        self.name
    }

    fn display_name(&self) -> &str {
        "Fake Agent"
    }

    fn session_type(&self) -> &str {
        "fake_agent"
    }

    fn parser(&self) -> Rc<dyn AgentParser> {
        Rc::new(FakeParser(self.name, self.notes.clone()))
    }

    fn supports_plan_auto_approval(&self) -> bool {
        self.facts.approves_plans
    }

    fn restores_permission_mode_on_resume(&self) -> bool {
        self.facts.restores_mode
    }

    fn supports_caller_session_id(&self) -> bool {
        self.facts.caller_id
    }

    fn tells_if_first_prompt_may_be_typed(&self) -> bool {
        self.facts.input_box.is_some()
    }

    fn first_prompt_may_be_typed(&self, _: &SpawnCommandOptions) -> bool {
        self.facts.input_box.unwrap_or(false)
    }

    fn launch_options(&self) -> &[AgentLaunchOptionInfo] {
        &self.launch_options
    }

    fn exit_sequence(&self) -> Vec<ExitSequenceStep> {
        let interrupt = || vec![ExitSequenceStep::Keys("\u{3}".to_owned())];
        self.facts.exit_sequence.clone().unwrap_or_else(interrupt)
    }

    fn remote_cli_name(&self) -> Option<&str> {
        self.facts.remote_cli_name.as_deref()
    }

    fn remote_files(&self) -> Option<&RemoteFileDeclaration> {
        self.facts.host_files.then_some(&HOST_FILES)
    }

    fn detect<'a>(&'a self, cli_path_override: Option<&'a str>) -> Asked<'a, AgentInfo> {
        self.notes.note(json!(["detect", cli_path_override]));
        let installed = Cli {
            found: true,
            path: Some("/usr/bin/fake".to_owned()),
            version: Some("1.2.3".to_owned()),
        };
        let cli = self.facts.cli.clone().unwrap_or(installed);
        let info = AgentInfo {
            found: cli.found,
            path: cli.path,
            version: cli.version,
            ..AgentInfo::default()
        };
        Box::pin(async { Ok(info) })
    }

    fn ensure_trust<'a>(&'a self, cwd: &'a str, target: Option<&'a CliTarget>) -> Asked<'a, ()> {
        let place = kind_of(target.map(CliTarget::place));
        self.notes.note(json!(["trust", cwd, place]));
        Box::pin(async { fails_with(self.facts.trust_fails.as_ref()) })
    }

    fn fresh_session_id<'a>(
        &'a self,
        conversation: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, FreshAgentSessionId> {
        // The original's ids are counted in the recording, so its random ones are not made here.
        if self.facts.caller_id {
            let made = FreshAgentSessionId {
                agent_session_id: Some(self.stamps.new_id()),
                session_id_creation: SessionIdCreationOutcome::NotAsked,
            };
            return Box::pin(async { made });
        }
        Box::pin(async move {
            let mode = serde_json::to_value(conversation.permission_mode).unwrap();
            let launch = FreshLaunch {
                permission_mode: serde_json::from_value(mode).unwrap(),
                non_interactive: conversation.non_interactive,
                prompt: conversation.prompt.map(str::to_owned),
            };
            resolve_fresh_agent_session_id(
                &self.ids,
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
        self.ids.abandon_fresh_session(agent_session_id, server);
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let mut asked = serde_json::to_value(options).unwrap();
        let members = asked.as_object_mut().unwrap();
        members.remove("cliTarget");
        members.insert("place".to_owned(), json!(kind_of(options.place())));
        self.notes.note(json!(["build", sorted(asked)]));
        fails_with(self.facts.build_fails.as_ref())?;
        let or_dash = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".to_owned());
        let prompt = options.prompt.as_ref();
        Ok(format!(
            "\"{}\" {} {} {} {}{}",
            options.agent_path,
            if options.resume {
                "--resume"
            } else {
                "--session-id"
            },
            options.session_id.as_deref().unwrap_or("none"),
            or_dash(&options.model),
            or_dash(&options.effort),
            prompt.map_or_else(String::new, |prompt| format!(" \"{prompt}\"")),
        ))
    }

    fn build_env(&self, _: &SpawnCommandOptions) -> Result<Option<Environment>, Caught> {
        Ok(self.facts.env.clone())
    }
}

/// Everything around the engine but its agent.
struct Outside {
    facts: OutsideFacts,
    stamps: CountedStamps,
    notes: Notes,
    spawned: RefCell<Vec<(String, Option<RebuildCommand>)>>,
    recapped: RefCell<HashSet<String>>,
    /// The sessions with files of a host.
    with_files: Rc<RefCell<HashSet<String>>>,
}

impl SessionEnds for Outside {
    fn kill(&self, session_id: &str) -> Result<(), Caught> {
        self.notes.note(json!(["kill", session_id]));
        Ok(())
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.notes.note(json!(["await-exit", session_id]));
        Box::pin(async { Ok(()) })
    }

    fn remove(&self, session_id: &str) -> Result<(), Caught> {
        self.notes.note(json!(["remove", session_id]));
        Ok(())
    }
}

impl StartSessions for Outside {
    fn shell(&self) -> LocalBoxFuture<'_, Result<String, Caught>> {
        self.notes.note(json!(["shell"]));
        let shell = self.facts.shell.clone();
        Box::pin(async { Ok(shell.unwrap_or_else(|| "bash".to_owned())) })
    }

    fn spawn(&self, start: AgentStart) -> LocalBoxFuture<'_, Result<SessionStatus, Caught>> {
        let AgentStart { request, rebuild } = start;
        let mut asked = serde_json::to_value(&request.input).unwrap();
        asked["rebuilds"] = json!(rebuild.is_some());
        asked["parsedBy"] = json!(request.agent.and_then(|agent| agent.name()));
        self.notes.note(json!(["spawn", sorted(asked)]));
        let id = request.input.id.unwrap();
        self.spawned.borrow_mut().push((id, rebuild));
        let status = self.facts.spawns.unwrap_or(SessionStatus::Running);
        Box::pin(async move { fails_with(self.facts.spawn_fails.as_ref()).map(|()| status) })
    }

    fn mark_idle(&self, session_id: &str) {
        self.notes.note(json!(["idle", session_id]));
    }

    fn reported_transcript_path(&self, session_id: &str) -> Option<String> {
        self.notes.note(json!(["transcript", session_id]));
        self.facts.transcript.clone()
    }

    fn reannounce_open_turn(&self, session_id: &str) {
        self.notes.note(json!(["reannounce", session_id]));
    }

    fn is_hidden_until_adopted(&self, session_id: &str) -> bool {
        self.notes.note(json!(["is-hidden", session_id]));
        self.facts.hidden.unwrap_or(true)
    }

    fn await_alt_screen<'a>(
        &'a self,
        session_id: &'a str,
        wait: Duration,
        _: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, bool> {
        let budget = u64::try_from(wait.as_millis()).unwrap();
        self.notes.note(json!(["await-screen", session_id, budget]));
        Box::pin(async { self.facts.at_input.unwrap_or(true) })
    }

    fn adopt(&self, session_id: &str) -> bool {
        self.notes.note(json!(["adopt", session_id]));
        self.facts.adopts.unwrap_or(true)
    }

    fn agent_session_id(&self, _: &str) -> Option<String> {
        self.facts.reported_agent_session_id.clone()
    }

    fn has_free_agent_slot(&self) -> bool {
        self.facts.free_slots != Some(0)
    }

    fn has_session_for_task(&self, _: &str) -> bool {
        self.facts.has_session
    }

    fn column_blocks(&self, task_id: &str, project_id: &str) -> bool {
        let asked = json!({ "taskId": task_id, "projectId": project_id });
        self.notes.note(json!(["column-blocks", asked]));
        self.facts.column_full
    }
}

/// What the accounts' own functions of the original do is written out here, until their crate lands.
impl StartAccounts for Outside {
    fn resolve<'a>(
        &'a self,
        agent_name: &'a str,
        chosen: Option<&'a str>,
        conversation: Option<Option<&'a str>>,
        resume: Option<ResumedConversation<'a>>,
    ) -> LocalBoxFuture<'a, Option<ResolvedAccount>> {
        let conversation =
            conversation.map_or_else(|| json!("no conversation"), |account| json!(account));
        let resume = resume
            .map(|resume| json!({ "agentSessionId": resume.agent_session_id, "cwd": resume.cwd }));
        self.notes
            .note(json!(["account", agent_name, chosen, conversation, resume]));
        let account = self.facts.account.clone();
        let account = account.filter(|_| self.facts.account_fails.is_none());
        let resolved = account.map(|account| ResolvedAccount {
            id: account.id,
            agent: agent_name.to_owned(),
            kind: account.kind,
            env: account.env,
        });
        Box::pin(async { resolved })
    }

    fn conversation_account(
        &self,
        records: &[SessionRecord],
        agent_session_id: Option<&str>,
        is_resume: bool,
    ) -> Option<Option<String>> {
        let id = agent_session_id.filter(|id| is_resume && !id.is_empty())?;
        let mut records = records.iter();
        let record = records.find(|record| record.agent_session_id.as_deref() == Some(id));
        Some(record.and_then(|record| record.account_id.clone().flatten()))
    }

    fn resume_match(
        &self,
        conversation: Option<Option<&str>>,
        account: Option<&ResolvedAccount>,
    ) -> ResumeAccountMatch {
        let (Some(conversation), Some(account)) = (conversation, account) else {
            return ResumeAccountMatch::None;
        };
        let is_same = conversation.map_or(account.kind == AgentAccountKind::Default, |id| {
            id == account.id
        });
        if is_same {
            ResumeAccountMatch::Same
        } else {
            ResumeAccountMatch::Changed
        }
    }

    fn session_env(
        &self,
        agent_env: Option<Environment>,
        account: Option<&ResolvedAccount>,
    ) -> Option<Environment> {
        let Some(account) = account.filter(|account| !account.env.is_empty()) else {
            return agent_env;
        };
        let mut env = agent_env.unwrap_or_default();
        env.extend(account.env.clone());
        Some(env)
    }

    fn stop_background_session(
        &self,
        agent: &Rc<dyn LaunchAgent>,
        agent_session_id: &str,
        cli_path: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Caught>> {
        self.notes.note(json!([
            "stop-background",
            agent.name(),
            agent_session_id,
            cli_path
        ]));
        Box::pin(async { Ok(true) })
    }
}

struct FakeFiles {
    notes: Notes,
    push_fails: Option<String>,
    with_files: Rc<RefCell<HashSet<String>>>,
}

impl PulledFiles for FakeFiles {
    fn push<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<(), Caught>> {
        self.with_files.borrow_mut().insert(session_id.to_owned());
        self.notes.note(json!(["push"]));
        Box::pin(async { fails_with(self.push_fails.as_ref()) })
    }

    fn abandon(&self) {
        self.notes.note(json!(["abandon-files"]));
    }
}

impl Outside {
    fn project_hosts(&self) -> ProjectHosts {
        let is_on_host = self.facts.scripts_on_host;
        ProjectHosts {
            platform: Platform::Linux,
            remote_of_project: Arc::new(move |_| {
                Ok(is_on_host.then(|| ProjectRemote {
                    host_id: HOST.to_owned(),
                    path: HOST_FOLDER.to_owned(),
                }))
            }),
            access: Arc::new(|_| None),
        }
    }

    /// Whether the project is on a host. A host that is away fails.
    fn ask_host(&self, cwd: &str) -> Result<bool, Caught> {
        let Some(host) = &self.facts.host else {
            return Ok(false);
        };
        self.notes.note(json!(["host", cwd]));
        host.as_str()
            .map_or(Ok(true), |problem| Err(failure(problem)))
    }
}

impl StartHosts for Outside {
    fn find_cli<'a>(
        &'a self,
        _: Option<&'a str>,
        cwd: &'a str,
        agent: &'a dyn LaunchAgent,
        cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Caught>> {
        Box::pin(async move {
            if self.ask_host(cwd)? {
                let place = CliPlace::Ssh(SshCliPlace {
                    host_id: HOST.to_owned(),
                    home: "/home/dev".to_owned(),
                    shell_name: "bash".to_owned(),
                    local_home: "/mirror".to_owned(),
                    roots: vec![SshRoot {
                        local: PROJECT.to_owned(),
                        host: HOST_FOLDER.to_owned(),
                    }],
                    linux_cli_path: Some("fake".to_owned()),
                    files: None,
                });
                return Ok(Some(StartCli {
                    cli_path: "fake".to_owned(),
                    cli_target: Some(CliTarget::new(place, "fake".to_owned())),
                    remote: Some(SpawnRemote {
                        host_id: HOST.to_owned(),
                        cwd: cwd.replace(PROJECT, HOST_FOLDER),
                        shell_name: "bash".to_owned(),
                    }),
                    version: None,
                }));
            }
            let info = agent.detect(cli_path_override).await?;
            let path = info.path.filter(|path| info.found && !path.is_empty());
            Ok(path.map(|cli_path| StartCli {
                cli_path,
                cli_target: None,
                remote: None,
                version: info.version,
            }))
        })
    }

    fn runs_on_host<'a>(
        &'a self,
        _: Option<&'a str>,
        cwd: &'a str,
        _: &'a dyn LaunchAgent,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        let answer = self.ask_host(cwd);
        Box::pin(async { answer })
    }

    fn attachments_on_host<'a>(
        &'a self,
        _: Option<&'a str>,
        local_paths: &'a [String],
        attachments_text: Option<String>,
        _: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        // No host answers in a recording, so no file gets there.
        let not_copied = "\n(Not copied to this host, so not readable here: a.png. this project's host is not available)";
        let text = if local_paths.is_empty() {
            attachments_text
        } else {
            Some(not_copied.to_owned())
        };
        Box::pin(async { Ok(text) })
    }

    fn pull_files<'a>(
        &'a self,
        files: Option<&'a RemoteFileDeclaration>,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> LocalBoxFuture<'a, Result<Option<Rc<dyn PulledFiles>>, Caught>> {
        Box::pin(async move {
            if files.is_none() || !place.is_some_and(CliPlace::is_ssh) {
                return Ok(None);
            }
            self.notes.note(json!(["pull", cwd]));
            fails_with(self.facts.pull_fails.as_ref())?;
            let pulled: Rc<dyn PulledFiles> = Rc::new(FakeFiles {
                notes: self.notes.clone(),
                push_fails: self.facts.push_fails.clone(),
                with_files: Rc::clone(&self.with_files),
            });
            Ok(Some(pulled))
        })
    }

    fn script_runner(
        &self,
        project_path: Option<&str>,
        local_folder: &str,
    ) -> Result<Option<HostScriptRunner>, Caught> {
        Ok(host_script_runner(&self.project_hosts(), project_path, local_folder).unwrap())
    }
}

struct VarsHost(ProjectHosts);

struct PathsThere(AgentPaths);

impl RemoteAgentPaths for PathsThere {
    fn project_folder(&self) -> String {
        self.0.project_folder.clone()
    }

    fn to_agent(&self, path: &str) -> String {
        self.0.to_agent(path)
    }
}

impl TaskVarsHost for VarsHost {
    fn remote_paths(&self, project_path: &str) -> Option<Box<dyn RemoteAgentPaths + '_>> {
        let paths = self.0.paths_of(project_path).unwrap();
        paths
            .host_id
            .is_some()
            .then(|| Box::new(PathsThere(paths)) as Box<dyn RemoteAgentPaths>)
    }

    fn issue_link_servers(&self) -> IssueLinkServers {
        IssueLinkServers::default()
    }

    fn design_guide_block(&self, _: &str) -> String {
        String::new()
    }

    fn workflow_lines(&self) -> WorkflowLines<'_> {
        WorkflowLines {
            needs_owner: "",
            no_changes: "",
        }
    }
}

/// A recap that finds nothing about the task.
struct NothingKept;

impl ExpiredConversationRecapSources for NothingKept {
    type Failure = String;

    async fn read_task_summary(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    async fn read_conversation_tail(&self, _: &str, _: usize) -> Result<Option<String>, String> {
        Ok(None)
    }

    async fn read_git_state(&self, _: &str, _: &str) -> Result<Option<RecapGitState>, String> {
        Ok(None)
    }
}

impl StartApp for Outside {
    fn template_vars(&self, input: &TaskVarsInput<'_>) -> TemplateVars {
        resolve_task_template_vars(input, &VarsHost(self.project_hosts()))
    }

    fn workflow_facts(&self, _: &Task, _: &str) -> Option<WorkflowXmlInput> {
        None
    }

    fn dev_port(&self, _: &str) -> Option<u16> {
        self.facts.dev_port
    }

    fn expired_recap<'a>(
        &'a self,
        input: &'a ExpiredConversationRecapInput,
    ) -> LocalBoxFuture<'a, String> {
        Box::pin(build_expired_conversation_recap(input, &NothingKept))
    }

    fn start_head<'a>(
        &'a self,
        cwd: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        let answer = self.facts.head.as_ref().map(|head| {
            self.notes.note(json!(["head", cwd]));
            head.as_str()
                .map(str::to_owned)
                .ok_or_else(|| failure("no git"))
        });
        Box::pin(async { answer.transpose() })
    }

    fn conversation_expired(&self, notice: ConversationExpiredNotice) {
        self.notes.note(json!(["expired", notice]));
    }

    fn note_typed(&self, project_id: &str, session_id: &str, text: &str) {
        // The ledger of the original leaves out a blank text, and gives the row of any other an id.
        if !text.trim().is_empty() {
            self.notes
                .note(json!(["typed", project_id, session_id, text]));
            self.stamps.new_id();
        }
    }

    fn mark_recap(&self, session_id: &str) {
        self.recapped.borrow_mut().insert(session_id.to_owned());
    }

    fn caller_url(&self, server_url: Option<&str>, session_id: &str) -> Option<String> {
        let url = server_url.filter(|url| !url.is_empty())?;
        Some(format!("{url}/{session_id}"))
    }
}

/// Nothing here may start a program.
struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

struct NoTags;

impl WslTags for NoTags {
    fn list_in_wsl_env(
        &self,
        environment: Environment,
        _: &[String],
        _: Option<&str>,
    ) -> Environment {
        environment
    }

    fn parse_wsl_shell_spec(&self, _: &str) -> Option<WslShellSpec> {
        None
    }

    fn parse_default_distro(&self, _: &str) -> Option<String> {
        None
    }
}

fn overrides_of(given: Overrides, early: Option<&Rc<EarlyAgentHandle>>) -> SpawnOverrides {
    let owed_prompt_opening = given.owed_opening.map(|opening| {
        let opening_of = move |owed: Option<&str>| -> Option<String> {
            let opening = opening.as_ref()?;
            Some(opening.replacen("<owed>", owed.unwrap_or("nothing"), 1))
        };
        Rc::new(opening_of) as Rc<dyn Fn(Option<&str>) -> Option<String>>
    });
    SpawnOverrides {
        agent: given.agent,
        model: given.model,
        effort: given.effort,
        account_id: given.account_id,
        session_start_context: given.session_start_context,
        isolated_swimlane_id: given.isolated_swimlane_id,
        force_fresh: given.force_fresh,
        early_agent: early.cloned(),
        start_path: given.start_path,
        resume_only: given.resume_only,
        keep_session_mode: given.keep_session_mode,
        owed_prompt_opening,
        carried_message_joins_template: given.carried_message_joins_template,
        first_message: given.first_message,
    }
}

/// `was_adopted` is for a start that took an early agent over, which names an opening it has none of.
fn answer_of(result: Result<SpawnOutcome, StartError>, was_adopted: bool) -> Value {
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) => return problem(&error),
    };
    let mut answer = json!({
        "startOver": outcome.start_over.map(StartOverReason::as_str),
        "recapOnly": outcome.recap_only,
        "unsentPrompt": outcome.unsent_prompt,
    });
    if outcome.typed_opening.is_some() || was_adopted {
        answer["typedOpening"] = json!(outcome.typed_opening);
    }
    if outcome.declined {
        answer["declined"] = json!(true);
    }
    answer
}

fn problem(error: &StartError) -> Value {
    match error {
        StartError::CalledOff(_) => json!({ "threw": "called off" }),
        other => json!({ "threw": other.to_string() }),
    }
}

/// `isSlashCommand`, which another crate ports.
fn is_slash_command(message: &str) -> bool {
    let name = message.trim_start().strip_prefix('/').unwrap_or_default();
    let is_in_name = |letter: char| letter.is_ascii_alphanumeric() || "_:.-".contains(letter);
    let after = name.trim_start_matches(is_in_name);
    name.starts_with(|letter: char| letter.is_ascii_alphabetic())
        && !after.starts_with(|letter: char| !letter.is_whitespace())
}

pub fn fake_agent(
    name: &'static str,
    facts: AgentFacts,
    notes: &Notes,
    stamps: &CountedStamps,
) -> Rc<dyn LaunchAgent> {
    let option = |option: &LaunchOption| AgentLaunchOptionInfo {
        id: option.id.clone(),
        label: String::new(),
        description: String::new(),
        default: option.default,
    };
    Rc::new(FakeAgent {
        name,
        launch_options: facts.launch_options.iter().map(option).collect(),
        ids: Arc::new(IdMaker {
            notes: notes.clone(),
            creates: facts.creates.clone(),
        }),
        facts,
        notes: notes.clone(),
        stamps: stamps.clone(),
    })
}

/// Looks for no program, because nothing may start one.
pub fn cli_targets(platform: Platform) -> Arc<CliTargets> {
    let nothing_runs = Arc::new(|_args, _timeout| {
        let none = ExecOutput {
            stdout: String::new(),
            stderr: String::new(),
        };
        Box::pin(async move { Ok(none) }) as _
    });
    let distros = Arc::new(WslDistros::new(nothing_runs, Arc::new(SystemClock)));
    let off_main = Arc::new(OffMain::new(Arc::new(NoProcesses), platform, None));
    Arc::new(CliTargets::new(
        off_main,
        distros,
        Arc::new(NoTags),
        platform,
    ))
}

/// An engine with everything around it made up.
pub struct World {
    pub engine: AgentStarts,
    pub notes: Notes,
    thread: TestThread,
    outside: Rc<Outside>,
    plan_approvals: Arc<PlanApprovalSpawns>,
}

impl World {
    /// `config` is the story's own, of the `case` it was recorded in.
    pub fn new(
        case: &Case,
        rows: &Rc<TestRows>,
        config: Map<String, Value>,
        agent_facts: AgentFacts,
        outside: OutsideFacts,
        platform: Platform,
        call_off_at: Option<String>,
    ) -> Self {
        let notes = Notes::new(call_off_at);
        let thread = TestThread::starting_at(NOW_MS);
        let config = config_of(case, config);
        let outside = Rc::new(Outside {
            facts: outside,
            stamps: rows.stamps.clone(),
            notes: notes.clone(),
            spawned: RefCell::default(),
            recapped: RefCell::default(),
            with_files: Rc::default(),
        });
        let agents = ["fake", "other"]
            .map(|name| fake_agent(name, agent_facts.clone(), &notes, &rows.stamps));
        let plan_approvals = Arc::new(PlanApprovalSpawns::new());
        let plan_mode = outside.facts.plan_mode.clone();
        plan_approvals.set_mode_resolver(move |_, _| Ok(plan_mode.clone()));
        let mut files = case.files().clone();
        files.extend(outside.facts.files.clone());
        let files = Arc::new(RecordedFiles::of(&files));
        let off_main = Arc::new(OffMain::new(Arc::new(NoProcesses), platform, None));
        let (settled, with_files) = (notes.clone(), Rc::clone(&outside.with_files));
        let engine = AgentStarts::new(StartParts {
            config: Rc::new(move || Ok(config.clone())),
            rows: rows.clone(),
            stamps: Rc::new(rows.stamps.clone()),
            timers: Rc::clone(&thread.main.timers),
            agents: Rc::new(move |name| agents.iter().find(|agent| agent.name() == name).cloned()),
            sessions: outside.clone(),
            accounts: outside.clone(),
            hosts: outside.clone(),
            app: outside.clone(),
            holds: Rc::new(CommandHolds {
                plan_approvals: Arc::clone(&plan_approvals),
                reporter: Arc::new(ChokepointReporter::new(
                    "handler_step",
                    Arc::new(SentReports::default()),
                )),
                settle_host_files: Box::new(move |session_id| {
                    if with_files.borrow_mut().remove(session_id) {
                        settled.note(json!(["settle-files"]));
                    }
                }),
            }),
            is_slash_command: Rc::new(is_slash_command),
            shims: Arc::new(ShimLauncher::new(
                Arc::clone(&off_main),
                files.clone(),
                Arc::new(Environment::default),
                platform,
            )),
            cli_targets: cli_targets(platform),
            disk: SessionDisk { files, platform },
            app_folder: Rc::new(ProcessDirectory),
        });
        Self {
            engine,
            notes,
            thread,
            outside,
            plan_approvals,
        }
    }
}

async fn tell(case: &Case, platform: Platform) -> Value {
    let story: Story = case.argument(0);
    let rows = TestRows::with_rows(&[CARD.to_owned()]);
    for statement in &story.sql {
        rows.execute(statement);
    }
    let World {
        engine,
        notes,
        thread,
        outside,
        plan_approvals,
    } = World::new(
        case,
        &rows,
        story.config,
        story.agent,
        story.outside,
        platform,
        story.call_off_at,
    );

    let mut early: Option<Rc<EarlyAgentHandle>> = None;
    let mut answers = Vec::new();
    for step in story.steps {
        let before = notes.entries().len();
        let was_adopted = || {
            let asked = notes.entries().split_off(before);
            let has = |step: &str| asked.iter().any(|entry| entry[0] == step);
            has("adopt") && !has("kill")
        };
        let card = {
            let rows: &dyn ProjectRows = &*rows;
            rows.read(|connection, stamps| TaskRepository::new(connection, stamps).get_by_id(TASK))
        };
        let card: Task = card.unwrap().unwrap();
        let stop = &notes.stop;
        let answer = match step {
            Step::Sql(statement) => {
                rows.execute(&statement);
                Value::Null
            }
            Step::Wait(milliseconds) => {
                thread.advance(milliseconds.into());
                rows.stamps.wait(milliseconds);
                Value::Null
            }
            Step::Rebuild(settings) => {
                let last = outside.spawned.borrow().last().cloned();
                let rebuild = last.and_then(|(_, rebuild)| rebuild).unwrap();
                json!(rebuild(settings.model.as_deref(), settings.effort.as_deref()).unwrap())
            }
            Step::Legacy(legacy) => {
                let overrides = overrides_of(legacy.overrides, early.as_ref());
                let (mode, other) = (legacy.permission.as_ref(), legacy.agent.as_deref());
                let result = engine
                    .start_for_automation(&legacy.config, &card, mode, other, &overrides, stop)
                    .await;
                answer_of(result, was_adopted())
            }
            Step::Start(start) => {
                let options = StartOptions {
                    permission_override: start.permission.as_ref(),
                    resume_prompt: start.resume_prompt.as_deref(),
                    agent_override: start.agent.as_deref(),
                    handoff_prompt_prefix: start.prefix.as_deref(),
                    overrides: &overrides_of(start.overrides, early.as_ref()),
                    signal: stop,
                };
                let result = engine.start(&card, start.skip_template, options).await;
                answer_of(result, was_adopted())
            }
            Step::Early(facts) => {
                let start = EarlyStart {
                    task: &card,
                    worktree_path: facts.folder.as_deref().unwrap_or(PROJECT),
                    permission_override: facts.permission.as_ref(),
                    agent_name: facts.agent.as_deref().unwrap_or("fake"),
                    overrides: &overrides_of(facts.overrides, early.as_ref()),
                    start_path: facts.start_path,
                    signal: stop,
                };
                match engine.start_early(start).await {
                    Err(error) => problem(&error),
                    Ok(handle) => {
                        early = handle.map(Rc::new);
                        early.as_ref().map_or(Value::Null, |handle| {
                            let agent = &handle.agent;
                            json!({
                                "sessionId": agent.session_id, "taskId": agent.task_id,
                                "agentName": agent.agent_name, "agentSessionId": agent.agent_session_id,
                                "command": agent.command, "cwd": agent.cwd,
                                "launchKey": agent.launch_key, "launchedAt": agent.launched_at,
                            })
                        })
                    }
                }
            }
        };
        answers.push(answer);
        // A conversation that is made too late is dropped after the start has ended.
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
    }
    let spawned = outside.spawned.borrow();
    let noted = spawned.iter().map(|(id, _)| {
        let session = plan_approvals.get(id)?;
        Some(json!({ "sessionDir": session.session_dir, "bypassAvailable": session.bypass_available }))
    });
    let recapped = outside.recapped.borrow();
    let recaps = spawned
        .iter()
        .map(|(id, _)| recapped.contains(id).then_some("expired"));
    let sessions = "SELECT id, session_type, isolated_swimlane_id, agent_session_id, command, cwd,
        permission_mode, prompt, status, exit_code, started_at, suspended_at, exited_at, suspended_by,
        cli_target, start_head_sha, account_id, transcript_path, agent_never_ran_at,
        prompt_owed_swimlane_id, applied_model, applied_effort FROM sessions ORDER BY rowid";
    json!({
        "answers": answers,
        "log": notes.entries(),
        "task": select(&rows, &format!("SELECT session_id, agent FROM tasks WHERE id = '{TASK}'"))[0],
        "sessions": select(&rows, sessions),
        "noted": noted.collect::<Vec<_>>(),
        "recaps": recaps.collect::<Vec<_>>(),
        "early": early.map(|handle| handle.is_settled()),
    })
}

/// Answers the lines that the stories wrote to the log.
fn tell_again(fixture: &str, platform: Platform) -> Vec<String> {
    let written = Written::listen();
    for case in cases(fixture) {
        let told = wait_for(tell(&case, platform));
        case.assert_returns(&told);
    }
    written.take()
}

#[test]
fn starts_a_new_conversation() {
    let lines = tell_again("fresh-starts", Platform::Linux);
    for line in [
        "INFO [spawnAgent] fake CLI found at /usr/bin/fake (v1.2.3)",
        "INFO [spawnAgent] Task task-123 opens on a slash command, so its prompt prefix is not sent.",
    ] {
        assert_written(&lines, line);
    }
}

#[test]
fn goes_on_with_a_conversation_or_replaces_one_that_is_gone() {
    let lines = tell_again("resumed-starts", Platform::Linux);
    // Why a resume became a new conversation is in the log.
    let told = |start: &str, end: &str| {
        let found = lines
            .iter()
            .any(|line| line.starts_with(start) && line.contains(end));
        assert!(found, "{start}...{end}\nis not in\n{}", lines.join("\n"));
    };
    told(
        "INFO [spawnAgent] Resume downgraded to fresh for task task-123: agent session ",
        " never wrote a conversation (session ended before its first turn)",
    );
    told(
        "INFO [spawnAgent] Resume replaced by a fresh session for task task-123: the Fake Agent conversation ",
        " is gone (last active ",
    );
}

#[test]
fn lets_go_of_what_a_failed_start_holds() {
    tell_again("failed-starts", Platform::Linux);
    tell_again("starts-with-no-folder", Platform::Linux);
}

#[test]
fn starts_on_a_host() {
    let lines = tell_again("starts-on-a-host", Platform::Linux);
    assert_written(
        &lines,
        "INFO [spawnAgent] fake runs on host host-123 as fake",
    );
}

#[test]
fn starts_early_and_takes_the_agent_over() {
    let lines = tell_again("early-starts", Platform::Linux);
    // Which agent a task has, and why it has none from its setup script, can be read in the log.
    let told = |part: &str| {
        let found = lines
            .iter()
            .any(|line| line.starts_with("INFO [spawnAgent] task=") && line.contains(part));
        assert!(found, "{part}\nis not in\n{}", lines.join("\n"));
    };
    told(" adopted the agent started during its setup script: agent=");
    told(
        " not started during its setup script: its launch draws no input box in the alternate screen",
    );
    told(" discarded the agent started during its setup script");
}

#[test]
fn starts_through_a_shim_that_cannot_be_read_past() {
    tell_again("starts-through-a-shim", Platform::Windows);
}

#[test]
fn a_resume_stops_the_background_session_that_holds_its_conversation() {
    const HELD: &str = "33333333-3333-4333-8333-333333333333";
    let case = cases("resumed-starts").remove(0);
    let story: Story = case.argument(0);
    let rows = TestRows::with_rows(&[CARD.to_owned()]);
    for statement in &story.sql {
        rows.execute(&statement.replace("conversation-1234", HELD));
    }
    let context = json!({
        "agentSessionId": HELD, "movesConversation": false, "inBackgroundSession": true,
    });
    let line = json!({ "type": "session_start", "hookContext": context.to_string() });
    let events = format!("{PROJECT}/.kangentic/sessions/session-old/events.jsonl");
    let mut agent = story.agent;
    agent.keeps_background = true;
    let mut outside = story.outside;
    outside.files.insert(events, line.to_string());
    let world = World::new(
        &case,
        &rows,
        story.config,
        agent,
        outside,
        Platform::Linux,
        None,
    );

    let card = {
        let rows: &dyn ProjectRows = &*rows;
        rows.read(|connection, stamps| TaskRepository::new(connection, stamps).get_by_id(TASK))
    };
    let card: Task = card.unwrap().unwrap();
    let overrides = overrides_of(Overrides::default(), None);
    let options = StartOptions {
        permission_override: None,
        resume_prompt: None,
        agent_override: None,
        handoff_prompt_prefix: None,
        overrides: &overrides,
        signal: &world.notes.stop,
    };
    wait_for(world.engine.start(&card, false, options)).unwrap();

    let entries = world.notes.entries();
    let stops: Vec<&Value> = entries
        .iter()
        .filter(|entry| entry[0] == "stop-background")
        .collect();
    assert_eq!(
        stops,
        [&json!(["stop-background", "fake", HELD, "/usr/bin/fake"])]
    );
}
