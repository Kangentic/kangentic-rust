//! The agents, their terminals and the rest of the app around a start, as `fixtures/record/spawns.ts` makes them up.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashSet;
use std::error::Error;
use std::future::ready;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{Either, LocalBoxFuture, select};
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, WslShellSpec, WslTags};
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::board_prompts::{PromptProject, PromptVarsHost, VarsFailure};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::launch::{FreshAgentSessionId, RemoteFileDeclaration};
use kangentic_agent_launch::prompt::{
    RemoteAgentPaths, TaskVarsHost, WorkflowLines, WorkflowXmlInput,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_automations::adapters::{WebhookRequest, WebhookResponse, Webhooks};
use kangentic_automations::app::{
    AgentRun, AnswerAgent, AnswerAgents, AnswerFolders, AutomationNotices, BackgroundAccounts,
    BackgroundRunAccount, InRunFolder, PasteErrors,
};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, KeyScheduler, KeysIdle, MessageRules, OnReport, PasteOptions,
    TerminalPaste, TurnCompletion, TurnWait, TurnWaits,
};
use kangentic_automations::turn_end::{MoveFromRow, TextObserver, TurnOfSession};
use kangentic_automations::{AbortController, AbortSignal};
use kangentic_config::outside::Later;
use kangentic_database::Stamps;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::worktree::worktree_head::{CommitSubject, CommitsSince};
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::terminal_submit::{InjectionCommand, InjectionVerifyMode};
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_remote_hosts::files::host_script::{HostScriptRunner, host_script_runner};
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    ActivityState, AgentCapabilities, AnswerCapabilities, AppConfig, NotificationInput, Number,
    ProjectRemote, ResumeAccountMatch, Session, SessionIdCreationOutcome, SessionRecord,
    SessionStatus, StoredCliTarget, SubmissionContextType, SwimlaneRole, Task,
};
use kangentic_transition_engine::agent::{Agent, Asked, ResumePromptDelivery, SubmissionVerifier};
use kangentic_transition_engine::cleanup::cleanup_outside::SessionEnds;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome, ScheduleKeystrokesOptions,
};
use kangentic_transition_engine::resume::expired_recap_sources::GitRuns;
use kangentic_transition_engine::transition_engine::{
    AgentStart, FreshConversation, LaunchAgent, PulledFiles, ResolvedAccount, ResumedConversation,
    SpawnCommandOptions, StartAccounts, StartCli, StartHosts, StartSessions,
};
use kangentic_workflows::agent::agent_app::Settings;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::bench::Bench;
use super::world::FakeApp;
use crate::agents::agent_spawn::{
    CommitReads, FinalReplies, OpenBoard, ResumeControllers, StartGit,
};
use crate::app::{Agents, BackgroundStopper, Failure, ServiceAgent, SessionPathContext, Sessions};
use crate::messages::owed_message_delivery::{
    BackgroundMessages, KeystrokeScheduler, OnMessageOutcome,
};

thread_local! {
    /// The app of the list that runs, for the stand-ins that have to be `Send` and so cannot hold it.
    pub(super) static APP: RefCell<Option<Rc<FakeApp>>> = const { RefCell::new(None) };
}

fn running() -> Rc<FakeApp> {
    APP.with_borrow(|app| app.clone().unwrap())
}

fn whole(number: f64) -> Value {
    json!(Number::new(number))
}

