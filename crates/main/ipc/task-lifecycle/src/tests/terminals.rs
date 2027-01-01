//! `fixtures/record/terminals.ts`

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::future::{LocalBoxFuture, try_join};
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, place_from_stored};
use kangentic_agent_launch::launch::FreshAgentSessionId;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_browser_sessions::registry::BrowserSurfaceKind;
use kangentic_db_repositories::{CommandTerminalHistoryRow, TerminalGrid};
use kangentic_i18n::Locale;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_shared_types::{
    CommandTerminalHistorySearchResult, ExitSequenceStep, ResolvedExecutionTarget, Session,
    SessionEvent, SessionStartReport, SessionUsage, StoredCliTarget,
};
use kangentic_transition_engine::agent::{
    Agent, Asked, BackgroundMove, ResumePromptDelivery, StatusFile,
};
use kangentic_transition_engine::transition_engine::{
    FreshConversation, LaunchAgent, SpawnCommandOptions,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::Connection;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::cases;
use super::world::{FakeApp, World};
use crate::app::{
    AgentSessionReport, Agents, BackgroundStop, BackgroundStopper, EventListener, Failure,
    Listening, ServiceAgent, SessionEvents, SessionListener, UsageListener,
};
use crate::command_terminals::command_terminal_background_session::{
    BackgroundStops, CommandTerminalConversation, EndedCommandTerminal, EndedCommandTerminals,
    held_by_live_session, settle_command_terminal_resume, stop_command_terminal_background_session,
};
use crate::command_terminals::command_terminal_browser::{
    CommandTerminalBrowserCleanup, CommandTerminalBrowserParts, TerminalBrowsers, TerminalStarts,
};
use crate::command_terminals::command_terminal_history::{
    CommandTerminalHistory, CommandTerminalHistoryParts, TerminalHistoryApp, first_prompt_line,
};
use crate::command_terminals::command_terminal_leftovers::{
    CommandTerminalLeftoverParts, CommandTerminalLeftoverReaper, CommandTerminalLeftovers,
    LaterReapOutcome, LeftoverApp, ReapAttempt, ReapReportHold, RespawnOutcome,
};
use kangentic_port_fixtures::Log;

/// Who listens to one event.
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
type Told<What> = dyn Fn(&str, &What);

#[derive(Default)]
pub(super) struct Events {
    removed: Rc<Listeners<Removed>>,
    changed: Rc<Listeners<Removed>>,
    conversations: Rc<Listeners<Opened>>,
    events: Rc<Listeners<Told<SessionEvent>>>,
    usage: Rc<Listeners<Told<SessionUsage>>>,
}

impl SessionEvents for Events {
    fn on_removed(&self, listener: SessionListener) -> Listening {
        self.removed.add(listener)
    }

    fn on_changed(&self, listener: SessionListener) -> Listening {
        self.changed.add(listener)
    }

    fn on_agent_session_id(&self, listener: Rc<dyn Fn(AgentSessionReport<'_>)>) -> Listening {
        self.conversations.add(listener)
    }

    fn on_event(&self, listener: EventListener) -> Listening {
        self.events.add(listener)
    }

    fn on_usage(&self, listener: UsageListener) -> Listening {
        self.usage.add(listener)
    }
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct AgentFacts {
    background: bool,
    stops: bool,
    resumes: bool,
    stated_permission_mode_wins_on_resume: bool,
    resume_keeps_session_model: bool,
    session_type: String,
    /// It reads which conversations its sessions start.
    starts: bool,
    /// The conversations it confirms a move to.
    moves: Option<Value>,
    /// It remembers worktrees, and forgets one that is gone.
    forgets: bool,
    /// It looks for folders that are gone.
    sweeps: bool,
    wsl: bool,
    exit_sequence: Option<Vec<ExitSequenceStep>>,
    remote_cli_name: Option<String>,
}

struct FakeAgent {
    name: String,
    facts: AgentFacts,
    fake: Rc<FakeApp>,
}

fn place_name(place: Option<&CliPlace>) -> Value {
    match place {
        None => Value::Null,
        Some(CliPlace::Wsl(place)) => json!(["wsl", place.distro]),
        Some(CliPlace::Ssh(_)) => json!(["ssh", null]),
    }
}

fn asked<'a, Answer: DeserializeOwned>(
    answer: LocalBoxFuture<'static, Result<Value, Failure>>,
) -> Asked<'a, Answer> {
    Box::pin(async {
        let answer = answer.await;
        let answer = answer.map_err(|error| Caught::named("Error", &error.to_string()))?;
        Ok(serde_json::from_value(answer).unwrap())
    })
}

impl StatusFile for FakeAgent {
    fn parse_status(&self, raw: &str) -> Option<SessionUsage> {
        serde_json::from_str(raw).ok()
    }

    fn reads_session_starts(&self) -> bool {
        true
    }

    fn parse_session_start(&self, hook_context: &str) -> Option<SessionStartReport> {
        serde_json::from_str(hook_context).ok()
    }

    fn confirms_background_move<'a>(
        &'a self,
        moved: BackgroundMove<'a>,
    ) -> Option<Asked<'a, bool>> {
        let moves = self.facts.moves.as_ref()?;
        Some(Box::pin(async move {
            let to = moved.to_agent_session_id;
            let target = json!(moved.cli_target)["kind"].clone();
            let event = json!([
                "confirm-move",
                moved.cwd,
                moved.from_agent_session_id,
                to,
                target
            ]);
            self.fake.bench.log(event);
            let failed = || Caught::named("Error", "The transcript cannot be read");
            Ok(moves.as_array().ok_or_else(failed)?.contains(&json!(to)))
        }))
    }
}

