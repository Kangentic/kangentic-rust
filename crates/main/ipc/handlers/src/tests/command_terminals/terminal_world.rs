//! `fixtures/record/terminal-app.ts`: the app around the Command Terminals.

use std::cell::{Cell, OnceCell, RefCell};
use std::future::poll_fn;
use std::rc::{Rc, Weak};
use std::sync::mpsc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_accounts::homes::env::build_session_env;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, place_from_stored};
use kangentic_agent_common::agent::cli::npm_shim_target::{BatchShimGiveUp, BatchShimGiveUpDetail};
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_core::adapter::SettingsChangeSpec;
use kangentic_agent_launch::launch::{FreshAgentSessionId, RemoteFileDeclaration};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_browser_sessions::registry::BrowserSurfaceKind;
use kangentic_db_repositories::CommandTerminalHistoryRow;
use kangentic_git_core::process::git_client::GitFileStatus;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::{LaunchReports, PreflightFailure};
use kangentic_ipc_task_lifecycle::app::{
    AgentSessionReport, Agents, BackgroundStopper, EventListener, ServiceAgent, SessionEvents,
    SessionListener, ToolServer, UsageListener,
};
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_background_session::BackgroundStops;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_browser::TerminalBrowsers;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_history::TerminalHistoryApp;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_leftovers::{
    CommandTerminalLeftovers, LaterReapOutcome, ReapReportHold,
};
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::{
    TerminalHosts, TerminalSessions,
};
use kangentic_ipc_task_lifecycle::tasks::task_windows::PopOutWindows;
use kangentic_pty_host::protocol::RemoteLinkState;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::lifecycle::session_spawn_flow::SpawnError;
use kangentic_pty_lifecycle::spawn::agent_start_refused::{
    AgentStartRefusedError, BatchShimRefusedFor, StartRefusal,
};
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_pty_sessions::manager::{CommandTerminalEnd, StartError};
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::files::host_script::HostScriptRunner;
use kangentic_remote_hosts::sessions::remote_launch::{LaunchAgent as HostedAgent, RemoteLaunch};
use kangentic_remote_link::protocol::messages::HelperSessionRecord;
use kangentic_shared_types::{
    AppConfig, BoardPromptSendResult, CommandTerminalHistorySearchResult, ExitSequenceStep,
    ResolvedExecutionTarget, ResumeAccountMatch, Secret, Session, SessionEvent,
    SessionIdCreationOutcome, SessionUsage, SpawnRemote, SpawnSessionInputRestoredGrid,
    SshHostConnectionState, StoredCliTarget,
};
use kangentic_transition_engine::agent::{Agent, Asked, ResumePromptDelivery};
use kangentic_transition_engine::main_thread::Listening;
use kangentic_transition_engine::transition_engine::{
    FreshConversation, LaunchAgent, PulledFiles, ResolvedAccount, ResumedConversation,
    SpawnCommandOptions, StartAccounts, StartCli, StartHosts,
};
use kangentic_workflows::agent::agent_app::{McpConnection, Settings};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

use crate::app::{Background, Failure, SessionPathContext, Sessions};
use crate::command_terminals::{
    CliSearch, CommandTerminalSessions, CommandTerminals, LinkListener, LostTerminalReaps,
    OpeningPrompts, SavedPrompts, StartCheckout, StartGit, TerminalAgent, TerminalAgents,
    TerminalClis,
};
use crate::register_all::messages::caught;
use crate::tests::bench::Bench;
use crate::tests::world::FakeApp;

type Later<Done> = LocalBoxFuture<'static, Result<Done, Failure>>;

struct Listeners<Listener: ?Sized>(RefCell<Vec<(u32, Rc<Listener>)>>, Cell<u32>);

impl<Listener: ?Sized> Default for Listeners<Listener> {
    fn default() -> Self {
        Self(RefCell::default(), Cell::default())
    }
}

struct Heard<Listener: ?Sized>(Weak<Listeners<Listener>>, u32);

impl<Listener: ?Sized> Drop for Heard<Listener> {
    fn drop(&mut self) {
        if let Some(listeners) = self.0.upgrade() {
            listeners.0.borrow_mut().retain(|(id, _)| *id != self.1);
        }
    }
}

impl<Listener: ?Sized + 'static> Listeners<Listener> {
    fn add(self: &Rc<Self>, listener: Rc<Listener>) -> Listening {
        let id = self.1.replace(self.1.get() + 1);
        self.0.borrow_mut().push((id, listener));
        Box::new(Heard(Rc::downgrade(self), id))
    }

    fn each(&self, tell: impl Fn(&Listener)) {
        let listeners = self.0.borrow().clone();
        for (_, listener) in listeners {
            tell(&listener);
        }
    }
}