fn failed(error: &Failure) -> Caught {
    Caught::named("Error", &error.to_string())
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AgentFacts {
    input_box: Option<bool>,
    types_fresh_prompt: bool,
    types_resume_prompt: bool,
    tools: Option<String>,
    verifies: bool,
    answers: bool,
}

struct FakeAgent {
    name: String,
    session_type: String,
    facts: AgentFacts,
    fake: Rc<FakeApp>,
}

impl FakeAgent {
    fn look_for(
        &self,
        path_of_settings: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<AgentInfo, Failure>> {
        let path = format!("/usr/bin/{}", self.name);
        let asked = std::iter::once(self.name.as_str()).chain(path_of_settings);
        let looking = self.fake.later("detect", asked.collect());
        Box::pin(async {
            looking.await?;
            Ok(AgentInfo {
                found: true,
                path: Some(path),
                ..AgentInfo::default()
            })
        })
    }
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

    fn submission_verifier(&self, _: SubmissionContextType) -> Option<SubmissionVerifier> {
        let verifier: SubmissionVerifier = Rc::new(|_| Box::pin(async { Ok(true) }));
        self.facts.verifies.then_some(verifier)
    }

    fn locate_session_history_file<'a>(
        &'a self,
        agent_session_id: &'a str,
        cwd: &'a str,
        place: Option<&'a CliPlace>,
        reported_path: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        let place = place.map(|place| if place.is_ssh() { "ssh" } else { "wsl" });
        let question = json!([self.name, agent_session_id, cwd, place, reported_path]);
        let looking = self.fake.later("history", question);
        Box::pin(async {
            Ok(looking
                .await
                .map_err(|error| failed(&error))?
                .as_str()
                .map(str::to_owned))
        })
    }
}

struct NamedParser(String);

impl AgentParser for NamedParser {
    fn name(&self) -> Option<String> {
        Some(self.0.clone())
    }

    fn remove_hooks(&self, _: &str, _: &str) -> Result<(), Caught> {
        Ok(())
    }
}

impl LaunchAgent for FakeAgent {
    fn abandon_fresh_session(&self, _: &str, _: &kangentic_shared_types::ResolvedExecutionTarget) {}

    fn name(&self) -> &str {
        &self.name
    }

    fn display_name(&self) -> &str {
        &self.name
    }

    fn session_type(&self) -> &str {
        &self.session_type
    }

    fn parser(&self) -> Rc<dyn AgentParser> {
        Rc::new(NamedParser(self.name.clone()))
    }

    fn supports_caller_session_id(&self) -> bool {
        true
    }

    fn tells_if_first_prompt_may_be_typed(&self) -> bool {
        self.facts.input_box.is_some()
    }

    fn first_prompt_may_be_typed(&self, _: &SpawnCommandOptions) -> bool {
        self.facts.input_box == Some(true)
    }

    fn remote_cli_name(&self) -> Option<&str> {
        Some(&self.name)
    }

    fn detect<'a>(&'a self, path_of_settings: Option<&'a str>) -> Asked<'a, AgentInfo> {
        let looking = self.look_for(path_of_settings);
        Box::pin(async { looking.await.map_err(|error| failed(&error)) })
    }

    fn ensure_trust<'a>(&'a self, _: &'a str, _: Option<&'a CliTarget>) -> Asked<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn fresh_session_id<'a>(
        &'a self,
        _: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, FreshAgentSessionId> {
        let made = FreshAgentSessionId {
            agent_session_id: Some(self.fake.bench.new_id()),
            session_id_creation: SessionIdCreationOutcome::NotAsked,
        };
        Box::pin(ready(made))
    }

    fn build_command(&self, options: &SpawnCommandOptions) -> Result<String, Caught> {
        let kind = if options.resume { "resume" } else { "new" };
        let mut question = vec![
            json!(self.name),
            json!(kind),
            json!(options.session_id),
            json!(options.prompt),
            json!(options.model),
            json!(options.effort),
            json!(options.permission_mode),
        ];
        if let Some(url) = &options.mcp_server_url {
            question.extend([json!(url), json!(options.mcp_server_token)]);
            if options.mcp_server_enabled != Some(true) {
                question.push(json!(options.mcp_server_enabled));
            }
        }
        let question = Value::Array(question);
        let built = self.fake.ask("build", question);
        built.map_err(|error| failed(&error))?;
        Ok(format!("{} run", self.name))
    }
}

impl ServiceAgent for FakeAgent {
    fn has_tools_on_first_turn(&self) -> bool {
        self.facts.tools.as_deref() == Some("at once")
    }

    fn background_session_of<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, Option<String>>> {
        None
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
}

impl AnswerAgent for FakeAgent {
    fn name(&self) -> &str {
        &self.name
    }

    fn display_name(&self) -> &str {
        &self.name
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        None
    }

    fn can_answer(&self) -> bool {
        self.facts.answers
    }

    fn can_summarize(&self) -> bool {
        false
    }

    fn can_discover_capabilities(&self) -> bool {
        false
    }

