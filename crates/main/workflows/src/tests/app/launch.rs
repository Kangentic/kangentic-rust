//! The part of the made-up app that starts agents: two of them, and what a world changes in each.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, poll_fn};
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, SshCliPlace, SshRoot};
use kangentic_agent_launch::launch::{
    ConversationResume, FreshAgentSessionId, ShimLaunch, ShimLaunchStrategy, WorkflowAgentFacts,
    can_be_workflow_agent,
};
use kangentic_shared_types::{
    AgentAccountKind, AgentDetectionInfo, AppConfig, AppConfigWorkflows, ExitSequenceStep,
    OrUnknown, Project, ProjectRemote, Secret, Session, SessionIdCreationOutcome, SpawnRemote,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::FakeApp;
use super::turns::Turns;
use crate::WorkflowError;
use crate::agent::agent_app::{
    AccountResume, Accounts, AgentAdapters, AgentCommand, AgentFacts, AgentLogin, AgentMessage,
    Background, BuiltCommand, Folders, HistoryOf, HostFileSync, Hosts, LaunchRules, McpConnection,
    McpServer, Messages, OffTaskAgentTurns, PromptLaunch, Settings, SpawnCli, Spending,
};
use crate::error::Result;
use crate::turn::turn_app::HungTurn;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Creates {
    agent_session_id: Option<String>,
    outcome: SessionIdCreationOutcome,
}

/// `AgentChanges` of the recorder.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(clippy::struct_excessive_bools, reason = "the recording has them so")]
pub(super) struct AgentChanges {
    gone: bool,
    not_found: bool,
    shared_mcp: bool,
    blocked: Option<String>,
    no_caller_id: bool,
    creates: Option<Creates>,
    captures_id: bool,
    readable: bool,
    read_only: bool,
    typed_first: bool,
    typed_resume: bool,
    env: Option<IndexMap<String, Secret>>,
    exit_keys: Option<Vec<ExitSequenceStep>>,
    start_fails: bool,
    trust_fails: bool,
    env_fails: bool,
    /// Its CLI is started by a shim that cannot be read past.
    cut_short: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct WorldConfig {
    workflows: Option<AppConfigWorkflows>,
    mcp_off: bool,
    browser_off: bool,
    cli_paths: IndexMap<String, Option<String>>,
    models: IndexMap<String, Vec<String>>,
    base_branch: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct WorldAccount {
    id: String,
    kind: OrUnknown<AgentAccountKind>,
    env: IndexMap<String, Secret>,
}

const AGENTS: [(&str, &str, &str); 2] = [
    ("planner", "Planner", "claude_agent"),
    ("writer", "Writer", "codex_agent"),
];

/// Something of the app that takes a moment: ready at the second look.
pub(super) fn soon<T: Unpin + 'static>(value: T) -> LocalBoxFuture<'static, T> {
    let mut value = Some(value);
    let mut is_asked_before = false;
    poll_fn(move |context| {
        if !is_asked_before {
            is_asked_before = true;
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        value.take().map_or(Poll::Pending, Poll::Ready)
    })
    .boxed_local()
}

/// The work nobody waits for.
#[derive(Default)]
pub(super) struct Jobs {
    list: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    has_new: Cell<bool>,
    /// How many databases are held now.
    pub(super) holds: Rc<Cell<usize>>,
}

struct Bell(AtomicBool);

impl Wake for Bell {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Jobs {
    fn assert_nothing_held(&self) {
        assert_eq!(self.holds.get(), 0, "work that waits holds a database");
    }

    /// Runs the jobs as far as they go, and `main` beside them.
    pub(super) fn run_with(&self, mut main: impl FnMut(&mut Context<'_>)) {
        let bell = Arc::new(Bell(AtomicBool::new(true)));
        let waker = Waker::from(bell.clone());
        let mut context = Context::from_waker(&waker);
        while bell.0.swap(false, Ordering::Relaxed) {
            main(&mut context);
            self.assert_nothing_held();
            for mut job in self.list.take() {
                if job.poll_unpin(&mut context).is_pending() {
                    self.list.borrow_mut().push(job);
                }
                self.assert_nothing_held();
            }
            if self.has_new.take() {
                bell.0.store(true, Ordering::Relaxed);
            }
        }
    }
}

impl FakeApp {
    fn changes_of(&self, agent: &str) -> Option<&AgentChanges> {
        static NONE: std::sync::LazyLock<AgentChanges> =
            std::sync::LazyLock::new(AgentChanges::default);
        let is_known = AGENTS.iter().any(|(name, ..)| *name == agent);
        let changes = self.world.agents.get(agent).unwrap_or(&NONE);
        (is_known && !changes.gone).then_some(changes)
    }

    fn failure(message: &str) -> WorkflowError {
        WorkflowError::App(message.into())
    }

    pub(super) fn registered_agents(&self) -> Vec<String> {
        let known = AGENTS
            .iter()
            .filter(|(name, ..)| self.changes_of(name).is_some());
        known.map(|(name, ..)| (*name).to_owned()).collect()
    }

    pub(super) fn fail_if_told(&self, what: &str) -> Result<()> {
        if self.world.fails.iter().any(|fails| fails == what) {
            return Err(Self::failure(&format!("No {what}.")));
        }
        Ok(())
    }
}

fn kind_of(target: Option<&CliTarget>) -> Value {
    target.map_or(Value::Null, |target| {
        json!(if target.place().is_ssh() {
            "ssh"
        } else {
            "wsl"
        })
    })
}

impl Background for FakeApp {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.jobs.list.borrow_mut().push(work);
        self.jobs.has_new.set(true);
    }
}

impl Settings for FakeApp {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        let world = &self.world.config;
        let mut config = AppConfig::default();
        config.workflows.clone_from(&world.workflows);
        config.agent.cli_paths.clone_from(&world.cli_paths);
        config.discovered_models_by_agent.clone_from(&world.models);
        config.mcp_server.enabled = !world.mcp_off;
        config.browser_automation.get_or_insert_default().enabled = Some(!world.browser_off);
        Rc::new(config)
    }

    fn global(&self) -> Rc<AppConfig> {
        self.effective("")
    }

    fn default_base_branch(&self, _: &str) -> String {
        let branch = self.world.config.base_branch.as_deref();
        branch.unwrap_or("main").to_owned()
    }
}

/// The folders there are, with `/` between them.
#[derive(Default)]
pub(super) struct MemoryFolders(pub(super) RefCell<BTreeSet<String>>, Rc<Turns>);

impl MemoryFolders {
    pub(super) fn new(turns: Rc<Turns>) -> Self {
        Self(RefCell::default(), turns)
    }
}

impl Folders for MemoryFolders {
    fn exists(&self, path: &str) -> bool {
        let path = path.replace('\\', "/");
        let below = format!("{path}/");
        let folders = self.0.borrow();
        folders
            .iter()
            .any(|folder| *folder == path || folder.starts_with(&below))
    }

    fn create(&self, path: &str) -> io::Result<()> {
        self.0.borrow_mut().insert(path.replace('\\', "/"));
        Ok(())
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        let path = path.replace('\\', "/");
        let below = format!("{path}/");
        let mut folders = self.0.borrow_mut();
        folders.retain(|folder| *folder != path && !folder.starts_with(&below));
        // The folder above it stays.
        if let Some((above, _)) = path.rsplit_once('/') {
            folders.insert(above.to_owned());
        }
        Ok(())
    }

    fn modified_at(&self, path: &str) -> Option<f64> {
        self.1.of("writes", path)
    }
}

impl McpServer for FakeApp {
    fn connection(&self, project_id: &str, workflow_id: &str) -> Option<McpConnection> {
        (!self.world.no_mcp_server).then(|| McpConnection {
            url: format!("http://mcp/{project_id}/workflow-{workflow_id}"),
            token: Secret("token".to_owned()),
        })
    }
}

/// What the recorder writes down of the options a command is built from.
fn as_recorded(command: &AgentCommand) -> Value {
    let mut recorded = json!({
        "agentPath": command.agent_path,
        "taskId": command.task_id,
        "cwd": command.cwd,
        "permissionMode": command.permission_mode,
        "projectRoot": command.project_root,
        "resume": command.resume,
        "statusOutputPath": command.status_output_path,
        "eventsOutputPath": command.events_output_path,
        "shell": command.shell,
        "mcpServerEnabled": command.mcp_server_enabled,
        "browserAutomationEnabled": command.browser_automation_enabled,
        "mcpServerUrl": command.mcp_server.url,
        "mcpServerToken": command.mcp_server.token,
        "readOnly": command.read_only,
        "readableDirectories": command.readable_directories,
        "ptySessionId": command.pty_session_id,
        "cliTarget": kind_of(command.cli_target.as_ref()),
        "account": command.account.as_ref().map(|account| json!({
            "id": account.id, "agent": account.agent, "kind": account.kind, "env": account.env,
        })),
    });
    let left_out_when_missing = [
        ("prompt", &command.prompt),
        ("sessionId", &command.session_id),
        ("model", &command.model),
        ("effort", &command.effort),
        ("sessionStartContext", &command.session_start_context),
    ];
    for (key, value) in left_out_when_missing {
        if let Some(value) = value {
            recorded[key] = json!(value);
        }
    }
    recorded
}

impl AgentAdapters for FakeApp {
    fn facts(&self, agent: &str) -> Option<AgentFacts> {
        let changes = self.changes_of(agent)?;
        let (_, display_name, session_type) = AGENTS.iter().find(|(name, ..)| *name == agent)?;
        Some(AgentFacts {
            display_name: (*display_name).to_owned(),
            session_type: (*session_type).to_owned(),
            workflow_agent: WorkflowAgentFacts {
                has_mcp_per_session: !changes.shared_mcp,
                mcp_misses_first_turn: false,
                types_fresh_prompt: false,
                resume: ConversationResume {
                    supports_caller_session_id: !changes.no_caller_id,
                    captures_interactive_session_id: changes.captures_id,
                    creates_session_id: changes.creates.is_some(),
                },
            },
            supports_readable_directories: changes.readable,
            supports_read_only_launch: changes.read_only,
            describes_startup_failure: true,
        })
    }

    fn list<'a>(
        &'a self,
        _: &'a IndexMap<String, Option<String>>,
    ) -> LocalBoxFuture<'a, Result<Vec<AgentDetectionInfo>>> {
        let known = AGENTS
            .iter()
            .filter_map(|(name, ..)| Some((name, self.facts(name)?)));
        let agents = known.map(|(name, facts)| {
            serde_json::from_value(json!({
                "name": name, "displayName": facts.display_name, "found": true, "path": null, "version": null,
                "permissions": [], "defaultPermission": "default",
                "supportsWorkflowAgent": can_be_workflow_agent(facts.workflow_agent),
            }))
            .unwrap()
        });
        soon(Ok(agents.collect()))
    }

    fn mcp_blocked_reason(&self, agent: &str, _: &str, _: Option<&CliTarget>) -> Option<String> {
        self.changes_of(agent)?.blocked.clone()
    }

    fn create_session_id<'a>(
        &'a self,
        agent: &'a str,
        cli_path: &'a str,
        folder: &'a str,
        target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<FreshAgentSessionId>> {
        self.log.push(json!([
            "create-id",
            agent,
            cli_path,
            folder,
            kind_of(target)
        ]));
        let changes = self.changes_of(agent).unwrap();
        let creates = changes.creates.as_ref().unwrap();
        soon(Ok(FreshAgentSessionId {
            agent_session_id: creates.agent_session_id.clone(),
            session_id_creation: creates.outcome,
        }))
    }

    fn ensure_trust<'a>(
        &'a self,
        agent: &'a str,
        folder: &'a str,
        target: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<()>> {
        self.log
            .push(json!(["trust", agent, folder, kind_of(target)]));
        self.meanwhile("trust");
        soon(if self.changes_of(agent).unwrap().trust_fails {
            Err(Self::failure("The folder cannot be trusted."))
        } else {
            Ok(())
        })
    }

    fn first_prompt_may_be_typed(&self, agent: &str, _: &AgentCommand) -> bool {
        self.changes_of(agent).unwrap().typed_first
    }

    fn build_command(&self, agent: &str, command: &AgentCommand) -> Result<String> {
        self.log.push(json!(["build", agent, as_recorded(command)]));
        let what = if command.resume { "resume" } else { "start" };
        Ok(format!("{agent} {what}"))
    }

    fn session_env(
        &self,
        agent: &str,
        command: &AgentCommand,
    ) -> Result<Option<IndexMap<String, Secret>>> {
        let changes = self.changes_of(agent).unwrap();
        if changes.env_fails {
            return Err(Self::failure("The environment cannot be built."));
        }
        let account = command.account.as_ref().map(|account| account.env.clone());
        let account = account.filter(|env| !env.is_empty());
        if changes.env.is_none() && account.is_none() {
            return Ok(None);
        }
        let mut env = changes.env.clone().unwrap_or_default();
        env.extend(account.unwrap_or_default());
        Ok(Some(env))
    }

    fn exit_sequence(&self, agent: &str) -> Option<Vec<ExitSequenceStep>> {
        self.changes_of(agent)?.exit_keys.clone()
    }

    fn describe_startup_failure(
        &self,
        agent: &str,
        output: &str,
        exit_code: i64,
    ) -> Option<String> {
        self.log
            .push(json!(["startup-failure", agent, output, exit_code]));
        let changes = self.changes_of(agent)?;
        changes.start_fails.then(|| "It did not start.".to_owned())
    }

    fn release_command_hold(&self, agent: &str, folder: &str, session_id: &str) {
        self.log.push(json!(["release", agent, folder, session_id]));
    }

    fn hung_turn(&self, agent: &str) -> Option<HungTurn> {
        self.changes_of(agent)?;
        self.turns.get("hung")
    }

    fn locate_history_file<'a>(
        &'a self,
        agent: &'a str,
        history: HistoryOf<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<String>>> {
        let HistoryOf {
            agent_session_id,
            cwd,
            reported_path,
            ..
        } = history;
        self.log.push(json!([
            "locate",
            agent,
            agent_session_id,
            cwd,
            reported_path
        ]));
        self.meanwhile("locate");
        let failure = self.fail_if_told("locate");
        soon(failure.map(|()| self.turns.of("histories", agent_session_id)))
    }

    fn newest_subagent_write(&self, _: &str, history: HistoryOf<'_>) -> Option<f64> {
        self.turns.of("subagentWrites", history.agent_session_id)
    }
}

impl Accounts for FakeApp {
    fn for_spawn<'a>(
        &'a self,
        agent: &'a str,
        account_id: Option<&'a str>,
        resume: Option<AccountResume<'a>>,
    ) -> LocalBoxFuture<'a, Option<AgentLogin>> {
        let resumed = resume
            .map(|resume| json!({ "agentSessionId": resume.agent_session_id, "cwd": resume.cwd }));
        self.log
            .push(json!(["account", agent, account_id, null, resumed]));
        let account = self.world.accounts.get(agent).map(|account| AgentLogin {
            id: account_id.unwrap_or(&account.id).to_owned(),
            agent: agent.to_owned(),
            kind: account.kind.clone(),
            env: account.env.clone(),
        });
        soon(account)
    }
}