type Removed = dyn Fn(&str, Option<&Session>);
type Opened = dyn Fn(AgentSessionReport<'_>);

/// What the sessions tell the app.
#[derive(Default)]
pub(in crate::tests) struct Events {
    removed: Rc<Listeners<Removed>>,
    conversations: Rc<Listeners<Opened>>,
    links: Rc<Listeners<LinkListener>>,
}

impl Events {
    pub(in crate::tests) fn link(&self, host_id: &str, state: RemoteLinkState) {
        self.links.each(|listener| listener(host_id, state));
    }

    pub(in crate::tests) fn removed(&self, session: &Session) {
        self.removed
            .each(|listener| listener(&session.id, Some(session)));
    }

    pub(in crate::tests) fn conversation(&self, report: AgentSessionReport<'_>) {
        self.conversations.each(|listener| listener(report));
    }
}

impl SessionEvents for Events {
    fn on_removed(&self, listener: SessionListener) -> Listening {
        self.removed.add(listener)
    }

    fn on_changed(&self, _: SessionListener) -> Listening {
        Box::new(())
    }

    fn on_agent_session_id(&self, listener: Rc<dyn Fn(AgentSessionReport<'_>)>) -> Listening {
        self.conversations.add(listener)
    }

    fn on_event(&self, _: EventListener) -> Listening {
        let _: Option<SessionEvent> = None;
        Box::new(())
    }

    fn on_usage(&self, _: UsageListener) -> Listening {
        let _: Option<SessionUsage> = None;
        Box::new(())
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct AgentFacts {
    by_id: Option<bool>,
    creates: bool,
    captures: bool,
    typed: Option<bool>,
    fresh_delivery: Option<String>,
    exit_sequence: Option<Vec<ExitSequenceStep>>,
    remote_cli_name: Option<String>,
    background: bool,
    stops: bool,
    resumes: bool,
    env: Option<Environment>,
    injects: bool,
}

struct FakeAgent {
    name: String,
    facts: AgentFacts,
    fake: Rc<FakeApp>,
}

pub(in crate::tests) fn place_name(place: Option<&CliPlace>) -> Value {
    match place {
        None => Value::Null,
        Some(CliPlace::Wsl(place)) => json!(["wsl", place.distro]),
        Some(CliPlace::Ssh(_)) => json!(["ssh", null]),
    }
}

/// `ofHost` of the recording.
fn of_host(message: &str) -> Caught {
    let error = match message {
        "old program" => HostError::refusal_named("HostProgramTooOldError", message),
        "no agent there" => HostError::user_configuration_named("RemoteAgentMissingError", message),
        _ => HostError::new(message),
    };
    caught(&error)
}

fn asked<'a, Answer: DeserializeOwned>(answer: Later<Value>) -> Asked<'a, Answer> {
    Box::pin(async {
        let answer = answer.await;
        let answer = answer.map_err(|error| of_host(&error.to_string()))?;
        Ok(serde_json::from_value(answer).unwrap())
    })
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

    fn types_fresh_prompt(&self) -> bool {
        self.facts.fresh_delivery.as_deref() == Some("typed")
    }

    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        ResumePromptDelivery::CommandLine
    }

    fn stops_background_sessions(&self) -> bool {
        self.facts.stops
    }

    fn resolve_resumable_session_id<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, String>> {
        let question = json!([agent_session_id, cwd, place_name(place)]);
        self.facts
            .resumes
            .then(|| asked(self.fake.later("resumable", question)))
    }

    fn locate_session_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
        _: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        let question = json!([agent_session_id, cwd, place_name(place)]);
        asked(self.fake.later("locate", question))
    }
}

/// `releaseCommandHold` asks it to let go.
struct NamedParser(String, Rc<FakeApp>);

impl AgentParser for NamedParser {
    fn name(&self) -> Option<String> {
        Some(self.0.clone())
    }

    fn remove_hooks(&self, cwd: &str, session_id: &str) -> Result<(), Caught> {
        self.1.tell::<()>("release-hold", json!([cwd, session_id]));
        Ok(())
    }
}

impl LaunchAgent for FakeAgent {
    fn name(&self) -> &str {
        &self.name
    }

    fn display_name(&self) -> &str {
        &self.name
    }

    fn session_type(&self) -> &str {
        &self.name
    }

    fn parser(&self) -> Rc<dyn AgentParser> {
        Rc::new(NamedParser(self.name.clone(), self.fake.clone()))
    }

    fn supports_caller_session_id(&self) -> bool {
        self.facts.by_id.unwrap_or(true)
    }

    fn tells_if_first_prompt_may_be_typed(&self) -> bool {
        self.facts.typed.is_some()
    }

    fn first_prompt_may_be_typed(&self, _: &SpawnCommandOptions) -> bool {
        self.facts.typed == Some(true)
    }

    fn exit_sequence(&self) -> Vec<ExitSequenceStep> {
        let own = self.facts.exit_sequence.clone();
        own.unwrap_or_else(|| vec![ExitSequenceStep::Keys("\u{3}".to_owned())])
    }

    fn remote_cli_name(&self) -> Option<&str> {
        self.facts.remote_cli_name.as_deref()
    }

    fn detect<'a>(&'a self, cli_path_override: Option<&'a str>) -> Asked<'a, AgentInfo> {
        let detecting = asked::<Value>(self.fake.later("detect", json!([cli_path_override])));
        Box::pin(async {
            let answer = detecting.await?;
            Ok(AgentInfo {
                found: answer["found"] == json!(true),
                path: answer["path"].as_str().map(str::to_owned),
                ..AgentInfo::default()
            })
        })
    }

    fn ensure_trust<'a>(&'a self, cwd: &'a str, target: Option<&'a CliTarget>) -> Asked<'a, ()> {
        let place = place_name(target.map(CliTarget::place));
        let trusting = asked::<Value>(self.fake.later("trust", json!([cwd, place])));
        Box::pin(async { trusting.await.map(drop) })
    }

    fn fresh_session_id<'a>(
        &'a self,
        asked: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, FreshAgentSessionId> {
        let place = place_name(asked.place);
        let mode = json!(asked.permission_mode);
        let question = json!([
            asked.cli_path,
            asked.working_directory,
            mode,
            asked.prompt,
            place
        ]);
        let making = self.fake.later("fresh-id", question);
        Box::pin(async {
            let made: Option<Fresh> = serde_json::from_value(making.await.unwrap()).unwrap();
            made.map_or(
                FreshAgentSessionId {
                    agent_session_id: None,
                    session_id_creation: SessionIdCreationOutcome::NotAsked,
                },
                |made| FreshAgentSessionId {
                    agent_session_id: made.agent_session_id,
                    session_id_creation: made.session_id_creation,
                },
            )
        })
    }

    fn abandon_fresh_session(&self, _: &str, _: &ResolvedExecutionTarget) {
        unreachable!()
    }

    fn build_command(&self, _: &SpawnCommandOptions) -> Result<String, Caught> {
        unreachable!("a terminal's command asks for the text of its prompts")
    }

    fn build_env(&self, _: &SpawnCommandOptions) -> Result<Option<Environment>, Caught> {
        Ok(self.facts.env.clone())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fresh {
    agent_session_id: Option<String>,
    session_id_creation: SessionIdCreationOutcome,
}

impl ServiceAgent for FakeAgent {
    fn background_session_of<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, Option<String>>> {
        let question = json!([agent_session_id, cwd, place_name(place)]);
        self.facts
            .background
            .then(|| asked(self.fake.later("background-of", question)))
    }

    fn background_stopper(&self) -> Option<BackgroundStopper> {
        None
    }

    fn on_worktree_removed<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, ()>> {
        None
    }

    fn sweep_removed_folder_trust(&self) -> Option<Asked<'_, usize>> {
        None
    }

    fn has_tools_on_first_turn(&self) -> bool {
        false
    }
}

impl TerminalAgent for FakeAgent {
    fn resumes_by_id(&self) -> bool {
        self.supports_caller_session_id() || self.facts.creates || self.facts.captures
    }

    fn creates_session_id(&self) -> bool {
        self.facts.creates
    }

    fn injection_sequence(&self, change: &SettingsChangeSpec) -> Vec<String> {
        if !self.facts.injects {
            return Vec::new();
        }
        let change = json!({
            "model": change.model, "modelChanged": change.model_changed, "effort": change.effort,
            "effortChanged": change.effort_changed,
        });
        self.fake
            .tell::<Option<_>>("injection", json!([change]))
            .unwrap_or_default()
    }

    fn build_terminal_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let mut said = json!(options);
        // The original leaves these out of a terminal's.
        for name in [
            "nonInteractive",
            "bypassAvailable",
            "keepSessionPermissionMode",
        ] {
            said.as_object_mut().unwrap().shift_remove(name);
        }
        let command = self.fake.ask("build", json!([said]));
        let command = command.map_err(|error| Caught::named("Error", &error.to_string()))?;
        Ok(match command.as_str() {
            Some(command) => command.to_owned(),
            None => {
                let prompt = options
                    .prompt
                    .as_deref()
                    .filter(|prompt| !prompt.is_empty());
                let prompt = prompt.map(|prompt| format!(" {prompt}"));
                format!("{} run{}", options.agent_path, prompt.unwrap_or_default())
            }
        })
    }
}