impl Agent for FakeAgent {
    fn types_fresh_prompt(&self) -> bool {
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

    fn status_file(&self) -> Option<&dyn StatusFile> {
        self.facts.starts.then_some(self as _)
    }

    fn resume_prompt_delivery(&self) -> ResumePromptDelivery {
        ResumePromptDelivery::CommandLine
    }

    fn stated_permission_mode_wins_on_resume(&self) -> bool {
        self.facts.stated_permission_mode_wins_on_resume
    }

    fn resume_keeps_session_model(&self) -> bool {
        self.facts.resume_keeps_session_model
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
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliPlace>,
        _: Option<&'a str>,
    ) -> Asked<'a, Option<String>> {
        unreachable!()
    }
}

struct NamedParser(String);

impl AgentParser for NamedParser {
    fn name(&self) -> Option<String> {
        Some(self.0.clone())
    }
}

impl LaunchAgent for FakeAgent {
    fn tells_if_first_prompt_may_be_typed(&self) -> bool {
        false
    }

    fn first_prompt_may_be_typed(&self, _: &SpawnCommandOptions) -> bool {
        false
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn display_name(&self) -> &str {
        &self.name
    }

    fn remote_cli_name(&self) -> Option<&str> {
        self.facts.remote_cli_name.as_deref()
    }

    fn exit_sequence(&self) -> Vec<ExitSequenceStep> {
        let own = self.facts.exit_sequence.clone();
        own.unwrap_or_else(|| vec![ExitSequenceStep::Keys("".to_owned())])
    }

    fn session_type(&self) -> &str {
        &self.facts.session_type
    }

    fn supports_wsl_cli(&self) -> bool {
        self.facts.wsl
    }

    fn parser(&self) -> Rc<dyn AgentParser> {
        Rc::new(NamedParser(self.name.clone()))
    }

    fn supports_caller_session_id(&self) -> bool {
        unreachable!()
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

    fn ensure_trust<'a>(&'a self, _: &'a str, _: Option<&'a CliTarget>) -> Asked<'a, ()> {
        unreachable!()
    }

    fn fresh_session_id<'a>(
        &'a self,
        _: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, FreshAgentSessionId> {
        unreachable!()
    }

    fn abandon_fresh_session(&self, _: &str, _: &ResolvedExecutionTarget) {
        unreachable!()
    }

    fn build_command(&self, _: &SpawnCommandOptions) -> Result<String, Caught> {
        unreachable!()
    }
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