    fn has_folder_accounts(&self) -> bool {
        false
    }

    fn detect<'a>(
        &'a self,
        path_of_settings: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<AgentInfo, Failure>> {
        self.look_for(path_of_settings)
    }

    fn discover_capabilities<'a>(
        &'a self,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<AgentCapabilities>, Failure>> {
        unreachable!()
    }

    fn answer(&self, _: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>> {
        let answering = self.fake.later("answer", json!([self.name]));
        Box::pin(async { Ok(answering.await?.as_str().unwrap_or("null").to_owned()) })
    }

    fn summarize(&self, _: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>> {
        unreachable!()
    }
}

/// Gives up as soon as the signal says so, which answers `None`.
fn unless_stopped(
    work: LocalBoxFuture<'static, Result<Value, Failure>>,
    signal: Option<AbortSignal>,
) -> LocalBoxFuture<'static, Option<Result<Value, Failure>>> {
    Box::pin(async move {
        let Some(signal) = signal else {
            return Some(work.await);
        };
        if signal.is_aborted() {
            return None;
        }
        match select(work, signal.aborted()).await {
            Either::Left((answer, _)) => Some(answer),
            Either::Right(_) => None,
        }
    })
}

/// Everything around a start that `FakeApp` answers in another way for other tests.
pub(super) struct Outside {
    pub(super) fake: Rc<FakeApp>,
    live: RefCell<IndexMap<String, Session>>,
    /// Sessions that started ahead of their task.
    hidden: RefCell<HashSet<String>>,
    /// Who hears of each message that was sent.
    sent: RefCell<Vec<(String, OnMessageOutcome)>>,
    resumes: RefCell<Vec<AbortController>>,
}

impl Outside {
    pub(super) fn new(fake: &Rc<FakeApp>) -> Rc<Self> {
        let sessions: Vec<Session> = fake.quiet("sessions", "").unwrap_or_default();
        let sessions = sessions
            .into_iter()
            .map(|session| (session.id.clone(), session));
        Rc::new(Self {
            fake: fake.clone(),
            live: RefCell::new(sessions.collect()),
            hidden: RefCell::default(),
            sent: RefCell::default(),
            resumes: RefCell::default(),
        })
    }

    fn session(&self, session_id: &str) -> Option<Session> {
        self.live.borrow().get(session_id).cloned()
    }

    /// Changes the status of a session, and gives the session.
    pub(super) fn change(&self, session_id: &str, status: SessionStatus) -> Session {
        let mut live = self.live.borrow_mut();
        let session = live.get_mut(session_id).unwrap();
        session.status = status;
        session.clone()
    }

    pub(super) fn end(&self, session_id: &str) {
        self.live.borrow_mut().shift_remove(session_id);
    }

    pub(super) fn sent(&self, index: usize) -> (String, OnMessageOutcome) {
        self.sent.borrow()[index].clone()
    }

    pub(super) fn abort_resume(&self) {
        self.resumes.borrow().last().unwrap().abort();
    }

    fn agent(&self, name: &str) -> Option<Rc<FakeAgent>> {
        let mut agents = self.agents().into_iter();
        agents.find(|agent| agent.name == name)
    }

    fn agents(&self) -> Vec<Rc<FakeAgent>> {
        let listed: Option<IndexMap<String, AgentFacts>> = self.fake.quiet("agents", "");
        let both = || ["claude", "codex"].map(|name| (name.to_owned(), AgentFacts::default()));
        let listed = listed.unwrap_or_else(|| both().into_iter().collect());
        let agents = listed.into_iter().map(|(name, facts)| {
            Rc::new(FakeAgent {
                session_type: format!("{name}_agent"),
                name,
                facts,
                fake: self.fake.clone(),
            })
        });
        agents.collect()
    }

    /// Anything but `false` is a yes.
    fn reaches(
        &self,
        name: &str,
        session_id: &str,
        timeout: Value,
        signal: Option<&AbortSignal>,
    ) -> LocalBoxFuture<'static, bool> {
        let reaching = self.fake.later(name, json!([session_id, timeout]));
        let reaching = unless_stopped(reaching, signal.cloned());
        Box::pin(async {
            reaching
                .await
                .is_some_and(|answer| answer.unwrap() != json!(false))
        })
    }
}