/// The app's agents. An agent asks the app itself, so it holds it.
pub(in crate::tests) struct FakeAgents(pub(in crate::tests) Rc<FakeApp>);

impl FakeAgents {
    fn agent(&self, name: &str) -> Option<Rc<FakeAgent>> {
        Some(Rc::new(FakeAgent {
            name: name.to_owned(),
            facts: self.0.quiet("agents", name)?,
            fake: self.0.clone(),
        }))
    }
}

impl TerminalAgents for FakeAgents {
    fn get(&self, name: &str) -> Option<Rc<dyn TerminalAgent>> {
        Some(self.agent(name)?)
    }
}

impl Agents for FakeAgents {
    fn get(&self, name: &str) -> Option<Rc<dyn ServiceAgent>> {
        Some(self.agent(name)?)
    }

    fn names(&self) -> Vec<String> {
        unreachable!()
    }
}

/// The sessions of the app. Their list is an answer of the app, which a start and an end change.
pub(in crate::tests) struct FakeSessions {
    pub(in crate::tests) fake: Rc<FakeApp>,
    pub(in crate::tests) events: Rc<Events>,
    /// The shell that waits.
    pub(in crate::tests) ready_shell: Rc<RefCell<Option<SpawnRequest>>>,
    /// The sessions of the starts that are on their way to a shell.
    pub(in crate::tests) claimed_shells: Rc<RefCell<Vec<String>>>,
}

impl FakeSessions {
    pub(in crate::tests) fn drop_session(&self, session_id: &str) {
        let left = Sessions::list(&*self.fake).into_iter();
        let left: Vec<_> = left.filter(|session| session.id != session_id).collect();
        self.fake.now_answers("sessions", json!(left));
    }

    fn add(fake: &FakeApp, session: &Session) {
        let mut sessions = Sessions::list(fake);
        sessions.push(session.clone());
        fake.now_answers("sessions", json!(sessions));
    }

    fn grid_of(&self, name: &str, session_id: &str) -> Option<SpawnSessionInputRestoredGrid> {
        self.fake.quiet(name, session_id)
    }
}