pub(super) fn remote_of(project: &Project) -> Option<&ProjectRemote> {
    project.remote.as_ref()?.as_ref()
}

impl Hosts for FakeApp {
    fn resolve_cli<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
        agent: &'a str,
        cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<SpawnCli>>> {
        let projects = crate::app::Projects::list(self).unwrap();
        let project = projects.iter().find(|project| project.path == project_path);
        if let Some(remote) = project.and_then(remote_of) {
            if let Some(reason) = &self.world.host_fails {
                return soon(Err(Self::failure(reason)));
            }
            self.log.push(json!(["host", project_path, cwd, agent]));
            let place = CliPlace::Ssh(SshCliPlace {
                host_id: remote.host_id.clone(),
                home: "/home/dev".to_owned(),
                shell_name: "bash".to_owned(),
                local_home: "/mirror".to_owned(),
                roots: vec![SshRoot {
                    local: project_path.to_owned(),
                    host: remote.path.clone(),
                }],
                linux_cli_path: Some(agent.to_owned()),
                files: None,
            });
            return soon(Ok(Some(SpawnCli {
                cli_path: agent.to_owned(),
                cli_target: Some(CliTarget::new(place, agent)),
                remote: Some(SpawnRemote {
                    host_id: remote.host_id.clone(),
                    cwd: remote.path.clone(),
                    shell_name: "bash".to_owned(),
                }),
                version: None,
            })));
        }
        if self.changes_of(agent).unwrap().not_found {
            return soon(Ok(None));
        }
        soon(Ok(Some(SpawnCli {
            cli_path: cli_path_override.map_or_else(|| format!("/bin/{agent}"), str::to_owned),
            cli_target: None,
            remote: None,
            version: Some("1.2.3".to_owned()),
        })))
    }