    /// Stops one conversation, with the app's own login.
    fn background_stopper(&self) -> Option<BackgroundStopper> {
        let stopper: BackgroundStopper = Arc::new(|stop: BackgroundStop| {
            let is_held = stop.agent_session_id == "held" && stop.cli_path == "/bin/agent";
            let is_stopped = is_held && stop.env.is_none();
            Box::pin(async move { Ok(is_stopped) })
        });
        self.facts.stops.then_some(stopper)
    }

    fn on_worktree_removed<'a>(
        &'a self,
        worktree_path: &'a str,
        place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, ()>> {
        let name = place.map_or("forget-worktree", |_| "forget-in-place");
        let question = json!([self.name, worktree_path, place_name(place)]);
        self.facts
            .forgets
            .then(|| asked(self.fake.later(name, question)))
    }

    fn sweep_removed_folder_trust(&self) -> Option<Asked<'_, usize>> {
        let sweep = || asked(self.fake.later("sweep-trust", json!([self.name])));
        self.facts.sweeps.then(sweep)
    }

    fn has_tools_on_first_turn(&self) -> bool {
        false
    }
}

/// The app's agents. An agent asks the app itself, so it holds it.
pub(super) struct FakeAgents(pub(super) Rc<FakeApp>);

impl Agents for FakeAgents {
    fn get(&self, name: &str) -> Option<Rc<dyn ServiceAgent>> {
        let is_listed = || self.names().iter().any(|listed| listed == name);
        let facts = self.0.quiet("agents", name);
        let facts = facts.or_else(|| is_listed().then(AgentFacts::default))?;
        Some(Rc::new(FakeAgent {
            name: name.to_owned(),
            facts,
            fake: self.0.clone(),
        }))
    }

    fn names(&self) -> Vec<String> {
        self.0.quiet("agent-names", "").unwrap_or_default()
    }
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

impl FakeApp {
    pub(super) fn done(
        &self,
        name: &str,
        question: Value,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let asked = self.later(name, question);
        Box::pin(async { asked.await.map(drop) })
    }

    fn says(&self, name: &str, first: &str) -> bool {
        self.quiet(name, first).unwrap_or_default()
    }
}

impl TerminalStarts for FakeApp {
    fn will_restore(&self, session: &Session) -> bool {
        self.says("will-restore", &session.id)
    }