fn question_of(request: &SpawnRequest) -> Value {
    let mut input = json!(request.input);
    input["parser"] = json!(request.agent.as_ref().unwrap().name());
    json!([input])
}

impl Sessions for FakeSessions {
    fn list(&self) -> Vec<Session> {
        Sessions::list(&*self.fake)
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        Sessions::get(&*self.fake, session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.fake.agent_name(session_id)
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.fake.cli_target(session_id)
    }

    fn home_account_id(&self, session_id: &str) -> Option<String> {
        self.fake.home_account_id(session_id)
    }

    fn path_context(&self, _: &str) -> Option<SessionPathContext> {
        unreachable!()
    }

    fn reported_plan_mode(&self, _: &str) -> Option<bool> {
        unreachable!()
    }

    fn end_command_terminal(&self, _: &str) {
        unreachable!()
    }

    fn end_shell_pane(&self, _: &str) -> Later<()> {
        unreachable!()
    }
}

impl TerminalSessions for FakeSessions {
    fn adopt_remote_session(&self, request: SpawnRequest) -> Later<Option<Session>> {
        let adopting = self.fake.later("adopt", question_of(&request));
        let fake = self.fake.clone();
        Box::pin(async move {
            let taken: Option<Session> = serde_json::from_value(adopting.await?).unwrap();
            if let Some(taken) = &taken {
                Self::add(&fake, taken);
            }
            Ok(taken)
        })
    }

    fn rename_command_terminal(&self, session_id: &str, name: Option<&str>) {
        self.fake.tell::<Value>("rename", json!([session_id, name]));
    }

    fn set_command_terminal_label(&self, session_id: &str, label: &str) {
        self.fake.tell("label", json!([session_id, label]))
    }

    fn announce_agent_session_id(&self, report: AgentSessionReport<'_>) {
        let AgentSessionReport {
            session_id,
            task_id,
            project_id,
            agent_session_id,
        } = report;
        let said = json!([session_id, task_id, project_id, agent_session_id]);
        self.fake.tell::<()>("agent-session-id", said);
        self.events.conversation(report);
    }
}

fn start_error(text: &str, agent_name: Option<String>) -> StartError {
    let refusal = match text {
        "too long" => StartRefusal::CommandTooLong,
        "shim" => StartRefusal::BatchShimUnresolved {
            detail: BatchShimGiveUpDetail {
                gave_up: BatchShimGiveUp::Unreadable,
                ps1: None,
                shape: None,
                target: None,
                target_kind: None,
                variable: None,
                variable_name: None,
                launcher_arguments: None,
                launcher_starts: None,
                launcher_lines: None,
            },
            refused_for: BatchShimRefusedFor::TooLong,
        },
        _ => return SpawnError::NoShell(text.to_owned()).into(),
    };
    SpawnError::Refused(AgentStartRefusedError {
        refusal,
        agent_name,
    })
    .into()
}

impl CommandTerminalSessions for FakeSessions {
    fn shell(&self) -> Later<String> {
        let shell = self.fake.later("shell", json!([]));
        Box::pin(async { Ok(shell.await?.as_str().unwrap_or("bash").to_owned()) })
    }

    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'static, Result<Session, StartError>> {
        let spawning = self.fake.later("spawn", question_of(&request));
        let fake = self.fake.clone();
        let claimed = self.claimed_shells.clone();
        let input = request.input;
        Box::pin(async move {
            let told = spawning.await;
            let told =
                told.map_err(|error| start_error(&error.to_string(), input.agent_name.clone()))?;
            claimed
                .borrow_mut()
                .retain(|claimed| input.id.as_ref() != Some(claimed));
            let mut session = json!({
                "id": input.id, "pid": 1, "status": "running", "startedAt": "t", "exitCode": null,
                "resuming": false, "taskId": input.task_id, "projectId": input.project_id, "cwd": input.cwd,
                "shell": input.shell, "transient": true, "commandTerminalSlot": input.command_terminal_slot,
                "commandTerminalBranch": input.command_terminal_branch, "agentSessionId": input.agent_session_id,
                "accountId": input.account_id, "hasUserInput": input.has_user_input.unwrap_or_default(),
            });
            if let Value::Object(told) = told {
                session.as_object_mut().unwrap().extend(told);
            }
            let session: Session = serde_json::from_value(session).unwrap();
            Self::add(&fake, &session);
            Ok(session)
        })
    }