    fn pull_files<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<Option<Box<dyn HostFileSync>>>> {
        let files = self.world.host_files.as_ref().map(|fails| {
            self.log.push(json!(["pull"]));
            let files = FakeHostFiles {
                log: self.log.clone(),
                push_fails: fails == "push fails",
            };
            Box::new(files) as Box<dyn HostFileSync>
        });
        soon(Ok(files))
    }

    fn local_folder(&self, _: &Project, folder: &str) -> String {
        folder.to_owned()
    }
}

struct FakeHostFiles {
    log: Rc<super::Log>,
    push_fails: bool,
}

impl HostFileSync for FakeHostFiles {
    fn abandon(&self) {
        self.log.push(json!(["abandon"]));
    }

    fn push<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<()>> {
        self.log.push(json!(["push", session_id]));
        soon(if self.push_fails {
            Err(FakeApp::failure("The host is away."))
        } else {
            Ok(())
        })
    }
}

/// What the rules of `resume-prompt-delivery.ts` and `typed-launch-input.ts` answer in the recordings.
impl LaunchRules for FakeApp {
    fn shim<'a>(
        &'a self,
        agent_path: &'a str,
        _: &'a str,
        prompt: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ShimLaunch> {
        soon(ShimLaunch {
            agent_path: agent_path.to_owned(),
            prompt: prompt.map(str::to_owned),
            strategy: ShimLaunchStrategy::Unchanged,
        })
    }