impl Agents for Outside {
    fn get(&self, name: &str) -> Option<Rc<dyn ServiceAgent>> {
        self.agent(name).map(|agent| agent as _)
    }

    fn names(&self) -> Vec<String> {
        self.agents()
            .iter()
            .map(|agent| agent.name.clone())
            .collect()
    }
}

impl AnswerAgents for Outside {
    fn list(&self) -> Vec<Rc<dyn AnswerAgent>> {
        self.agents().into_iter().map(|agent| agent as _).collect()
    }
}

impl BackgroundAccounts for Outside {
    fn for_run<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Option<BackgroundRunAccount>> {
        Box::pin(ready(None))
    }

    fn check_plan_after_failed_run(&self, _: &str) {
        unreachable!()
    }
}

impl AnswerFolders for Outside {
    fn home(&self) -> LocalBoxFuture<'_, Result<String, Failure>> {
        Box::pin(ready(Ok("/tmp/kangentic-ask-home".to_owned())))
    }

    fn with_run_folder(&self, work: InRunFolder) -> LocalBoxFuture<'_, Result<String, Failure>> {
        work("/tmp/kangentic-answer-1".to_owned())
    }
}

impl Settings for Outside {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        let mut config = json!(AppConfig::default());
        let changes: Option<IndexMap<String, Map<String, Value>>> = self.fake.quiet("config", "");
        for (section, values) in changes.unwrap_or_default() {
            if !config[&section].is_object() {
                config[&section] = json!({});
            }
            config[&section].as_object_mut().unwrap().extend(values);
        }
        Rc::new(serde_json::from_value(config).unwrap())
    }

    fn global(&self) -> Rc<AppConfig> {
        self.effective("")
    }

    fn default_base_branch(&self, _: &str) -> String {
        let of_the_board: Option<String> = self.fake.quiet("board-branch", "");
        of_the_board.unwrap_or_else(|| "trunk".to_owned())
    }
}

impl OpenBoard for Outside {
    fn default_base_branch(&self) -> Option<String> {
        self.fake.quiet("board-branch", "")
    }
}

impl Sessions for Outside {
    fn list(&self) -> Vec<Session> {
        self.live.borrow().values().cloned().collect()
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        self.session(session_id)
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        Some("claude".to_owned())
    }

    fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
        unreachable!()
    }

    fn home_account_id(&self, _: &str) -> Option<String> {
        unreachable!()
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

    fn end_shell_pane(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl AgentSessions for Outside {
    fn get(&self, session_id: &str) -> Option<Session> {
        self.session(session_id)
    }

    fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
        let sessions = Sessions::list(self).into_iter();
        let is_live = |session: &Session| {
            let is_live = matches!(
                session.status,
                SessionStatus::Running | SessionStatus::Queued
            );
            is_live && !self.hidden.borrow().contains(&session.id)
        };
        sessions
            .filter(is_live)
            .find(|session| session.task_id == task_id)
    }

    fn is_writable(&self, session_id: &str) -> bool {
        let session = self.session(session_id);
        session.is_some_and(|session| session.status == SessionStatus::Running)
    }

    fn is_agent_starting(&self, _: &str) -> bool {
        self.fake.quiet("starting", "").unwrap_or_default()
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        Some("claude".to_owned())
    }

    fn command_folder(&self, _: &str) -> Option<String> {
        Some("/p".to_owned())
    }

    fn queues_paste_mid_turn(&self, _: &str) -> bool {
        self.fake.quiet("queues-mid-turn", "").unwrap_or_default()
    }

    fn is_in_bracketed_paste_mode(&self, _: &str) -> bool {
        self.fake.quiet("bracketed", "").unwrap_or(true)
    }

    fn agent_launched(
        &self,
        session_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool> {
        self.reaches("launched", session_id, whole(timeout_ms), Some(signal))
    }

    fn agent_ready(&self, session_id: &str) -> LocalBoxFuture<'static, bool> {
        self.reaches("ready", session_id, Value::Null, None)
    }

    fn input_ready(
        &self,
        session_id: &str,
        timeout_ms: f64,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool> {
        self.reaches("input", session_id, whole(timeout_ms), Some(signal))
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        Box::pin(ready(Ok(self.fake.quiet("draft", ""))))
    }

    fn current_turn_anchor(&self, _: &str) -> Option<TranscriptAnchor> {
        None
    }
}

impl SessionTurns for Outside {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.session(session_id).map(|_| ActivityState::Idle)
    }

    fn is_turn_held_by_background_work(&self, _: &str) -> bool {
        false
    }
}

impl TurnWaits for Outside {
    fn completion(
        &self,
        session_id: &str,
        wait: TurnWait,
    ) -> LocalBoxFuture<'static, TurnCompletion> {
        let ending = self.fake.later("turn", json!([session_id]));
        let ending = unless_stopped(ending, Some(wait.signal));
        Box::pin(async {
            let Some(ended) = ending.await else {
                return TurnCompletion::Aborted;
            };
            match ended.unwrap().as_str() {
                None | Some("completed") => TurnCompletion::Completed,
                Some("timeout") => TurnCompletion::Timeout,
                Some("exited") => TurnCompletion::Exited,
                Some(other) => panic!("no turn ends {other}"),
            }
        })
    }

    fn paint_give_up_ms(&self) -> f64 {
        120_000.0
    }
}