    fn open_ready_shell(
        &self,
        request: SpawnRequest,
    ) -> LocalBoxFuture<'static, Result<(), StartError>> {
        let opening = self
            .fake
            .later("open-ready-shell", json!([request.input.id]));
        let ready = self.ready_shell.clone();
        Box::pin(async move {
            opening.await.unwrap();
            *ready.borrow_mut() = Some(request);
            Ok(())
        })
    }

    fn is_shell_ready(&self, session_id: &str) -> bool {
        let ready = self.ready_shell.borrow();
        ready
            .as_ref()
            .is_some_and(|request| request.input.id.as_deref() == Some(session_id))
    }

    fn claim_ready_shell(&self, session_id: &str) -> bool {
        let is_ready = self.is_shell_ready(session_id);
        if is_ready {
            self.ready_shell.take();
            self.claimed_shells.borrow_mut().push(session_id.to_owned());
        }
        is_ready
    }

    fn end_ready_shell(&self, session_id: &str) {
        if self.is_shell_ready(session_id) {
            self.ready_shell.take();
        }
        let mut claimed = self.claimed_shells.borrow_mut();
        claimed.retain(|claimed| claimed != session_id);
    }

    fn end_terminal(&self, session_id: &str, respawn: bool) -> CommandTerminalEnd {
        let row = Sessions::get(&*self.fake, session_id);
        let outcome: Option<String> = self.fake.tell("end", json!([session_id, respawn]));
        match (outcome.as_deref(), row) {
            (Some("not-command-terminal"), _) => CommandTerminalEnd::NotCommandTerminal,
            (None, Some(mut row)) => {
                self.drop_session(session_id);
                row = with(&row, json!({ "status": "exited" }));
                if respawn {
                    row = with(&row, json!({ "commandTerminalRespawn": true }));
                }
                self.events.removed(&row);
                CommandTerminalEnd::Ended
            }
            _ => CommandTerminalEnd::NotFound,
        }
    }

    fn rename_terminal(&self, session_id: &str, name: Option<&str>) -> bool {
        self.fake
            .tell::<Option<bool>>("rename", json!([session_id, name]))
            .unwrap_or(true)
    }

    fn set_branch(&self, session_id: &str, branch: &str) {
        self.fake.tell("branch", json!([session_id, branch]))
    }

    fn last_desktop_grid(&self, session_id: &str) -> Option<SpawnSessionInputRestoredGrid> {
        self.grid_of("desktop-grid", session_id)
    }

    fn grid(&self, session_id: &str) -> Option<SpawnSessionInputRestoredGrid> {
        self.grid_of("grid", session_id)
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, ()> {
        let exit = self.fake.later("await-exit", json!([session_id]));
        Box::pin(async { exit.await.map(drop).unwrap() })
    }

    fn has_live_or_starting(&self, task_id: &str) -> bool {
        self.fake
            .tell::<Option<bool>>("tag-live", json!([task_id]))
            .unwrap_or_default()
    }

    fn on_remote_link(&self, listener: Rc<LinkListener>) -> Listening {
        self.events.links.add(listener)
    }

    fn schedule_keystrokes(&self, session_id: &str, commands: Vec<String>) {
        self.fake.tell("keystrokes", json!([session_id, commands]))
    }
}

pub(in crate::tests) fn with(session: &Session, changes: Value) -> Session {
    let mut session = json!(session);
    let Value::Object(changes) = changes else {
        unreachable!()
    };
    session.as_object_mut().unwrap().extend(changes);
    serde_json::from_value(session).unwrap()
}

impl BackgroundStops for FakeApp {
    fn stop<'a>(
        &'a self,
        agent: &'a dyn ServiceAgent,
        agent_session_id: &'a str,
        cli_path: &'a str,
        account_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<bool, Failure>> {
        let question = json!([agent.name(), agent_session_id, cli_path, account_id]);
        let stopping = self.later("stop-background", question);
        Box::pin(async { Ok(stopping.await? == json!(true)) })
    }
}

/// The clean-up asks this for a terminal's browser. Only the shell beside it is written down.
impl TerminalBrowsers for FakeApp {
    fn end_shell_pane(&self, project_id: &str, slot: &str) -> Later<()> {
        let ending = self.later("end-terminal-shell", json!([project_id, slot]));
        Box::pin(async { ending.await.map(drop) })
    }

    fn surfaces(&self, _: &str, _: &str) -> Vec<(String, BrowserSurfaceKind)> {
        Vec::new()
    }

    fn mark_deliberate_close(&self, _: &[String]) {}

    fn destroy_lanes(&self, _: &str) {}

    fn forget_agent_control(&self, _: &str, _: &str) {}

    fn forget_idle_close(&self, _: &str) {}

    fn clear_reason(&self, _: &str) {}

    fn release_pages(&self, _: &str) -> Later<()> {
        Box::pin(async { Ok(()) })
    }

    fn clear_address(&self, _: &str, _: &str) -> Result<(), Failure> {
        Ok(())
    }

    fn clear_layout(&self, _: &str, _: &str) -> Result<(), Failure> {
        Ok(())
    }

    fn discard_draft(&self, _: &str, _: &str) -> Later<()> {
        Box::pin(async { Ok(()) })
    }
}

impl PopOutWindows for FakeApp {
    fn close_for_task(&self, _: &str, _: &str) -> Result<usize, Failure> {
        unreachable!()
    }

    fn open_keys(&self) -> Vec<String> {
        unreachable!()
    }

    fn has_browser(&self, _: &str, _: &str) -> bool {
        false
    }

    fn close_browser(&self, _: &str, _: &str) -> Result<(), Failure> {
        unreachable!()
    }
}

struct FakeHold(Rc<Bench>);

impl ReapReportHold for FakeHold {
    fn settle(&self, outcome: LaterReapOutcome) {
        let outcome = match outcome {
            LaterReapOutcome::Failed => "failed",
            LaterReapOutcome::Done => "done",
            LaterReapOutcome::Skipped => "skipped",
            LaterReapOutcome::NoneDue => "none_due",
        };
        self.0.log(json!(["settle", outcome]));
    }
}

impl LostTerminalReaps for FakeApp {
    fn hold_reports(&self) -> Rc<dyn ReapReportHold> {
        Rc::new(FakeHold(self.bench.clone()))
    }

