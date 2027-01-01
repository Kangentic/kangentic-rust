//! The parts of the app only the Design agents ask, as fakes, and the Design agents on top of them.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::artifact_publishing::{
    ArtifactPublishing, FlatBoard, PublishCalls, PublishCallsInput, PublishFile, PublishLimits,
};
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::launch::{
    ConversationResume, CreateSessionRequest, SessionIdRead, ShimLauncher,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_app_traits::PartError;
use kangentic_artifacts::artifacts::design_agent::{
    DesignAgentParts, DesignAgentStarter, DesignAgents, StartWaits,
};
use kangentic_artifacts::artifacts::design_agent_conversation::{
    DesignAgentConversations, REPORT_SOURCE,
};
use kangentic_artifacts::artifacts::design_agent_prompt::DesignAgentBriefs;
use kangentic_artifacts::artifacts::design_agent_resume_report::DesignAgentResumeReports;
use kangentic_artifacts::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_artifacts::artifacts::design_guide_delivery::{
    DesignGuideDeliveries, GuideConversation,
};
use kangentic_artifacts::artifacts::outside::{
    Agents, ArtifactAgent, CliQuestion, DesignAccount, DesignAdapter, DesignAgentHost,
    DesignCommand, Designers, HostFiles, ResumedOnAccount, ServedBuilds, SessionOutputs, SpawnCli,
    SpawnPlaces, ToolServer, TurnWrite,
};
use kangentic_shared_types::{
    AgentPermissionEntry, AppConfigBrowserAutomation, PermissionMode, ProjectRemote,
    RendererChoiceSource, Secret, Session, SessionIdCreation, SpawnSessionInput, Task,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use super::artifact_app::{
    FakeDatabases, FakeProjects, FakeSessions, FakeSettings, PROJECT, Reports,
};
use super::design_agent_facts::{NoProcesses, cli_targets};
use super::memory::MemoryFiles;

pub const ROOT: &str = "/repos/app";
pub const SESSIONS: &str = "/repos/app/.kangentic/sessions";

fn failure(message: &str) -> PartError {
    Caught::named("Error", message).into()
}

/// What an agent says of itself.
pub struct DesignerFacts {
    pub name: &'static str,
    pub session_type: &'static str,
    pub takes_system_prompt: bool,
    pub model: Option<&'static str>,
    pub effort: Option<&'static str>,
    /// It starts a conversation under an id it is given.
    pub takes_ids: bool,
    /// The id it makes itself, before it starts.
    pub makes_id: Option<&'static str>,
    /// It can tell that it has no such conversation.
    pub tells_missing: bool,
    pub history: Result<Option<&'static str>, &'static str>,
    pub trust: Result<(), &'static str>,
    pub session_env: Result<(), &'static str>,
    /// Why it would not reach the app's tools.
    pub tools_blocked: Option<&'static str>,
    pub publishes: bool,
    /// Whether it draws in the alternate screen, and where that was chosen.
    pub renderer: Option<(bool, RendererChoiceSource)>,
}

impl Default for DesignerFacts {
    fn default() -> Self {
        Self {
            name: "claude",
            session_type: "claude_agent",
            takes_system_prompt: false,
            model: None,
            effort: None,
            takes_ids: true,
            makes_id: None,
            tells_missing: true,
            history: Ok(Some("/home/dev/conversation-1.jsonl")),
            trust: Ok(()),
            session_env: Ok(()),
            tools_blocked: None,
            publishes: false,
            renderer: None,
        }
    }
}

/// What an agent that can publish answers.
struct Publishing;

impl ArtifactPublishing for Publishing {
    fn tool(&self) -> &str {
        "Publish"
    }

    fn limits(&self) -> PublishLimits {
        PublishLimits { file_bytes: 1 }
    }

    fn has_canvas(&self) -> bool {
        false
    }

    fn canvas_files(&self, _: &str, _: &[FlatBoard]) -> Option<Vec<PublishFile>> {
        None
    }

    fn calls(&self, _input: &PublishCallsInput) -> PublishCalls {
        panic!("nothing is published here")
    }
}

#[derive(Default)]
pub struct FakeDesigner {
    pub facts: Mutex<DesignerFacts>,
    pub commands: Mutex<Vec<DesignCommand>>,
    /// The conversations that were looked for.
    pub lookups: Mutex<Vec<String>>,
    /// The sessions whose command was never run.
    pub released: Mutex<Vec<String>>,
    /// What is done while the environment of a command is made.
    pub on_env: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl FakeDesigner {
    pub fn new(facts: DesignerFacts) -> Self {
        Self {
            facts: Mutex::new(facts),
            ..Self::default()
        }
    }

    pub fn change(&self, change: impl FnOnce(&mut DesignerFacts)) {
        change(&mut self.facts.lock().unwrap());
    }
}

#[async_trait]
impl ArtifactAgent for FakeDesigner {
    fn session_type(&self) -> String {
        self.facts.lock().unwrap().session_type.to_owned()
    }

    fn reads_transcripts(&self) -> bool {
        false
    }

    fn publishes_artifacts(&self) -> bool {
        false
    }

    fn remote_cli_name(&self) -> Option<String> {
        None
    }

    async fn is_installed(&self, _override_path: Option<&str>) -> Result<bool, PartError> {
        Ok(true)
    }
}

#[async_trait]
impl DesignAdapter for FakeDesigner {
    fn name(&self) -> &str {
        self.facts.lock().unwrap().name
    }

    fn display_name(&self) -> &str {
        "Claude"
    }

    fn permissions(&self) -> Vec<AgentPermissionEntry> {
        let modes = [
            PermissionMode::BypassPermissions,
            PermissionMode::AcceptEdits,
        ];
        let entry = |mode: PermissionMode| AgentPermissionEntry {
            mode: mode.into(),
            label: String::new(),
        };
        modes.map(entry).into()
    }

    fn default_permission(&self) -> PermissionMode {
        PermissionMode::Default
    }

    fn design_model(&self) -> Option<String> {
        self.facts.lock().unwrap().model.map(str::to_owned)
    }

    fn design_effort(&self) -> Option<String> {
        self.facts.lock().unwrap().effort.map(str::to_owned)
    }

    fn takes_system_prompt(&self) -> bool {
        self.facts.lock().unwrap().takes_system_prompt
    }

    async fn ensure_trust(&self, _cwd: &str, _place: Option<&CliPlace>) -> Result<(), PartError> {
        self.facts.lock().unwrap().trust.map_err(failure)
    }

    fn create_session_id(&self, _request: CreateSessionRequest) -> SessionIdRead<PartError> {
        let made = self.facts.lock().unwrap().makes_id.unwrap();
        let agent_session_id = made.to_owned();
        Box::pin(async move { Ok(SessionIdCreation::Ok { agent_session_id }) })
    }

    fn build_command(&self, command: &DesignCommand) -> Result<String, PartError> {
        self.commands.lock().unwrap().push(command.clone());
        Ok("claude --fake".to_owned())
    }

    fn session_env(
        &self,
        _command: &DesignCommand,
    ) -> Result<Option<IndexMap<String, Secret>>, PartError> {
        if let Some(on_env) = &*self.on_env.lock().unwrap() {
            on_env();
        }
        let failed = self.facts.lock().unwrap().session_env;
        failed.map(|()| None).map_err(failure)
    }

    fn tools_blocked_reason(&self, _cwd: &str, _place: Option<&CliPlace>) -> Option<String> {
        self.facts.lock().unwrap().tools_blocked.map(str::to_owned)
    }

    fn artifact_publishing(&self) -> Option<Arc<dyn ArtifactPublishing>> {
        let publishes = self.facts.lock().unwrap().publishes;
        publishes.then(|| Arc::new(Publishing) as _)
    }

    fn first_prompt_may_be_typed(&self, _command: &DesignCommand) -> bool {
        let renderer = self.facts.lock().unwrap().renderer;
        renderer.is_some_and(|(draws_fullscreen, _)| draws_fullscreen)
    }

    fn renderer_choice_source(&self, _command: &DesignCommand) -> Option<RendererChoiceSource> {
        let renderer = self.facts.lock().unwrap().renderer;
        renderer.map(|(_, chosen_by)| chosen_by)
    }

    fn release_command_hold(&self, cwd: &str, session_id: &str) {
        assert_eq!(cwd, ROOT);
        self.released.lock().unwrap().push(session_id.to_owned());
    }

    fn names_missing_conversation(&self, output: &str, _agent_session_id: &str) -> Option<bool> {
        let tells = self.facts.lock().unwrap().tells_missing;
        tells.then(|| output.contains("No conversation found"))
    }

    fn conversation_resume(&self) -> ConversationResume {
        let facts = self.facts.lock().unwrap();
        ConversationResume {
            supports_caller_session_id: facts.takes_ids,
            creates_session_id: facts.makes_id.is_some(),
            ..ConversationResume::default()
        }
    }

    async fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        _place: Option<&CliPlace>,
    ) -> Result<Option<String>, PartError> {
        let lookup = format!("{agent_session_id} in {cwd}");
        self.lookups.lock().unwrap().push(lookup);
        let history = self.facts.lock().unwrap().history;
        history.map(|file| file.map(str::to_owned)).map_err(failure)
    }
}

/// The same agent under every name but `unknown`.
#[derive(Default)]
pub struct FakeDesigners(pub Arc<FakeDesigner>);

impl Agents for FakeDesigners {
    fn get(&self, _name: &str) -> Option<Arc<dyn ArtifactAgent>> {
        Some(self.0.clone())
    }

    fn names(&self) -> Vec<String> {
        vec!["claude".to_owned()]
    }
}

impl Designers for FakeDesigners {
    fn designer(&self, name: &str) -> Option<Arc<dyn DesignAdapter>> {
        (name != "unknown").then(|| self.0.clone() as _)
    }
}

/// Files of a host that are written back, or are not.
struct FetchedFiles {
    fails: bool,
    abandoned: Arc<AtomicBool>,
}

#[async_trait]
impl HostFiles for FetchedFiles {
    async fn push_for_spawn(&self, _session_id: &str) -> Result<(), PartError> {
        if self.fails {
            return Err(failure("the file changed on the host"));
        }
        Ok(())
    }

    fn abandon(&self) {
        self.abandoned.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct FakePlaces {
    pub questions: Mutex<Vec<CliQuestion>>,
    pub is_missing: AtomicBool,
    /// Where the agent's program is, when not on this computer.
    pub cli_target: Mutex<Option<CliTarget>>,
    /// Whether files are fetched, and then whether writing them back fails.
    pub fetches: Mutex<Option<bool>>,
    pub abandoned: Arc<AtomicBool>,
    pub ended_on_hosts: Mutex<Vec<String>>,
}

#[async_trait]
impl SpawnPlaces for FakePlaces {
    async fn resolve_cli(&self, question: &CliQuestion) -> Result<Option<SpawnCli>, PartError> {
        self.questions.lock().unwrap().push(question.clone());
        let cli = SpawnCli {
            cli_path: "/bin/claude".to_owned(),
            cli_target: self.cli_target.lock().unwrap().clone(),
            remote: None,
            version: Some("1.0.0".to_owned()),
        };
        Ok((!self.is_missing.load(Ordering::Relaxed)).then_some(cli))
    }

    async fn pull_host_files(
        &self,
        _agent: &str,
        _cwd: &str,
        _place: Option<&CliPlace>,
    ) -> Result<Option<Box<dyn HostFiles>>, PartError> {
        let fetches = *self.fetches.lock().unwrap();
        Ok(fetches.map(|fails| {
            let abandoned = self.abandoned.clone();
            Box::new(FetchedFiles { fails, abandoned }) as _
        }))
    }

    async fn end_session_left_running(
        &self,
        host_id: &str,
        project_id: &str,
        session_id: &str,
    ) -> Result<(), PartError> {
        let ended = format!("{host_id} {project_id} {session_id}");
        self.ended_on_hosts.lock().unwrap().push(ended);
        Ok(())
    }
}

/// What was asked of the served builds, in order.
#[derive(Default)]
pub struct FakeBuilds(Mutex<Vec<String>>);

impl FakeBuilds {
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }

    fn note(&self, call: String) {
        self.0.lock().unwrap().push(call);
    }
}

#[async_trait]
impl ServedBuilds for FakeBuilds {
    fn ensure(&self, project_id: &str, task_id: &str) {
        self.note(format!("ensure {project_id} {task_id}"));
    }

    async fn stop(&self, task_id: &str) {
        self.note(format!("stop {task_id}"));
    }

    async fn stop_of_project(&self, project_id: &str) {
        self.note(format!("stop of {project_id}"));
    }
}

#[derive(Default)]
pub struct FakeHost {
    pub accounts_asked: Mutex<Vec<Value>>,
    pub account: Mutex<Option<DesignAccount>>,
    pub awaits_worktree: AtomicBool,
    pub is_memory_low: AtomicBool,
    pub sheets: Mutex<Vec<String>>,
    pub fails_to_write_sheet: AtomicBool,
    pub preflight_failures: Mutex<Vec<String>>,
    /// The tasks whose page was closed.
    pub closed_pages: Mutex<Vec<String>>,
    pub fails_to_close: AtomicBool,
    pub transcript_path: Mutex<Option<String>>,
    pub turns: Mutex<Vec<TurnWrite>>,
    /// The next answers of the worker. With none left, a write works.
    pub turn_answers: Mutex<Vec<BoxFuture<'static, Result<(), PartError>>>>,
}

#[async_trait]
impl DesignAgentHost for FakeHost {
    async fn tool_server(&self, project_id: &str, session_id: &str) -> Option<ToolServer> {
        Some(ToolServer {
            url: format!("http://127.0.0.1:5555/mcp/{project_id}?caller={session_id}"),
            token: Secret("mcp-token".to_owned()),
        })
    }

    async fn resolve_account(
        &self,
        agent: &str,
        conversation_account_id: Option<&str>,
        resumed: Option<ResumedOnAccount<'_>>,
    ) -> Option<DesignAccount> {
        let resumed = resumed.map(|resumed| (resumed.agent_session_id, resumed.cwd));
        let asked = json!([agent, conversation_account_id, resumed]);
        self.accounts_asked.lock().unwrap().push(asked);
        self.account.lock().unwrap().clone()
    }

    fn session_outputs(&self, session_directory: &str) -> SessionOutputs {
        SessionOutputs {
            status: format!("{session_directory}/status.json"),
            events: format!("{session_directory}/events.jsonl"),
        }
    }

    fn browser_automation_enabled(&self, _stored: Option<&AppConfigBrowserAutomation>) -> bool {
        false
    }

    fn awaits_worktree(&self, _task: &Task, project_root: &str, worktrees_enabled: bool) -> bool {
        assert_eq!(project_root, ROOT);
        worktrees_enabled && self.awaits_worktree.load(Ordering::Relaxed)
    }

    fn is_memory_low(&self) -> bool {
        self.is_memory_low.load(Ordering::Relaxed)
    }

    async fn write_canvas_sheet(&self, _project_path: &str, task: &Task) -> Result<(), PartError> {
        self.sheets.lock().unwrap().push(task.id.clone());
        if self.fails_to_write_sheet.load(Ordering::Relaxed) {
            return Err(failure("disk full"));
        }
        Ok(())
    }

    fn report_preflight_failure(&self, error: &PartError) {
        self.preflight_failures
            .lock()
            .unwrap()
            .push(error.to_string());
    }

    fn close_design_browser(&self, task_id: &str) -> Result<(), PartError> {
        if self.fails_to_close.load(Ordering::Relaxed) {
            return Err(failure("boom"));
        }
        self.closed_pages.lock().unwrap().push(task_id.to_owned());
        Ok(())
    }

    fn reported_transcript_path(&self, _session_id: &str) -> Option<String> {
        self.transcript_path.lock().unwrap().clone()
    }

    async fn index_turns(&self, turns: &TurnWrite) -> Result<(), PartError> {
        self.turns.lock().unwrap().push(turns.clone());
        let answer = self.turn_answers.lock().unwrap().pop();
        match answer {
            Some(answer) => answer.await,
            None => Ok(()),
        }
    }
}

/// An answer that comes when the test sends it.
pub fn gate<T: Default + Send + 'static>() -> (oneshot::Sender<T>, BoxFuture<'static, T>) {
    let (sender, answer) = oneshot::channel();
    (
        sender,
        Box::pin(async move { answer.await.unwrap_or_default() }),
    )
}

/// Waits until `condition` holds.
pub async fn until(condition: impl Fn() -> bool) {
    for _ in 0..5_000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("it never came");
}

/// Lets everything that can go on now go on.
pub async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// The Design agents, and the app around them.
pub struct Rig {
    pub databases: Arc<FakeDatabases>,
    pub projects: Arc<FakeProjects>,
    pub sessions: Arc<FakeSessions>,
    pub settings: Arc<FakeSettings>,
    pub designer: Arc<FakeDesigner>,
    pub places: Arc<FakePlaces>,
    pub builds: Arc<FakeBuilds>,
    pub host: Arc<FakeHost>,
    pub files: Arc<MemoryFiles>,
    pub briefs: Arc<DesignAgentBriefs>,
    pub usage: Arc<DesignAgentUsage>,
    pub reports: Arc<Reports>,
    pub agents: Arc<DesignAgents>,
}

impl Rig {
    pub fn new() -> Self {
        Self::of_project_on(None)
    }

    pub fn of_project_on(remote: Option<ProjectRemote>) -> Self {
        let (databases, sessions) = (FakeDatabases::new(), Arc::new(FakeSessions::default()));
        *sessions.scrollback.lock().unwrap() = Some(String::new());
        let projects = Arc::new(FakeProjects {
            path: Some(ROOT.to_owned()),
            remote,
            ..FakeProjects::default()
        });
        let (settings, reports) = (FakeSettings::new(None), Arc::new(Reports::default()));
        let designers = Arc::new(FakeDesigners::default());
        let (places, builds) = (
            Arc::new(FakePlaces::default()),
            Arc::new(FakeBuilds::default()),
        );
        let (host, files) = (
            Arc::new(FakeHost::default()),
            Arc::new(MemoryFiles::new(&BTreeMap::new())),
        );
        let briefs = Arc::new(DesignAgentBriefs::default());
        let reporter = Arc::new(ChokepointReporter::new(REPORT_SOURCE, reports.clone()));
        let usage = Arc::new(DesignAgentUsage::new(
            sessions.clone(),
            designers.clone(),
            databases.clone(),
            reporter.clone(),
        ));
        let conversation_of = |_: &str| {
            Ok(GuideConversation {
                id: None,
                reports_compaction: false,
            })
        };
        let guides = Arc::new(DesignGuideDeliveries::new(
            databases.clone(),
            sessions.clone(),
            Box::new(conversation_of),
            reports.clone(),
        ));
        let conversations =
            DesignAgentConversations::new(databases.clone(), cli_targets(), reporter.clone());
        let off_main = Arc::new(OffMain::new(Arc::new(NoProcesses), Platform::Linux, None));
        let shims = ShimLauncher::new(
            off_main,
            files.clone(),
            Arc::new(Default::default),
            Platform::Linux,
        );
        let agents = DesignAgents::new(DesignAgentParts {
            databases: databases.clone(),
            projects: projects.clone(),
            settings: settings.clone(),
            sessions: sessions.clone(),
            designers: designers.clone(),
            places: places.clone(),
            builds: builds.clone(),
            host: host.clone(),
            files: files.clone(),
            shims: Arc::new(shims),
            conversations: Arc::new(conversations),
            usage: usage.clone(),
            briefs: briefs.clone(),
            guides,
            resume_reports: Arc::new(DesignAgentResumeReports::new(reports.clone())),
            reporter,
            platform: Platform::Linux,
            runtime: Handle::current(),
            waits: StartWaits {
                agent_ready: Duration::from_millis(15_000),
                opening_input: Duration::from_millis(20_000),
            },
        });
        let rig = Self {
            databases,
            projects,
            sessions,
            settings,
            designer: designers.0.clone(),
            places,
            builds,
            host,
            files,
            briefs,
            usage,
            reports,
            agents,
        };
        rig.choose(json!({ "agent": "claude", "permissionMode": null }));
        rig
    }

    /// Sets the Design agent in the settings.
    pub fn choose(&self, choice: Value) {
        let artifacts = serde_json::from_value(json!({ "designAgent": choice })).unwrap();
        self.settings.config.lock().unwrap().artifacts = Some(artifacts);
    }

    pub fn choose_none(&self) {
        self.settings.config.lock().unwrap().artifacts = None;
    }

    pub fn put_in_worktree(&self, task: &str, worktree: &str) {
        self.databases.connection(|connection| {
            let sql = "UPDATE tasks SET worktree_path = ?1 WHERE id = ?2";
            assert_eq!(connection.execute(sql, [worktree, task]).unwrap(), 1);
        });
    }

    /// Moves a task to the column with a role.
    pub fn move_to(&self, task: &str, role: &str) {
        self.databases.connection(|connection| {
            let sql =
                "UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role = ?1) WHERE id = ?2";
            assert_eq!(connection.execute(sql, [role, task]).unwrap(), 1);
        });
    }

    /// Writes the conversation a task keeps, with some of its members changed.
    pub fn keep(&self, task: &str, changes: Value) {
        let mut conversation = json!({
            "agentName": "claude", "agentSessionId": "conversation-1", "sessionId": "session-1", "cwd": ROOT,
            "cliTarget": null, "accountId": "account-1",
        });
        let changes = changes.as_object().unwrap().clone();
        conversation.as_object_mut().unwrap().extend(changes);
        self.keep_text(task, Some(&conversation.to_string()));
    }

    pub fn keep_text(&self, task: &str, text: Option<&str>) {
        self.databases
            .tasks(|tasks| tasks.set_design_agent_conversation(task, text).unwrap());
    }

    /// The conversation a task keeps.
    pub fn kept(&self, task: &str) -> Option<Value> {
        let text = self
            .databases
            .tasks(|tasks| tasks.get_design_agent_conversation(task).unwrap());
        text.map(|text| serde_json::from_str(&text).unwrap())
    }

    pub async fn start(&self, task: &str) -> Result<String, PartError> {
        self.start_in(PROJECT, task).await
    }

    pub async fn start_in(&self, project: &str, task: &str) -> Result<String, PartError> {
        let session = self
            .agents
            .session_for(project, task, DesignAgentStarter::Send)
            .await?;
        Ok(session.unwrap())
    }

    /// A start that goes on beside the test.
    pub fn begin(&self, task: &str) -> tokio::task::JoinHandle<Result<String, PartError>> {
        let (agents, task) = (Arc::clone(&self.agents), task.to_owned());
        tokio::spawn(async move {
            let session = agents.session_for(PROJECT, &task, DesignAgentStarter::Send);
            session.await.map(Option::unwrap)
        })
    }

    /// Why a start was refused.
    pub async fn refusal(&self, task: &str) -> String {
        refusal(self.start(task).await)
    }

    /// The first message of the owner to a session.
    pub fn message(&self, session: &str) {
        self.sessions
            .change(session, |session| session.has_user_input = Some(true));
        self.agents.session_changed(session);
    }

    /// Another session that draws for a task.
    pub fn add_designer(&self, id: &str, task: &str, change: impl FnOnce(&mut Session)) {
        self.sessions.add(id, |session| {
            session.design_agent_for = Some(Some(task.to_owned()));
            change(session);
        });
    }

    pub fn spawned(&self) -> Vec<SpawnSessionInput> {
        self.sessions.spawned.lock().unwrap().clone()
    }

    pub fn spawned_ids(&self) -> Vec<String> {
        let spawned = self.spawned().into_iter();
        spawned.map(|input| input.id.unwrap()).collect()
    }

    pub fn commands(&self) -> Vec<DesignCommand> {
        self.designer.commands.lock().unwrap().clone()
    }

    pub fn killed(&self) -> Vec<String> {
        self.sessions.called("kill")
    }
}

pub fn refusal(outcome: Result<String, PartError>) -> String {
    match outcome {
        Err(PartError::Refused(message)) => message,
        other => panic!("not refused: {other:?}"),
    }
}