impl KeyScheduler for Outside {
    fn schedule(&self, _: AgentMessage, _: OnReport) {
        unreachable!()
    }

    fn deliver(
        &self,
        message: AgentMessage,
        signal: &AbortSignal,
        abort_reason: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let question = json!([
            message.task_id,
            message.session_id,
            message.message,
            message.mode,
            message.verifier.is_some()
        ]);
        let typing = unless_stopped(self.fake.later("type", question), Some(signal.clone()));
        let abort_reason = abort_reason.to_owned();
        Box::pin(async move {
            let stopped = || Failure::from(RefusalError::new(abort_reason));
            typing.await.ok_or_else(stopped)?.map(drop)
        })
    }

    fn has_pending(&self, _: &str) -> bool {
        false
    }

    fn idle(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, KeysIdle> {
        Box::pin(ready(KeysIdle::Idle))
    }
}

impl TerminalPaste for Outside {
    fn submit(
        &self,
        session_id: &str,
        content: &str,
        options: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let question = json!([
            session_id,
            content,
            options.source,
            options.bracketed,
            options.without_second_enter
        ]);
        let pasting = self.fake.later("paste", question);
        Box::pin(async {
            pasting.await?;
            if let Some(entered) = options.on_entered {
                entered();
            }
            Ok(())
        })
    }
}

/// No paste here fails with an error of the terminal's own.
impl PasteErrors for Outside {
    fn user_facing_detail(&self, _: &(dyn Error + 'static)) -> Option<String> {
        None
    }

    fn wrote_nothing(&self, _: &(dyn Error + 'static)) -> bool {
        false
    }

    fn reached_permission_prompt(&self, _: &(dyn Error + 'static)) -> bool {
        false
    }

    fn sender_message(&self, _: &(dyn Error + 'static)) -> Option<String> {
        None
    }
}

/// `isSlashCommand`, which another crate ports.
pub(super) fn is_slash_command(message: &str) -> bool {
    let name = message.trim_start().strip_prefix('/').unwrap_or_default();
    let is_in_name = |letter: char| letter.is_ascii_alphanumeric() || "_:.-".contains(letter);
    let after = name.trim_start_matches(is_in_name);
    name.starts_with(|letter: char| letter.is_ascii_alphabetic())
        && !after.starts_with(|letter: char| !letter.is_whitespace())
}

impl MessageRules for Outside {
    fn is_slash_command(&self, message: &str) -> bool {
        is_slash_command(message)
    }

    fn longest_message(&self) -> usize {
        kangentic_agent_commands::MOVE_MESSAGE_MAX_CHARS
    }

    fn agent_can_run(&self, _: &Task, _: Option<SwimlaneRole>) -> bool {
        unreachable!()
    }

    fn can_resume(&self, _: Option<&SessionRecord>) -> bool {
        unreachable!()
    }
}

impl SessionEnds for Outside {
    fn kill(&self, session_id: &str) -> Result<(), Caught> {
        SessionEnds::kill(&*self.fake, session_id)?;
        self.end(session_id);
        Ok(())
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.fake.await_exit(session_id)
    }

    fn remove(&self, session_id: &str) -> Result<(), Caught> {
        SessionEnds::remove(&*self.fake, session_id)
    }
}

impl StartSessions for Outside {
    fn shell(&self) -> LocalBoxFuture<'_, Result<String, Caught>> {
        Box::pin(ready(Ok("bash".to_owned())))
    }

    fn spawn(&self, start: AgentStart) -> LocalBoxFuture<'_, Result<SessionStatus, Caught>> {
        let input = start.request.input;
        let (id, task_id) = (input.id.unwrap(), input.task_id);
        let starting = self.fake.later("spawn", json!([id, task_id]));
        Box::pin(async move {
            starting.await.map_err(|error| failed(&error))?;
            let status: Option<SessionStatus> = self.fake.quiet("spawns", "");
            let status = status.unwrap_or(SessionStatus::Running);
            let session = json!({
                "id": id, "taskId": task_id, "projectId": "p", "pid": 1, "status": status, "shell": "bash",
                "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
                "accountId": null,
            });
            if input.hidden_until_adopted == Some(true) {
                self.hidden.borrow_mut().insert(id.clone());
            }
            let session = serde_json::from_value(session).unwrap();
            self.live.borrow_mut().insert(id, session);
            Ok(status)
        })
    }

    fn mark_idle(&self, _: &str) {}

    fn reported_transcript_path(&self, _: &str) -> Option<String> {
        None
    }

    fn reannounce_open_turn(&self, _: &str) {}

    fn is_hidden_until_adopted(&self, session_id: &str) -> bool {
        self.hidden.borrow().contains(session_id)
    }

    fn await_alt_screen<'a>(
        &'a self,
        _: &'a str,
        _: Duration,
        _: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(ready(self.fake.quiet("at-input", "").unwrap_or(true)))
    }

    fn adopt(&self, session_id: &str) -> bool {
        self.fake.tell::<()>("adopt", json!([session_id]));
        self.hidden.borrow_mut().remove(session_id)
    }

    fn agent_session_id(&self, session_id: &str) -> Option<String> {
        self.session(session_id)?.agent_session_id
    }

    fn has_free_agent_slot(&self) -> bool {
        true
    }

    fn has_session_for_task(&self, _: &str) -> bool {
        false
    }

    fn column_blocks(&self, _: &str, _: &str) -> bool {
        false
    }
}

/// There are no logins but the agents' own.
impl StartAccounts for Outside {
    fn resolve<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a str>,
        _: Option<Option<&'a str>>,
        _: Option<ResumedConversation<'a>>,
    ) -> LocalBoxFuture<'a, Option<ResolvedAccount>> {
        Box::pin(ready(None))
    }