    fn reap(&self, leftovers: &CommandTerminalLeftovers, _: Rc<dyn ReapReportHold>) -> Later<bool> {
        let CommandTerminalLeftovers {
            project_path,
            id,
            title,
            wsl_distros,
        } = leftovers;
        let reaping = self.later("reap", json!([project_path, id, title, wsl_distros]));
        Box::pin(async { Ok(reaping.await? != json!("failed")) })
    }
}

/// The history asks the terminals themselves to claim what a restart brings back.
pub(in crate::tests) struct HistoryApp {
    pub(in crate::tests) fake: Rc<FakeApp>,
    pub(in crate::tests) terminals: OnceCell<Weak<CommandTerminals>>,
}

impl TerminalHistoryApp for HistoryApp {
    fn conversation_available(&self, row: &CommandTerminalHistoryRow) -> Later<bool> {
        let question = json!([
            row.agent_session_id,
            row.agent_name,
            row.cwd,
            row.cli_target
        ]);
        let looking = self.fake.later("available", question);
        Box::pin(async { Ok(looking.await? == json!(true)) })
    }

    fn notify_changed(&self, project_id: &str) {
        self.fake.tell("history-changed", json!([project_id]))
    }

    fn conversation_ended(&self, project_id: &str, agent_session_id: &str) {
        let ended = json!([project_id, agent_session_id]);
        self.fake.tell("conversation-ended", ended)
    }

    fn search_text(
        &self,
        project_id: &str,
        query: &str,
    ) -> Later<CommandTerminalHistorySearchResult> {
        let searching = self.fake.later("search", json!([project_id, query]));
        Box::pin(async { Ok(serde_json::from_value(searching.await?)?) })
    }

    fn claim_restore(&self, project_id: &str) {
        let terminals = self.terminals.get().and_then(Weak::upgrade).unwrap();
        terminals.claim_restore(project_id);
    }

    fn remote_conversation_ids(&self, project_id: &str) -> Result<Vec<String>, Failure> {
        let held = self.fake.look("remote-ids", project_id)?;
        Ok(serde_json::from_value::<Option<_>>(held)?.unwrap_or_default())
    }
}

#[derive(Deserialize)]
struct Launch {
    target: StoredCliTarget,
    remote: SpawnRemote,
}

fn target_of(stored: &StoredCliTarget) -> CliTarget {
    let cli_path = json!(stored)["linuxCliPath"].as_str().unwrap().to_owned();
    CliTarget::new(place_from_stored(stored).unwrap(), cli_path)
}

impl FakeApp {
    fn of_the_host(
        &self,
        name: &str,
        values: Value,
    ) -> LocalBoxFuture<'static, Result<Value, HostError>> {
        let answer = self.later(name, values);
        Box::pin(async {
            answer
                .await
                .map_err(|error| HostError::new(error.to_string()))
        })
    }
}

impl TerminalHosts for FakeApp {
    fn is_connected(&self, host_id: &str) -> bool {
        let state: Option<String> = self.quiet("host-state", host_id);
        state.is_none_or(|state| state == "connected")
    }

    fn sessions(
        &self,
        host_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, HostError>> {
        let sessions = self.of_the_host("snapshot", json!([host_id]));
        Box::pin(async {
            let sessions: Option<_> = serde_json::from_value(sessions.await?).unwrap();
            Ok(sessions.unwrap_or_default())
        })
    }

    fn resolve_launch<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
        agent: HostedAgent<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<RemoteLaunch>, HostError>> {
        let question = json!([project_path, cwd, agent.display_name, agent.remote_cli_name]);
        let launch = self.of_the_host("resolve-launch", question);
        Box::pin(async {
            let launch: Option<Launch> = serde_json::from_value(launch.await?).unwrap();
            Ok(launch.map(|launch| RemoteLaunch {
                target: target_of(&launch.target),
                remote: launch.remote,
            }))
        })
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Found {
    cli_path: Option<String>,
    target: Option<StoredCliTarget>,
    remote: Option<SpawnRemote>,
    version: Option<String>,
    missing: bool,
}

impl TerminalClis for FakeApp {
    fn find<'a>(
        &'a self,
        search: CliSearch<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Failure>> {
        let CliSearch {
            project_path,
            cwd,
            agent,
            chosen,
            require_remote,
        } = search;
        let question = json!([
            project_path,
            cwd,
            agent.display_name(),
            chosen,
            require_remote
        ]);
        let finding = self.later("find-cli", question);
        Box::pin(async {
            let found = finding.await.map_err(|error| of_host(&error.to_string()))?;
            let found: Option<Found> = serde_json::from_value(found).unwrap();
            let found = found.unwrap_or_default();
            Ok((!found.missing).then(|| StartCli {
                cli_path: found
                    .cli_path
                    .unwrap_or_else(|| "/usr/bin/claude".to_owned()),
                cli_target: found.target.as_ref().map(target_of),
                remote: found.remote,
                version: found.version,
            }))
        })
    }

    fn link_state(&self, host_id: &str) -> Option<SshHostConnectionState> {
        self.quiet("host-state", host_id)
            .or(Some(SshHostConnectionState::Connected))
    }
}

struct FakePulled(Rc<FakeApp>);

impl PulledFiles for FakePulled {
    fn push<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<(), Caught>> {
        let pushing = asked::<Value>(self.0.later("push-files", json!([session_id])));
        Box::pin(async { pushing.await.map(drop) })
    }

    fn abandon(&self) {
        self.0.tell("abandon-files", json!([]))
    }
}

pub(in crate::tests) struct FakeHosts(pub(in crate::tests) Rc<FakeApp>);

impl StartHosts for FakeHosts {
    fn find_cli<'a>(
        &'a self,
        _: Option<&'a str>,
        _: &'a str,
        _: &'a dyn LaunchAgent,
        _: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Caught>> {
        unreachable!()
    }

    fn runs_on_host<'a>(
        &'a self,
        _: Option<&'a str>,
        _: &'a str,
        _: &'a dyn LaunchAgent,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        unreachable!()
    }

    fn attachments_on_host<'a>(
        &'a self,
        _: Option<&'a str>,
        _: &'a [String],
        _: Option<String>,
        _: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        unreachable!()
    }

    fn pull_files<'a>(
        &'a self,
        _: Option<&'a RemoteFileDeclaration>,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
    ) -> LocalBoxFuture<'a, Result<Option<Rc<dyn PulledFiles>>, Caught>> {
        let pulling = self.0.later("pull-files", json!([cwd, place_name(place)]));
        let pulling = asked::<Option<bool>>(pulling);
        Box::pin(async {
            let is_pulled = pulling.await? == Some(true);
            Ok(is_pulled.then(|| Rc::new(FakePulled(self.0.clone())) as Rc<dyn PulledFiles>))
        })
    }

    fn script_runner(&self, _: Option<&str>, _: &str) -> Result<Option<HostScriptRunner>, Caught> {
        unreachable!()
    }
}