    fn is_slot_starting(&self, project_id: &str, slot: &str) -> bool {
        self.tell::<Option<bool>>("slot-starting", json!([project_id, slot]))
            .unwrap_or_default()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pane {
    session_id: String,
    kind: String,
}

impl TerminalBrowsers for FakeApp {
    fn end_shell_pane(
        &self,
        project_id: &str,
        slot: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.done("end-terminal-shell", json!([project_id, slot]))
    }

    fn surfaces(&self, owner_key: &str, project_id: &str) -> Vec<(String, BrowserSurfaceKind)> {
        let panes: Option<Vec<Pane>> = self.tell("panes", json!([owner_key, project_id]));
        let kind = |kind: &str| match kind {
            "pane" => BrowserSurfaceKind::Pane,
            _ => BrowserSurfaceKind::Lane,
        };
        let panes = panes.unwrap_or_default().into_iter();
        panes
            .map(|pane| (pane.session_id, kind(&pane.kind)))
            .collect()
    }

    fn mark_deliberate_close(&self, handles: &[String]) {
        self.tell("deliberate-close", json!([handles]))
    }

    fn destroy_lanes(&self, owner_key: &str) {
        self.tell("destroy-lanes", json!([owner_key]))
    }

    fn forget_agent_control(&self, project_id: &str, owner_key: &str) {
        self.now_answers("forgotten", json!(format!("{project_id} {owner_key}")));
    }

    fn forget_idle_close(&self, owner_key: &str) {
        self.tell("forget-idle-close", json!([owner_key]))
    }

    fn clear_reason(&self, owner_key: &str) {
        self.tell("clear-reason", json!([owner_key]))
    }

    fn release_pages(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let viewports = self.done("release-viewports", json!([session_id]));
        let throttles = self.done("release-throttles", json!([session_id]));
        Box::pin(async { try_join(viewports, throttles).await.map(drop) })
    }

    fn clear_address(&self, project_path: &str, owner_key: &str) -> Result<(), Failure> {
        self.ask("clear-address", json!([project_path, owner_key]))
            .map(drop)
    }

    fn clear_layout(&self, project_path: &str, slot: &str) -> Result<(), Failure> {
        self.ask("clear-layout", json!([project_path, slot]))
            .map(drop)
    }

    fn discard_draft(
        &self,
        project_path: &str,
        owner_key: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.done("discard-draft", json!([project_path, owner_key, true]))
    }
}

pub(super) struct FakeHold(pub(super) Rc<Bench>);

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

impl LeftoverApp for FakeApp {
    fn hold_reports(&self) -> Rc<dyn ReapReportHold> {
        Rc::new(FakeHold(self.bench.clone()))
    }

    fn hold_outcome_after_reap(
        &self,
        attempt: ReapAttempt,
        finished: bool,
    ) -> Option<LaterReapOutcome> {
        match (attempt, finished) {
            (ReapAttempt::First, true) => Some(LaterReapOutcome::NoneDue),
            (ReapAttempt::First, false) => None,
            (ReapAttempt::Later, true) => Some(LaterReapOutcome::Done),
            (ReapAttempt::Later, false) => Some(LaterReapOutcome::Failed),
        }
    }

    fn reap(
        &self,
        leftovers: &CommandTerminalLeftovers,
        _: Rc<dyn ReapReportHold>,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let CommandTerminalLeftovers {
            project_path,
            id,
            title,
            wsl_distros,
        } = leftovers;
        let reaping = self.later("reap", json!([project_path, id, title, wsl_distros]));
        Box::pin(async { Ok(reaping.await? != json!("failed")) })
    }

    fn tag_is_live(&self, session: &Session) -> bool {
        self.tell::<Option<bool>>("tag-live", json!([session.task_id]))
            .unwrap_or_default()
    }

    fn stop_background_session(
        &self,
        ended: EndedCommandTerminal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let ended = json!({
            "agentName": ended.agent_name, "agentSessionId": ended.agent_session_id, "cwd": ended.cwd,
            "cliTarget": ended.cli_target, "accountId": ended.account_id,
        });
        self.done("stop-ended", json!([ended]))
    }

    fn will_restore(&self, session: &Session) -> bool {
        self.says("will-restore", &session.id)
    }

    fn respawn_outcome(&self, session: &Session) -> RespawnOutcome {
        match self
            .tell::<String>("respawned", json!([session.task_id]))
            .as_str()
        {
            "starting" => RespawnOutcome::Starting,
            "back" => RespawnOutcome::Back,
            _ => RespawnOutcome::Gone,
        }
    }
}

impl TerminalHistoryApp for FakeApp {
    fn conversation_available(
        &self,
        row: &CommandTerminalHistoryRow,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let question = json!([
            row.agent_session_id,
            row.agent_name,
            row.cwd,
            row.cli_target
        ]);
        let looking = self.later("available", question);
        Box::pin(async { Ok(looking.await? == json!(true)) })
    }

    fn notify_changed(&self, project_id: &str) {
        self.tell("history-changed", json!([project_id]))
    }

    fn conversation_ended(&self, project_id: &str, agent_session_id: &str) {
        self.tell("conversation-ended", json!([project_id, agent_session_id]))
    }

    fn search_text(
        &self,
        project_id: &str,
        query: &str,
    ) -> LocalBoxFuture<'static, Result<CommandTerminalHistorySearchResult, Failure>> {
        let searching = self.later("search", json!([project_id, query]));
        Box::pin(async { Ok(serde_json::from_value(searching.await?)?) })
    }

    fn claim_restore(&self, project_id: &str) {
        self.tell("claim-restore", json!([project_id]))
    }

    fn remote_conversation_ids(&self, project_id: &str) -> Result<Vec<String>, Failure> {
        let held = self.look("remote-ids", project_id)?;
        Ok(serde_json::from_value::<Option<_>>(held)?.unwrap_or_default())
    }
}

struct Terminals {
    fake: Rc<FakeApp>,
    events: Rc<Events>,
    ended: EndedCommandTerminals,
    browser_parts: CommandTerminalBrowserParts,
    browser: RefCell<Option<Rc<CommandTerminalBrowserCleanup>>>,
    reaper: Rc<CommandTerminalLeftoverReaper>,
    history: Rc<CommandTerminalHistory>,
}

pub(super) fn history_of(
    fake: &Rc<FakeApp>,
    events: Rc<dyn SessionEvents>,
) -> Rc<CommandTerminalHistory> {
    CommandTerminalHistory::new(CommandTerminalHistoryParts {
        sessions: fake.clone(),
        events,
        databases: fake.clone(),
        stamps: fake.bench.clone(),
        app: fake.clone(),
        reports: fake.clone(),
        background: fake.bench.clone(),
        timers: fake.bench.timers.clone(),
        locale: Rc::new(|| Locale::En),
    })
}

fn app(bench: &Rc<Bench>, world: World) -> Terminals {
    let fake = FakeApp::new(bench, world);
    let events = Rc::new(Events::default());
    Terminals {
        ended: EndedCommandTerminals {
            agents: Rc::new(FakeAgents(fake.clone())),
            settings: fake.clone(),
            sessions: fake.clone(),
            accounts: fake.clone(),
        },
        browser_parts: CommandTerminalBrowserParts {
            sessions: fake.clone(),
            events: events.clone(),
            starts: fake.clone(),
            browsers: fake.clone(),
            window: fake.clone(),
            pop_outs: fake.clone(),
            repos: fake.repos(),
            app: fake.clone(),
            reports: fake.clone(),
            background: bench.clone(),
            timers: bench.timers.clone(),
        },
        browser: RefCell::default(),
        reaper: CommandTerminalLeftoverReaper::new(CommandTerminalLeftoverParts {
            sessions: fake.clone(),
            events: events.clone(),
            app: fake.clone(),
            background: bench.clone(),
            timers: bench.timers.clone(),
            locale: Rc::new(|| Locale::En),
        }),
        history: history_of(&fake, events.clone()),
        fake,
        events,
    }
}

/// `stop` and `settle`, whose CLI path the app answers.
fn of_conversation(app: &Terminals, method: &str, values: &Values<'_>) -> Answer {
    let (agent, agent_session_id) = (values.text(0), values.text(1));
    let place = values.get::<Option<StoredCliTarget>>(2);
    let account_id = values.get::<Option<String>>(3);
    let fake = app.fake.clone();
    let settles = method == "settle";
    Answer::later(async move {
        let agent = FakeAgents(fake.clone()).get(&agent).unwrap();
        let place = place.as_ref().and_then(place_from_stored);
        let conversation = CommandTerminalConversation {
            agent: &*agent,
            agent_session_id: &agent_session_id,
            cwd: "/p",
            place: place.as_ref(),
            resolve_cli_path: &|| {
                let finding = fake.later("cli-path", json!([]));
                Box::pin(async { Ok(serde_json::from_value(finding.await?)?) })
            },
            is_held_live: &|id| held_by_live_session(&*fake, id),
            account_id: account_id.as_deref(),
        };
        if settles {
            return Ok(json!(
                settle_command_terminal_resume(&*fake, &conversation).await
            ));
        }
        Ok(json!(
            stop_command_terminal_background_session(&*fake, &conversation).await
        ))
    })
}

fn stop_ended(app: &Terminals, values: &Values<'_>) -> Answer {
    let ended: Value = values.get(0);
    let text = |name: &str| ended[name].as_str().map(str::to_owned);
    let ended = EndedCommandTerminal {
        agent_name: text("agentName"),
        agent_session_id: text("agentSessionId"),
        cwd: text("cwd").unwrap(),
        cli_target: serde_json::from_value(ended["cliTarget"].clone()).unwrap(),
        account_id: text("accountId"),
    };
    let terminals = app.ended.clone();
    Answer::later(async move {
        terminals.stop_background_session(&ended).await;
        Ok(Value::Null)
    })
}

fn of_history(app: &Terminals, method: &str, values: &Values<'_>) -> Answer {
    let history = &app.history;
    let optional = |index: usize| values.get::<Option<String>>(index);
    match method {
        "start-history" => history.start(),
        "dispose-history" => history.dispose(),
        "grid" => {
            let grid = TerminalGrid {
                cols: values.get(1),
                rows: values.get(2),
            };
            history.record_grid(&values.text(0), grid);
        }
        "settings" => {
            let (model, effort) = (optional(1), optional(2));
            history.record_runtime_settings(&values.text(0), model.as_deref(), effort.as_deref());
        }
        "list-open" => {
            let rows = history.list_open(&values.text(0)).into_iter();
            return Answer::Now(Ok(rows.map(|row| json!(row.agent_session_id)).collect()));
        }
        "claim" => {
            let claimed = history.claim_resume(&values.text(0), &values.text(1));
            return Answer::Now(claimed.map(Value::from));
        }
        "settle-resume" => {
            history.settle_resume(&values.text(0), &values.text(1), optional(2).as_deref());
        }
        "list" => {
            let (history, project_id) = (history.clone(), values.text(0));
            return Answer::later(async move { Ok(json!(history.list(&project_id).await?)) });
        }
        "rename" => {
            let renamed = history.rename(&values.text(0), &values.text(1), optional(2).as_deref());
            return Answer::Now(renamed.map(Value::from));
        }
        "remove" => {
            let removed = history.remove(&values.text(0), &values.text(1));
            return Answer::Now(removed.map(Value::from));
        }
        "search" => {
            let searching = history.search_text(&values.text(0), &values.text(1));
            return Answer::later(async { Ok(json!(searching.await?)) });
        }
        "find" => {
            let row = history.find(&values.text(0), &values.text(1));
            return Answer::Now(Ok(json!(row.map(|row| row.agent_session_id))));
        }
        _ => panic!("no method {method}"),
    }
    Answer::Nothing
}

fn call(app: &Terminals, method: &str, values: &Values<'_>) -> Answer {
    let (fake, events) = (&app.fake, &app.events);
    let session = || values.get::<Option<Session>>(1);
    let browser = || app.browser.borrow().clone().unwrap();
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "sql" => fake.execute(&values.text(0), &values.text(1)),
        "close" => fake.close(&values.text(0)),
        "rows" => {
            let query = "SELECT * FROM command_terminal_history ORDER BY agent_session_id";
            return Answer::Now(Ok(fake.rows("p", query)));
        }
        "removed" => {
            let (id, session) = (values.text(0), session());
            events
                .removed
                .each(|listener| listener(&id, session.as_ref()));
        }
        "changed" => {
            let (id, session) = (values.text(0), session());
            events
                .changed
                .each(|listener| listener(&id, session.as_ref()));
        }
        "conversation" => {
            let (session_id, project_id, agent_session_id) =
                (values.text(0), values.text(1), values.text(2));
            events.conversations.each(|listener| {
                listener(AgentSessionReport {
                    session_id: &session_id,
                    task_id: &format!("task-of-{session_id}"),
                    project_id: &project_id,
                    agent_session_id: &agent_session_id,
                });
            });
        }
        "event" => {
            let (id, event) = (values.text(0), values.get::<SessionEvent>(1));
            events.events.each(|listener| listener(&id, &event));
        }
        "usage" => {
            let (id, usage) = (values.text(0), values.get::<SessionUsage>(1));
            events.usage.each(|listener| listener(&id, &usage));
        }
        "stop" | "settle" => return of_conversation(app, method, values),
        "stop-ended" => return stop_ended(app, values),
        "install-browser" => {
            let cleanup = CommandTerminalBrowserCleanup::install(app.browser_parts.clone());
            *app.browser.borrow_mut() = Some(cleanup);
        }
        "mark-respawn" => browser().mark_respawn(&values.text(0)),
        "forget-respawn" => browser().forget_respawn(&values.text(0)),
        "end-if-empty" => {
            browser().end_if_slot_empty(&values.text(0), &values.text(1), &values.text(2))
        }
        "start-reaper" => app.reaper.start(),
        "dispose-reaper" => app.reaper.dispose(),
        _ => return of_history(app, method, values),
    }
    Answer::Nothing
}

#[test]
fn background_sessions_are_stopped() {
    replay("terminal-background-sessions", app, call);
}

#[test]
fn the_browser_of_a_slot_ends_with_its_terminal() {
    replay("terminal-browsers", app, call);
}

#[test]
fn what_a_terminal_leaves_running_is_reaped() {
    replay("terminal-leftovers", app, call);
}

#[test]
fn the_history_follows_the_terminals() {
    replay("terminal-history", app, call);
}

#[test]
fn a_first_prompt_is_one_line() {
    for case in cases("first-prompt-lines") {
        case.assert_returns(&first_prompt_line(&case.argument::<String>(0)));
    }
}

/// The pages of a terminal that is gone are set back to their own size and speed. What cannot be is written to the
/// log.
// runs-here: every terminal and browser is a stand-in that writes down what it was asked.
#[test]
fn says_when_the_pages_of_a_closed_terminal_cannot_be_set_back() {
    let log = Log::listen();
    let bench = Bench::new();
    let world = json!({
        "open": { "id": "p", "path": "/p" },
        "projects": [{ "id": "p", "path": "/p" }],
        "sql": { "p": [] },
        "answers": { "release-viewports": { "$throws": "The page is gone" } },
    });
    let app = app(&bench, serde_json::from_value(world).unwrap());
    call(&app, "install-browser", &Values::of(&[]));
    let session = json!({
        "id": "a1", "taskId": "t", "projectId": "p", "pid": 1, "status": "running", "shell": "bash", "cwd": "/p",
        "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null, "accountId": null,
        "transient": true, "commandTerminalSlot": "slot-1",
    });
    call(&app, "removed", &Values::of(&[json!("a1"), session]));
    bench.tick(10_000.0);
    bench.settle();
    let said = "[browser-release] Could not reset viewports or throttles for session a1:";
    log.assert_says(&[said, "The page is gone"], &[]);
    // And the slot's next terminal opens its pane as the user's page.
    let forgotten: Option<String> = app.fake.quiet("forgotten", "");
    assert_eq!(forgotten.as_deref(), Some("p command-terminal::p::slot-1"));
}

/// The app's databases, until they no longer open.
struct UntilShut {
    fake: Rc<FakeApp>,
    shut: Cell<bool>,
}

impl Databases for UntilShut {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        if self.shut.get() {
            return Err(WorkflowError::DatabaseClosed);
        }
        Databases::get(&*self.fake, project_id)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Databases::existing(&*self.fake, project_id)
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        Databases::open(&*self.fake, project_id)
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        Databases::peek(&*self.fake, project_id, read)
    }
}

