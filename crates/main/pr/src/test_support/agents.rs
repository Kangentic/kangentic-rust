//! The agents of a [`BoardWorld`]: the real delivery and drafts, on the thread of the test, with terminals and an
//! Automation agent that only note what they are told.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::clock::Clock as _;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::{
    AgentRun, AnswerAgent, AnswerAgents, AnswerFolders, BackgroundAccounts, BackgroundRunAccount,
    CallRecords, ErrorFacts, Failure, FixedTags, InRunFolder, PasteErrors, Reports,
};
use kangentic_automations::held_messages::{HeldMessages, HeldParts};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, KeyScheduler, KeysIdle, MessageRules, OnReport, PasteOptions,
    PromptVariables, TerminalPaste, TurnCompletion, TurnWait, TurnWaits,
};
use kangentic_automations::turn_end::{
    AbandonedTurns, AgentMessages, MessageParts, RecapTurns, TurnEndPasses,
};
use kangentic_automations::{AbortSignal, AutomationAgent, BackgroundCalls};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{BackgroundCallRepository, RecordBackgroundCallInput};
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_types::{
    AgentCallUsage, AgentCapabilities, AnswerCapabilities, Number, Session, SessionRecord,
    SwimlaneRole, Task,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::Background;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::Connection;
use serde_json::json;
use thiserror::Error;

use super::board::BoardWorld;
use crate::agent_delivery::AgentDelivery;
use crate::git_actions::action_target::{GitActionSessions, GitActions};
use crate::git_actions::draft_text::DraftWriter;

/// The world as the thread of the agents sees it.
#[derive(Clone)]
struct Agents(Arc<BoardWorld>);

/// What a paste fails with when it runs out of time.
#[derive(Debug, Error)]
#[error("too late")]
struct PasteTimedOut;

/// What a paste fails with when it stops before the first byte.
#[derive(Debug, Error)]
#[error("too early")]
struct PasteUnwritten;

/// How long a terminal is quiet before the turn of its idle agent counts as over.
const QUIET: Duration = Duration::from_millis(1_500);

impl AgentSessions for Agents {
    fn get(&self, session_id: &str) -> Option<Session> {
        let mut sessions = self.0.list().into_iter();
        sessions.find(|session| session.id == session_id)
    }

    fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
        AgentSessions::get(self, &self.0.live_session_of_task(task_id)?)
    }

    fn is_writable(&self, session_id: &str) -> bool {
        self.0.session(session_id)["writable"] != false
    }

    fn is_agent_starting(&self, session_id: &str) -> bool {
        self.0.session(session_id)["starting"] == true
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.0.session(session_id)["agent"]
            .as_str()
            .map(str::to_owned)
    }

    fn command_folder(&self, _session_id: &str) -> Option<String> {
        panic!("nothing here asks for a folder")
    }

    fn queues_paste_mid_turn(&self, _session_id: &str) -> bool {
        false
    }

    fn is_in_bracketed_paste_mode(&self, _session_id: &str) -> bool {
        panic!("nothing here asks for the mode")
    }

    fn agent_launched(
        &self,
        session_id: &str,
        _: f64,
        _: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool> {
        match self.0.session(session_id)["launches"].as_bool() {
            Some(has_launched) => Box::pin(async move { has_launched }),
            None => Box::pin(std::future::pending()),
        }
    }

    fn agent_ready(&self, _session_id: &str) -> LocalBoxFuture<'static, bool> {
        panic!("no agent gets this far")
    }

    fn input_ready(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        Box::pin(async { true })
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        panic!("no agent gets this far")
    }

    fn current_turn_anchor(&self, _session_id: &str) -> Option<TranscriptAnchor> {
        panic!("nothing here reads a turn")
    }
}

impl TurnWaits for Agents {
    fn completion(&self, session_id: &str, _: TurnWait) -> LocalBoxFuture<'static, TurnCompletion> {
        assert_eq!(self.0.session(session_id)["activity"], "idle");
        Box::pin(async {
            tokio::time::sleep(QUIET).await;
            TurnCompletion::Completed
        })
    }

    fn paint_give_up_ms(&self) -> f64 {
        60_000.0
    }
}

impl KeyScheduler for Agents {
    fn schedule(&self, _message: AgentMessage, _on_outcome: OnReport) {
        panic!("nothing here is typed")
    }

    fn deliver(
        &self,
        _: AgentMessage,
        _: &AbortSignal,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        panic!("nothing here is typed")
    }

    fn has_pending(&self, _task_id: &str) -> bool {
        false
    }