impl StartAccounts for FakeApp {
    fn resolve<'a>(
        &'a self,
        agent_name: &'a str,
        chosen: Option<&'a str>,
        conversation: Option<Option<&'a str>>,
        resume: Option<ResumedConversation<'a>>,
    ) -> LocalBoxFuture<'a, Option<ResolvedAccount>> {
        assert_eq!(conversation, None);
        let resumed = resume
            .map(|resume| json!({ "agentSessionId": resume.agent_session_id, "cwd": resume.cwd }));
        let resolving = self.later("resolve-account", json!([agent_name, chosen, resumed]));
        Box::pin(async {
            let account: Option<Login> = serde_json::from_value(resolving.await.ok()?).unwrap();
            account.map(|account| ResolvedAccount {
                id: account.id,
                agent: account.agent,
                kind: serde_json::from_value(account.kind).unwrap(),
                env: account.env,
            })
        })
    }

    fn conversation_account(
        &self,
        _: &[kangentic_shared_types::SessionRecord],
        _: Option<&str>,
        _: bool,
    ) -> Option<Option<String>> {
        unreachable!()
    }

    fn resume_match(
        &self,
        _: Option<Option<&str>>,
        _: Option<&ResolvedAccount>,
    ) -> ResumeAccountMatch {
        unreachable!()
    }

    fn session_env(
        &self,
        agent_env: Option<Environment>,
        account: Option<&ResolvedAccount>,
    ) -> Option<Environment> {
        build_session_env(agent_env, account.map(|account| &account.env))
    }

    fn stop_background_session(
        &self,
        _: &Rc<dyn LaunchAgent>,
        _: &str,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Caught>> {
        unreachable!()
    }
}

#[derive(Deserialize)]
struct Login {
    id: String,
    agent: String,
    kind: Value,
    env: Environment,
}

pub(in crate::tests) struct FakeSettings(pub(in crate::tests) Rc<FakeApp>);

impl FakeSettings {
    /// The app's own settings with the recording's changes, section by section.
    fn config(&self) -> Rc<AppConfig> {
        let mut config = json!(AppConfig::default());
        let changes: Option<IndexMap<String, Map<String, Value>>> = self.0.quiet("config", "");
        for (section, values) in changes.unwrap_or_default() {
            if !config[&section].is_object() {
                config[&section] = json!({});
            }
            config[&section].as_object_mut().unwrap().extend(values);
        }
        Rc::new(serde_json::from_value(config).unwrap())
    }
}

impl Settings for FakeSettings {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        self.config()
    }

    fn global(&self) -> Rc<AppConfig> {
        self.config()
    }

    fn default_base_branch(&self, _: &str) -> String {
        self.0
            .quiet("board-branch", "")
            .unwrap_or_else(|| "trunk".to_owned())
    }
}

impl ToolServer for FakeApp {
    fn connection(&self, project_id: &str) -> Option<McpConnection> {
        let address: String = self.quiet("tools", "")?;
        Some(McpConnection {
            url: format!("{address}/{project_id}"),
            token: Secret("secret".to_owned()),
        })
    }
}

#[derive(Deserialize)]
struct Changed {
    index: char,
    working_dir: char,
}

#[derive(Deserialize, Default)]
struct Status {
    files: Vec<Changed>,
}

/// The last part is whether git has said the commit since a step that may have moved the folder.
struct FakeCheckout(Rc<FakeApp>, String, Cell<bool>);