/// When the database of a project no longer opens, the end of one of its terminals is written nowhere, and nobody
/// is told that its conversation ended.
// runs-here: every terminal is a stand-in that writes down what it was asked.
#[test]
fn says_nothing_of_a_conversation_whose_end_cannot_be_written() {
    let bench = Bench::new();
    let session = json!({
        "id": "s1", "taskId": "t", "projectId": "p", "pid": 1, "status": "running", "shell": "bash",
        "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
        "accountId": null, "transient": true, "commandTerminalSlot": "slot-1",
    });
    let world = json!({
        "open": { "id": "p", "path": "/p" },
        "projects": [{ "id": "p", "path": "/p" }],
        "sql": { "p": [] },
        "answers": { "sessions": [session] },
    });
    let app = app(&bench, serde_json::from_value(world).unwrap());
    let databases = Rc::new(UntilShut {
        fake: app.fake.clone(),
        shut: Cell::new(false),
    });
    let history = CommandTerminalHistory::new(CommandTerminalHistoryParts {
        sessions: app.fake.clone(),
        events: app.events.clone(),
        databases: databases.clone(),
        stamps: bench.clone(),
        app: app.fake.clone(),
        reports: app.fake.clone(),
        background: bench.clone(),
        timers: bench.timers.clone(),
        locale: Rc::new(|| Locale::En),
    });
    history.start();
    let report = [json!("s1"), json!("p"), json!("one")];
    call(&app, "conversation", &Values::of(&report));
    bench.settle();
    let events = bench.events();
    assert!(
        events.iter().any(|event| event[0] == "history-changed"),
        "{events:?}"
    );

    databases.shut.set(true);
    call(&app, "removed", &Values::of(&[json!("s1"), Value::Null]));
    bench.settle();
    let events = bench.events();
    assert!(
        !events.iter().any(|event| event[0] == "conversation-ended"),
        "{events:?}"
    );
}