    fn idle(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, KeysIdle> {
        panic!("nothing here is typed")
    }
}

impl TerminalPaste for Agents {
    fn submit(
        &self,
        session_id: &str,
        content: &str,
        options: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let told = json!([
            options.source,
            options.bracketed,
            options.automated,
            options.clearance_timeout_ms.map(Number::new),
            options.verifier.is_some(),
        ]);
        self.0
            .note(format!("submit to {session_id} {told} {content}"));
        let outcome: Result<(), Failure> = match self.0.paste_fails.as_deref() {
            None => Ok(()),
            Some("timeout") => Err(PasteTimedOut.into()),
            Some("unwritten") => Err(PasteUnwritten.into()),
            Some(_) => Err(Caught::named("TypeError", "no terminal").into()),
        };
        Box::pin(async { outcome })
    }
}

impl PasteErrors for Agents {
    fn user_facing_detail(&self, _error: &(dyn std::error::Error + 'static)) -> Option<String> {
        None
    }

    fn wrote_nothing(&self, error: &(dyn std::error::Error + 'static)) -> bool {
        error.is::<PasteUnwritten>()
    }

    fn reached_permission_prompt(&self, _error: &(dyn std::error::Error + 'static)) -> bool {
        false
    }

    fn sender_message(&self, error: &(dyn std::error::Error + 'static)) -> Option<String> {
        let words = "Paste timed out - the agent may be busy. Try again.";
        error.is::<PasteTimedOut>().then(|| words.to_owned())
    }
}

impl MessageRules for Agents {
    fn is_slash_command(&self, _message: &str) -> bool {
        false
    }

    fn longest_message(&self) -> usize {
        20_000
    }

    fn agent_can_run(&self, _task: &Task, _role: Option<SwimlaneRole>) -> bool {
        panic!("nothing here starts an agent")
    }

    fn can_resume(&self, _record: Option<&SessionRecord>) -> bool {
        panic!("nothing here starts an agent")
    }
}

impl PromptVariables for Agents {
    fn for_task(&self, _project_id: &str, _task: &Task) -> Result<TemplateVars, Failure> {
        panic!("no message here is a template")
    }
}

impl Reports for Agents {
    fn report(
        &self,
        _source: &'static str,
        error: &(dyn std::error::Error + 'static),
        _tags: FixedTags<'_>,
        _detail_tags: FixedTags<'_>,
    ) {
        panic!("holding a message fails in no case here: {error}")
    }
}

impl ErrorFacts for Agents {
    fn caught(&self, error: &(dyn std::error::Error + 'static)) -> Caught {
        panic!("the terminal gives errors that say what they are: {error}")
    }
}

impl Background for Agents {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        tokio::task::spawn_local(work);
    }
}

impl Clock for Agents {
    fn now_ms(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a date fits")]
        let now = self.0.now_ms() as f64;
        now
    }

    fn elapsed(&self) -> Duration {
        Duration::from_millis(u64::try_from(self.0.now_ms()).unwrap())
    }
}

impl Agents {
    fn database(&self, project_id: &str) -> Option<Database> {
        let held = self.0.database(project_id)?.lock_arc();
        let (agents, project) = (self.clone(), project_id.to_owned());
        Some(Database::new(held, move || agents.get_database(&project)))
    }

    fn get_database(&self, project_id: &str) -> Result<Database, WorkflowError> {
        let closed = || WorkflowError::Refused("no database".to_owned());
        self.database(project_id).ok_or_else(closed)
    }
}

impl Databases for Agents {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        self.get_database(project_id)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.database(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        self.database(project_id)
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        read(&*self.get_database(project_id)?)
    }
}

impl CallRecords for Agents {
    fn record(&self, project_id: &str, call: &RecordBackgroundCallInput) -> Result<(), Failure> {
        let connection = self.get_database(project_id)?;
        Ok(BackgroundCallRepository::new(&connection).record(call)?)
    }
}

impl BackgroundAccounts for Agents {
    fn for_run<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Option<BackgroundRunAccount>> {
        let account = self.0.helper["account"] == true;
        let account = account.then(|| BackgroundRunAccount {
            id: "two".to_owned(),
            env: [("HELPER_HOME".to_owned(), "/two".to_owned().into())]
                .into_iter()
                .collect(),
        });
        Box::pin(async { account })
    }

    fn check_plan_after_failed_run(&self, account_id: &str) {
        self.0
            .note(format!("check the plan of {account_id} after a failed-run"));
    }
}

impl AnswerFolders for Agents {
    fn home(&self) -> LocalBoxFuture<'_, Result<String, Failure>> {
        let is_missing = self.0.helper["lacks"] == "home";
        Box::pin(async move {
            if is_missing {
                return Err("no room".into());
            }
            Ok("kangentic-ask-home".to_owned())
        })
    }

    fn with_run_folder(&self, work: InRunFolder) -> LocalBoxFuture<'_, Result<String, Failure>> {
        work("kangentic-answer-000001".to_owned())
    }
}

/// The Automation agent of the recording.
struct Helper {
    world: Arc<BoardWorld>,
    capabilities: AnswerCapabilities,
}

impl AnswerAgents for Agents {
    fn list(&self) -> Vec<Rc<dyn AnswerAgent>> {
        vec![Rc::new(Helper {
            world: Arc::clone(&self.0),
            capabilities: AnswerCapabilities {
                streaming: false,
                search: false,
                model: true,
                effort: true,
                default_effort: Some("low".to_owned()),
            },
        })]
    }
}

impl AnswerAgent for Helper {
    fn name(&self) -> &'static str {
        "helper"
    }

    fn display_name(&self) -> &'static str {
        "Helper"
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        Some(&self.capabilities)
    }

    fn can_answer(&self) -> bool {
        self.world.helper["lacks"] != "answers"
    }

    fn can_summarize(&self) -> bool {
        false
    }

    fn can_discover_capabilities(&self) -> bool {
        true
    }

    fn has_folder_accounts(&self) -> bool {
        true
    }

    fn detect<'a>(&'a self, _: Option<&'a str>) -> LocalBoxFuture<'a, Result<AgentInfo, Failure>> {
        let found = self.world.helper["lacks"] != "cli";
        let info = AgentInfo {
            found,
            path: found.then(|| "/bin/helper".to_owned()),
            ..AgentInfo::default()
        };
        Box::pin(async { Ok(info) })
    }

    fn discover_capabilities<'a>(
        &'a self,
        _cli_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<AgentCapabilities>, Failure>> {
        let capabilities = AgentCapabilities {
            effort_levels: Some(vec!["low".to_owned()]),
            ..AgentCapabilities::default()
        };
        Box::pin(async { Ok(Some(capabilities)) })
    }

    fn answer(&self, mut run: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>> {
        (run.on_usage)(AgentCallUsage {
            model: Some("small-1".to_owned()),
            input_tokens: Number::from(5),
            cache_creation_input_tokens: Number::from(0),
            cache_read_input_tokens: Number::from(0),
            output_tokens: Number::from(0),
            cost_usd: None,
        });
        let account = run.account_env.map(|env| {
            let env = env.into_iter();
            let shown = env.map(|(name, value)| (name, value.0.into()));
            serde_json::Value::Object(shown.collect())
        });
        let told = json!([
            run.cli_path,
            run.cwd,
            run.run_directory,
            run.model,
            run.effort,
            account
        ]);
        Box::pin(async move {
            let reply = self
                .world
                .answer(format!("helper {told} {}", run.prompt))
                .await;
            let reply = reply.map_err(|error| -> Failure { error.to_string().into() })?;
            Ok(reply["says"].as_str().unwrap().to_owned())
        })
    }

    fn summarize(&self, _run: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>> {
        panic!("nothing here names a task")
    }
}

/// `agentRegistry.get(name)?.getSubmissionVerifier?.('paste')`
fn paste_verifier_of(agent: &str) -> Option<CommandVerifier> {
    (agent == "helper")
        .then(|| -> CommandVerifier { Rc::new(|_, _, _| Box::pin(async { Ok(true) })) })
}

/// What sends messages to the agents of a board.
pub(crate) fn delivery_of(world: &Arc<BoardWorld>) -> AgentDelivery {
    let agents = Rc::new(Agents(Arc::clone(world)));
    let timers = Rc::new(Timers::new(agents.clone()));
    let messages = AgentMessages::new(MessageParts {
        sessions: agents.clone(),
        turns: agents.clone(),
        keys: agents.clone(),
        terminal: agents.clone(),
        paste_errors: agents.clone(),
        rules: agents.clone(),
        passes: TurnEndPasses::new(Rc::new(AbandonedTurns::default())),
        timers: Rc::clone(&timers),
        background: agents.clone(),
    });
    AgentDelivery {
        held: HeldMessages::new(HeldParts {
            databases: agents.clone(),
            stamps: Rc::new(SystemStamps),
            variables: agents.clone(),
            reports: agents.clone(),
            messages: Rc::clone(&messages),
            recaps: RecapTurns::new(timers),
        }),
        messages,
        sessions: agents.clone(),
        terminal: agents.clone(),
        paste_verifier_of: Rc::new(paste_verifier_of),
        paste_errors: agents.clone(),
        background: agents.clone(),
        error_facts: agents,
    }
}

/// What has drafts written on a board.
pub(crate) fn drafts_of(world: &Arc<BoardWorld>, actions: GitActions) -> DraftWriter {
    let agents = Rc::new(Agents(Arc::clone(world)));
    let timers = Rc::new(Timers::new(agents.clone()));
    let calls = BackgroundCalls::new(
        agents.clone(),
        agents.clone(),
        Rc::new(SystemStamps),
        timers,
    );
    let agent = AutomationAgent::new(
        agents.clone(),
        agents.clone(),
        agents.clone(),
        calls.clone(),
    );
    DraftWriter::new(actions, Rc::new(agent), agents, calls)
}