impl StartCheckout for FakeCheckout {
    fn head(&self) -> LocalBoxFuture<'_, Result<String, Failure>> {
        self.2.set(true);
        let head = self.0.later("head", json!([]));
        Box::pin(async { Ok(head.await?.as_str().unwrap_or("main\n").to_owned()) })
    }

    fn commit(&self) -> Option<String> {
        self.0.quiet("commit", "").filter(|_| self.2.get())
    }

    fn status(&self) -> LocalBoxFuture<'_, Result<Vec<GitFileStatus>, Failure>> {
        let status = self.0.later("status", json!([]));
        Box::pin(async {
            let status: Option<Status> = serde_json::from_value(status.await?).unwrap();
            let files = status.unwrap_or_default().files.into_iter();
            let file = |file: Changed| GitFileStatus {
                path: "file".to_owned(),
                index: file.index,
                working_dir: file.working_dir,
                from: None,
            };
            Ok(files.map(file).collect())
        })
    }

    fn check_out<'a>(&'a self, branch: &'a str) -> LocalBoxFuture<'a, Result<(), Failure>> {
        self.2.set(false);
        let checking_out = self.0.later("check-out", json!([self.1, branch]));
        Box::pin(async { checking_out.await.map(drop) })
    }

    fn fast_forward<'a>(&'a self, start_point: &'a str) -> LocalBoxFuture<'a, Result<(), Failure>> {
        self.2.set(false);
        let merging = self.0.later("merge", json!([start_point]));
        Box::pin(async { merging.await.map(drop) })
    }
}

pub(in crate::tests) struct FakeGit(pub(in crate::tests) Rc<FakeApp>);

impl StartGit for FakeGit {
    fn at(&self, directory: &str) -> Later<Rc<dyn StartCheckout>> {
        let checkout = FakeCheckout(self.0.clone(), directory.to_owned(), Cell::new(false));
        Box::pin(async { Ok(Rc::new(checkout) as _) })
    }

    fn fetch(
        &self,
        directory: &str,
        branch: &str,
        signal: Option<CancellationToken>,
    ) -> LocalBoxFuture<'static, String> {
        let question = json!([directory, branch, signal.is_some()]);
        let fetching = self.0.later("fetch", question);
        let start_point = format!("origin/{branch}");
        Box::pin(async move {
            let fetched = fetching.await.unwrap();
            fetched.as_str().map_or(start_point, str::to_owned)
        })
    }
}

impl SavedPrompts for FakeApp {
    fn message(&self, project_path: &str, prompt_id: &str) -> Result<String, Failure> {
        let message = self.ask("saved-prompt", json!([project_path, prompt_id]))?;
        Ok(message.as_str().unwrap().to_owned())
    }

    fn send(
        &self,
        session_id: Option<&str>,
        prompt_id: Option<&str>,
    ) -> Later<BoardPromptSendResult> {
        let sending = self.later("send-prompt", json!([session_id, prompt_id]));
        Box::pin(async { Ok(serde_json::from_value(sending.await?).unwrap()) })
    }
}

impl OpeningPrompts for FakeApp {
    fn queued_started(&self, session_id: &str) -> LocalBoxFuture<'static, bool> {
        let started = self.later("queued-started", json!([session_id]));
        Box::pin(started.map(|started| started.unwrap() == json!(true)))
    }

    fn deliver(
        &self,
        task_id: &str,
        session_id: &str,
        prompt: &str,
    ) -> LocalBoxFuture<'static, bool> {
        let sending = self.later("deliver", json!([task_id, session_id, prompt]));
        Box::pin(sending.map(|failed| failed.unwrap() != json!(true)))
    }
}

impl LaunchReports for FakeApp {
    fn preflight(&self, failure: PreflightFailure<'_>) {
        assert!(!failure.already_counted);
        self.bench.log(json!([
            "preflight",
            failure.cause,
            failure.error.to_string(),
            failure.agent,
            failure.start_path
        ]));
    }
}

pub(in crate::tests) struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, error: &Caught, _: ReportDetails) -> bool {
        panic!("{error}")
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

pub(in crate::tests) struct NoPrograms;

impl Processes for NoPrograms {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

pub(in crate::tests) fn is_slash_command(message: &str) -> bool {
    let name = message.trim_start().strip_prefix('/').unwrap_or_default();
    let is_in_name = |letter: char| letter.is_ascii_alphanumeric() || "_:.-".contains(letter);
    let after = name.trim_start_matches(is_in_name);
    name.starts_with(|letter: char| letter.is_ascii_alphabetic())
        && !after.starts_with(|letter: char| !letter.is_whitespace())
}

/// Work that asks the disk in the middle, which has to be done by the end of a step.
pub(in crate::tests) fn asks_disk<Done: 'static>(
    runtime: &Rc<Runtime>,
    mut work: LocalBoxFuture<'static, Done>,
) -> LocalBoxFuture<'static, Done> {
    let runtime = runtime.clone();
    Box::pin(poll_fn(move |context| {
        let _entered = runtime.enter();
        // The disk begins when the poll is over. A read that is done within it would let its work overtake the one before.
        let (over, is_over) = mpsc::channel::<()>();
        runtime.spawn_blocking(move || is_over.recv());
        let polled = work.poll_unpin(context);
        drop(over);
        if polled.is_pending() {
            let (asked, answered) = mpsc::channel();
            runtime.spawn_blocking(move || asked.send(()).unwrap());
            answered.recv().unwrap();
        }
        polled
    }))
}

pub(in crate::tests) struct DiskWork {
    pub(in crate::tests) bench: Rc<Bench>,
    pub(in crate::tests) runtime: Rc<Runtime>,
}

impl Background for DiskWork {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.bench.spawn(asks_disk(&self.runtime, work));
    }
}