    fn conversation_account(
        &self,
        _: &[SessionRecord],
        _: Option<&str>,
        _: bool,
    ) -> Option<Option<String>> {
        None
    }

    fn resume_match(
        &self,
        _: Option<Option<&str>>,
        _: Option<&ResolvedAccount>,
    ) -> ResumeAccountMatch {
        ResumeAccountMatch::None
    }

    fn session_env(
        &self,
        agent_env: Option<Environment>,
        _: Option<&ResolvedAccount>,
    ) -> Option<Environment> {
        agent_env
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

/// Every project is on this computer.
impl StartHosts for Outside {
    fn find_cli<'a>(
        &'a self,
        _: Option<&'a str>,
        _: &'a str,
        agent: &'a dyn LaunchAgent,
        cli_path_override: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<StartCli>, Caught>> {
        Box::pin(async move {
            let info = agent.detect(cli_path_override).await?;
            Ok(info.path.map(|cli_path| StartCli {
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
        _: &'a str,
        _: &'a dyn LaunchAgent,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        Box::pin(ready(Ok(false)))
    }

    fn attachments_on_host<'a>(
        &'a self,
        _: Option<&'a str>,
        _: &'a [String],
        attachments_text: Option<String>,
        _: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, Result<Option<String>, Caught>> {
        Box::pin(ready(Ok(attachments_text)))
    }

    fn pull_files<'a>(
        &'a self,
        _: Option<&'a RemoteFileDeclaration>,
        _: &'a str,
        _: Option<&'a CliPlace>,
    ) -> LocalBoxFuture<'a, Result<Option<Rc<dyn PulledFiles>>, Caught>> {
        Box::pin(ready(Ok(None)))
    }

    fn script_runner(
        &self,
        project_path: Option<&str>,
        local_folder: &str,
    ) -> Result<Option<HostScriptRunner>, Caught> {
        if self.fake.quiet::<bool>("script-host", "") != Some(true) {
            return Ok(None);
        }
        // A project on a host that cannot be reached.
        let hosts = ProjectHosts {
            platform: Platform::Linux,
            remote_of_project: Arc::new(|_: &str| {
                Ok(Some(ProjectRemote {
                    host_id: "h".to_owned(),
                    path: "/srv/repo".to_owned(),
                }))
            }),
            access: Arc::new(|_| None),
        };
        Ok(host_script_runner(&hosts, project_path, local_folder).unwrap())
    }
}

impl TaskVarsHost for Outside {
    fn remote_paths(&self, _: &str) -> Option<Box<dyn RemoteAgentPaths + '_>> {
        None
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

impl PromptVarsHost for Outside {
    fn project(&self, _: &str) -> Result<Option<PromptProject>, VarsFailure> {
        Ok(Some(PromptProject {
            name: "Project".to_owned(),
            path: "/p".to_owned(),
        }))
    }

    fn default_base_branch(&self, _: Option<&str>) -> String {
        Settings::default_base_branch(self, "")
    }

    fn attachment_paths(&self, _: &str, _: &str) -> Result<Vec<String>, VarsFailure> {
        Ok(Vec::new())
    }

    fn dev_port(&self, _: &str) -> Option<u16> {
        None
    }

    fn workflow_facts(&self, _: &Task, _: &str) -> Option<WorkflowXmlInput> {
        None
    }

    fn design_guide(&self, _: Option<&str>) -> Option<String> {
        None
    }
}

/// It tells at once that the keys arrived.
impl KeystrokeScheduler for Outside {
    fn schedule(
        &self,
        task_id: &str,
        session_id: &str,
        command: InjectionCommand,
        options: ScheduleKeystrokesOptions,
    ) {
        let InjectionCommand { text, verify, .. } = command;
        let verify = match verify {
            InjectionVerifyMode::Submitted => "submitted",
            _ => "another",
        };
        let (mode, has_verifier) = (options.mode.unwrap(), options.verifier.is_some());
        let question = json!([
            task_id,
            session_id,
            [[text, verify]],
            mode,
            has_verifier,
            options.freshly_spawned
        ]);
        self.fake.tell::<()>("schedule", question);
        options.on_outcome.unwrap()(InjectionReport {
            task_id: task_id.to_owned(),
            session_id: session_id.to_owned(),
            commands: vec![text],
            outcome: ReportOutcome::Confirmed,
            unconfirmed_commands: Vec::new(),
            discarded_draft: None,
            interrupted_turn: false,
            escalated: false,
            reason: None,
            text_reached_agent: true,
            reached_permission_prompt: false,
        });
    }
}

impl BackgroundMessages for Outside {
    fn send(&self, message: AgentMessage, on_outcome: OnMessageOutcome) {
        let mut sent = self.sent.borrow_mut();
        let question = json!([
            sent.len(),
            message.task_id,
            message.session_id,
            message.message,
            message.mode,
            message.verifier.is_some(),
            message.freshly_spawned
        ]);
        self.fake.tell::<()>("message", question);
        sent.push((message.session_id, on_outcome));
    }
}

impl FinalReplies for Outside {
    fn read(
        &self,
        turn: TurnOfSession,
        timeout_ms: f64,
    ) -> LocalBoxFuture<'static, Option<String>> {
        let question = json!([turn.session_id, turn.agent_session_id, whole(timeout_ms)]);
        let reading = self.fake.later("final-reply", question);
        Box::pin(async { reading.await.unwrap().as_str().map(str::to_owned) })
    }
}

impl CommitReads for Outside {
    fn since(
        &self,
        folder: &str,
        from_sha: &str,
        limit: u32,
    ) -> LocalBoxFuture<'static, Option<CommitsSince>> {
        let reading = self.fake.later("commits", json!([folder, from_sha, limit]));
        Box::pin(async {
            let read = reading.await.unwrap();
            let text = |value: &Value| value.as_str().unwrap().to_owned();
            let commits = read["commits"].as_array()?.iter();
            Some(CommitsSince {
                head: text(&read["head"]),
                commits: commits
                    .map(|commit| CommitSubject {
                        sha: text(&commit["sha"]),
                        subject: text(&commit["subject"]),
                    })
                    .collect(),
                omitted: read["omitted"].as_u64().unwrap(),
            })
        })
    }
}

impl AutomationNotices for Outside {
    fn show_desktop(&self, input: &NotificationInput) -> Result<(), Failure> {
        self.fake.ask("notify", json!([input])).map(drop)
    }

    /// The recording has one notice for both.
    fn notify_phones(&self, _: &NotificationInput) -> Result<(), Failure> {
        Ok(())
    }
}

/// Written down when it is let go of.
struct Released(Rc<Bench>, String);

impl Drop for Released {
    fn drop(&mut self) {
        self.0.log(json!(["resume-ends", self.1]));
    }
}

impl ResumeControllers for Outside {
    fn register(&self, task_id: &str, controller: &AbortController) -> Box<dyn Any> {
        self.fake.bench.log(json!(["resume-begins", task_id]));
        self.resumes.borrow_mut().push(controller.clone());
        Box::new(Released(self.fake.bench.clone(), task_id.to_owned()))
    }
}

impl TextObserver for Outside {
    fn given(&self, project_id: &str, session_id: &str, text: &str) {
        self.fake
            .tell::<()>("typed", json!([project_id, session_id, text]));
    }

    fn not_delivered(&self, _: &str, _: &str, _: &str) {}
}

/// `moveTaskFromRow`: the name of the column the task got to.
pub(super) fn move_task(
    fake: &FakeApp,
    moved: &MoveFromRow,
) -> LocalBoxFuture<'static, Result<String, Failure>> {
    let request = &moved.request;
    let question = json!([
        moved.project_id,
        moved.project_path,
        moved.task.id,
        moved.from_column.id,
        {
            "column": request.column, "message": request.message, "reason": request.reason,
            "runId": request.run_id,
        },
        moved.from_turn_end_group
    ]);
    let moving = fake.later("move", question);
    Box::pin(async { Ok(moving.await?.as_str().unwrap_or("Tests").to_owned()) })
}

/// The retrieval worker, which answers at once.
pub(super) struct FakeWorker;

impl RetrievalCalls for FakeWorker {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        _: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        let answer = running().ask("worker", json!([method, params]));
        Box::pin(ready(Ok(answer.unwrap())))
    }

    fn notify_running(&self, _: &'static str, _: Value) {
        unreachable!()
    }

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

/// Git, for a start and for the recap of a conversation that is gone.
#[derive(Clone, Copy)]
pub(super) struct FakeGit;

impl GitRuns for FakeGit {
    type Failure = &'static str;

    fn run(
        &self,
        _: &str,
        args: &[&str],
    ) -> impl Future<Output = Result<String, &'static str>> + Send {
        let answer: Option<String> = running().quiet("recap-git", &args.join(" "));
        ready(answer.ok_or("It is no checkout"))
    }
}

impl StartGit for FakeGit {
    fn head<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, Option<String>> {
        let reading = running().later("head", json!([folder]));
        Box::pin(async { reading.await.unwrap().as_str().map(str::to_owned) })
    }
}

pub(super) struct FakeUsage;

impl UsageEvents for FakeUsage {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        running().tell("track", json!([name, props.unwrap_or_default()]))
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

pub(super) struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, error: &Caught, _: ReportDetails) -> bool {
        panic!("{error}")
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

pub(super) struct NoWebhooks;

impl Webhooks for NoWebhooks {
    fn send(&self, _: WebhookRequest) -> LocalBoxFuture<'static, Result<WebhookResponse, Failure>> {
        unreachable!()
    }
}

/// Nothing here may start a program.
pub(super) struct NoPrograms;

impl Processes for NoPrograms {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

pub(super) struct NoTags;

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