    fn rides_command_line(&self, launch: PromptLaunch<'_>) -> bool {
        if launch.is_resuming {
            return !self.changes_of(launch.agent).unwrap().typed_resume;
        }
        !launch.may_be_typed || launch.prompt.len() < 100_000
    }

    fn may_be_typed_instead(&self, _: &str, is_resuming: bool, may_be_typed: bool) -> bool {
        is_resuming || may_be_typed
    }

    fn is_cut_short(&self, built: BuiltCommand<'_>) -> Result<bool> {
        Ok(self.changes_of(built.agent).unwrap().cut_short)
    }
}

impl Spending for FakeApp {
    fn capture(&self, _: &Session) -> Result<()> {
        self.log.push(json!(["usage"]));
        // Set by a test: the cost cannot be written.
        if let Some(reason) = self.turns.get::<String>("captureFails") {
            return Err(Self::failure(&reason));
        }
        Ok(())
    }

    fn index_turns(&self, turns: OffTaskAgentTurns) -> LocalBoxFuture<'static, Result<()>> {
        let request = json!({
            "projectId": turns.project_id, "sessionId": turns.session_id, "agentSessionId": turns.agent_session_id,
            "sessionType": turns.session_type, "cwd": turns.cwd, "cliTarget": turns.cli_target,
            "transcriptPath": turns.transcript_path, "remoteTargets": [],
        });
        self.log
            .push(json!(["retrieval", "index.offTaskAgentTurns", request]));
        soon(self.fail_if_told("index"))
    }
}

impl Messages for FakeApp {
    fn paste(&self, message: AgentMessage, on_missed: Box<dyn FnOnce(&str)>) {
        // Set by a test: the message cannot be typed.
        if let Some(reason) = self.turns.get::<String>("pasteFails") {
            on_missed(&reason);
            return;
        }
        let log = self.log.clone();
        self.timers.after(Duration::from_secs(1), move || {
            log.push(json!(["paste", message.session_id, message.message]));
        });
    }
}
