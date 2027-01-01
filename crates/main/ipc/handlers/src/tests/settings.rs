//! `fixtures/record/settings.ts`

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::platform::Platform;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::turn_end::turn_app::AgentMessage;
use kangentic_automations::turn_end::{RecapKind, RecapTurns, TurnEndPasses};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::ProjectVerifiers;
use kangentic_ipc_task_lifecycle::agents::idle_restart::SettingsRestart;
use kangentic_ipc_task_lifecycle::app::{Agents, BackgroundStopper, ServiceAgent};
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::{
    BackgroundMessages, OnMessageOutcome,
};
use kangentic_ipc_task_lifecycle::tasks::task_profile::BoardProfileList;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{
    BoardEvents, SenderPage, TaskBoardChange, TaskWriteAnnouncer,
};
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_sessions::manager::CommandSettings;
use kangentic_shared_types::{
    BoardProfile, Session, SessionStatus, SuspendedBy, Swimlane, Task, ipc,
};
use kangentic_transition_engine::agent::{Agent, Asked, ResumePromptDelivery};
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome,
};
use kangentic_transition_engine::sessions::session_lifecycle::BrowserHolds;
use kangentic_transition_engine::spawn::spawn_progress::{SpawnPhase, SpawnProgress};
use kangentic_transition_engine::transition_engine::{
    FreshConversation, LaunchAgent, SpawnCommandOptions, SpawnOutcome, StartError,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::cases;
use super::churn::churn_of;
use super::metrics::metrics_of;
use super::small::wait;
use super::world::{FakeApp, World};
use crate::app::{Failure, RestartedSessions, Sessions};
use crate::board::typed_profiles;
use crate::register_all::send_to_renderer::Renderer;
use crate::sessions::auto_spawn_reconcile::{
    AutoSpawnReconcile, PlannedSpawn, TaskStarts, TypedMessages, plan_auto_spawn_reconcile,
};
use crate::sessions::session_metrics::SessionMetrics;
use crate::sessions::session_reconcile::{
    RestartRequest, ResumeRequest, Resumes, SessionReconcile, SessionReconcileParts,
};
use crate::tasks::git_stats_capture::GitStatsCapture;
use crate::tasks::strategy_propagation::{StrategyChange, StrategyPropagation};
use crate::tasks::task_lifecycle_lock::TaskLifecycleLocks;
use crate::tasks::task_runtime_override::{SettingsFieldsChanged, TaskSettings};
use kangentic_port_fixtures::Log;

impl RestartedSessions for FakeApp {
    fn live_of_task(&self, task_id: &str) -> Option<Session> {
        let mut sessions = Sessions::list(self).into_iter();
        sessions.find(|session| {
            let is_live = matches!(
                session.status,
                SessionStatus::Running | SessionStatus::Queued
            );
            session.task_id == task_id && is_live
        })
    }

    fn suspend(
        &self,
        session_id: &str,
        _: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let suspended = self.later("suspend", json!([session_id]));
        Box::pin(async move { suspended.await.map(drop) })
    }

    fn hold_column_slot(&self, project_id: &str, task_id: &str) -> Box<dyn FnOnce()> {
        self.tell::<()>("hold-slot", json!([project_id, task_id]));
        let (bench, task_id) = (self.bench.clone(), task_id.to_owned());
        Box::new(move || bench.log(json!(["release-slot", task_id])))
    }

    fn mark_idle_authoritative(&self, session_id: &str) {
        self.tell("idle", json!([session_id]))
    }

    fn rebuild_queued_command(&self, session_id: &str, settings: &CommandSettings) -> bool {
        let asked = json!([session_id, settings.model, settings.effort]);
        self.tell::<Option<bool>>("rebuild", asked)
            .unwrap_or_default()
    }

    fn drain_queue(&self) {
        self.tell("drain", json!([]))
    }
}

impl BoardProfileList for FakeApp {
    fn list(&self, project_path: Option<&str>) -> Result<Vec<BoardProfile>, Failure> {
        let profiles = self.ask("profiles", json!([project_path]))?;
        Ok(typed_profiles(
            &serde_json::from_value::<Option<Vec<_>>>(profiles)?.unwrap_or_default(),
        ))
    }
}

impl BoardEvents for FakeApp {
    fn board_changed(&self, project_id: &str, change: &TaskBoardChange) -> Result<(), Failure> {
        let event =
            json!([{ "projectId": project_id, "change": change.change, "ids": change.ids }]);
        self.ask("board-changed", event).map(drop)
    }
}

/// No session of a recording holds a pane.
impl BrowserHolds for FakeApp {
    fn destroy_lanes(&self, _: &str) -> Result<(), Caught> {
        Ok(())
    }

    fn clear_pane_reasons(&self, _: &str) {}

    fn release_overrides(&self, _: &str) {}
}

impl TypedMessages for FakeApp {
    fn cancel(&self, task_id: &str) {
        self.tell("cancel-typing", json!([task_id]))
    }
}

impl TaskStarts for FakeApp {
    fn start(
        &self,
        project_id: &str,
        spawn: &PlannedSpawn,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let asked = json!([
            spawn.task_id,
            project_id,
            spawn.task_title,
            spawn.swimlane_id
        ]);
        let started = self.later("auto-spawn", asked);
        Box::pin(async move { started.await.map(drop) })
    }
}

/// `createTransitionEngine` of the recording. It writes the new session down, as the engine does.
struct FakeEngine(Rc<FakeApp>);

impl Resumes for FakeEngine {
    fn resume(
        &self,
        project_id: &str,
        project_path: &str,
        request: ResumeRequest,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, StartError>> {
        let ResumeRequest {
            task,
            permission_override,
            resume_prompt,
            overrides,
        } = request;
        let asked = json!({
            "runs": overrides.agent, "model": overrides.model, "effort": overrides.effort,
            "isolated": overrides.isolated_swimlane_id, "fresh": overrides.force_fresh,
            "keeps": overrides.keep_session_mode, "account": overrides.account_id,
            "context": overrides.session_start_context,
        });
        let place = [project_id, project_path];
        let asked = json!([
            task.id,
            task.swimlane_id,
            task.session_id,
            permission_override,
            resume_prompt,
            asked,
            place
        ]);
        let (fake, project_id) = (self.0.clone(), project_id.to_owned());
        let resumed = fake.later("resume", asked);
        Box::pin(async move {
            let answer = resumed.await.map_err(|error| match error.to_string() {
                message if message == "aborted" => StartError::CalledOff(AbortError),
                message => Caught::named("Error", &message).into(),
            })?;
            let text = |name: &str| answer[name].as_str().map(str::to_owned);
            if let Some(session) = text("session") {
                let write = format!(
                    "UPDATE tasks SET session_id = '{session}' WHERE id = '{}'",
                    task.id
                );
                fake.execute(&project_id, &write);
            }
            Ok(SpawnOutcome {
                unsent_prompt: text("unsent"),
                typed_opening: text("opening"),
                ..SpawnOutcome::default()
            })
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentFacts {
    #[serde(default)]
    resume_keeps_session_model: bool,
}

/// An agent that only says what it is able to.
struct FakeAgent {
    name: String,
    facts: AgentFacts,
}

impl Agent for FakeAgent {
    fn types_fresh_prompt(&self) -> bool {
        false
    }

    fn stated_permission_mode_wins_on_resume(&self) -> bool {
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
        unreachable!()
    }

    fn resume_keeps_session_model(&self) -> bool {
        self.facts.resume_keeps_session_model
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

impl LaunchAgent for FakeAgent {
    fn tells_if_first_prompt_may_be_typed(&self) -> bool {
        false
    }

    fn first_prompt_may_be_typed(&self, _: &SpawnCommandOptions) -> bool {
        false
    }

    fn remote_cli_name(&self) -> Option<&str> {
        None
    }

    fn abandon_fresh_session(&self, _: &str, _: &kangentic_shared_types::ResolvedExecutionTarget) {}

    fn name(&self) -> &str {
        &self.name
    }

    fn display_name(&self) -> &str {
        unreachable!()
    }

    fn session_type(&self) -> &str {
        unreachable!()
    }

    fn parser(&self) -> Rc<dyn AgentParser> {
        unreachable!()
    }

    fn supports_caller_session_id(&self) -> bool {
        unreachable!()
    }

    fn detect<'a>(&'a self, _: Option<&'a str>) -> Asked<'a, AgentInfo> {
        unreachable!()
    }

    fn ensure_trust<'a>(&'a self, _: &'a str, _: Option<&'a CliTarget>) -> Asked<'a, ()> {
        unreachable!()
    }

    fn fresh_session_id<'a>(
        &'a self,
        _: FreshConversation<'a>,
    ) -> LocalBoxFuture<'a, kangentic_agent_launch::launch::FreshAgentSessionId> {
        unreachable!()
    }

    fn build_command(&self, _: &SpawnCommandOptions) -> Result<String, Caught> {
        unreachable!()
    }
}

impl ServiceAgent for FakeAgent {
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

    fn has_tools_on_first_turn(&self) -> bool {
        false
    }
}

impl Agents for FakeApp {
    fn get(&self, name: &str) -> Option<Rc<dyn ServiceAgent>> {
        let facts = self.quiet("agents", name)?;
        Some(Rc::new(FakeAgent {
            name: name.to_owned(),
            facts,
        }))
    }

    fn names(&self) -> Vec<String> {
        unreachable!()
    }
}

/// Keeps who hears of the last message.
struct Sender(Rc<FakeApp>, RefCell<Option<OnMessageOutcome>>);

impl BackgroundMessages for Sender {
    fn send(&self, message: AgentMessage, on_outcome: OnMessageOutcome) {
        let AgentMessage {
            task_id,
            session_id,
            message,
            mode,
            freshly_spawned,
            ..
        } = message;
        let asked = json!([task_id, session_id, message, mode, freshly_spawned]);
        self.0.tell::<()>("message", asked);
        *self.1.borrow_mut() = Some(on_outcome);
    }
}

pub(super) struct App {
    pub(super) fake: Rc<FakeApp>,
    sender: Rc<Sender>,
    pub(super) locks: Rc<TaskLifecycleLocks>,
    reconcile: SessionReconcile,
    settings: TaskSettings,
    pub(super) propagation: StrategyPropagation,
}

pub(super) fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    let sender = Rc::new(Sender(fake.clone(), RefCell::default()));
    let locks = Rc::new(TaskLifecycleLocks::default());
    let window = fake.clone();
    let tell_label = move |task_id: &str, label: Option<&str>| {
        if !Renderer::is_destroyed(&*window) {
            let _ = window.send(ipc::TASK_SPAWN_PROGRESS, &[json!(task_id), json!(label)]);
        }
    };
    let reconcile = SessionReconcile::new(SessionReconcileParts {
        sessions: fake.clone(),
        repos: fake.repos(),
        metrics: SessionMetrics::new(metrics_of(&fake)),
        churn: GitStatsCapture::new(churn_of(&fake, Platform::Linux)),
        board: fake.clone(),
        profiles: fake.clone(),
        settings: fake.clone(),
        browser: fake.clone(),
        progress: SpawnProgress::new(bench.timers.clone(), Rc::new(tell_label)),
        resumes: Rc::new(FakeEngine(fake.clone())),
        verifiers: ProjectVerifiers {
            repos: fake.repos(),
            agents: fake.clone(),
            timers: bench.timers.clone(),
        },
        messages: sender.clone(),
        reports: fake.clone(),
    });
    let settings = TaskSettings {
        sessions: fake.clone(),
        repos: fake.repos(),
        profiles: fake.clone(),
        agents: fake.clone(),
        reconcile: reconcile.clone(),
        recaps: RecapTurns::new(bench.timers.clone()),
        locks: locks.clone(),
        announcer: TaskWriteAnnouncer {
            window: fake.clone(),
            board_events: fake.clone(),
            app: fake.clone(),
            reports: fake.clone(),
        },
    };
    let auto_spawn = AutoSpawnReconcile {
        sessions: fake.clone(),
        repos: fake.repos(),
        reconcile: reconcile.clone(),
        locks: locks.clone(),
        starts: fake.clone(),
        typed: fake.clone(),
        passes: TurnEndPasses::new(Rc::default()),
        window: fake.clone(),
        reports: fake.clone(),
        background: bench.clone(),
    };
    App {
        propagation: StrategyPropagation {
            settings: settings.clone(),
            auto_spawn,
            window: fake.clone(),
            background: bench.clone(),
            timers: bench.timers.clone(),
        },
        fake,
        sender,
        locks,
        reconcile,
        settings,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    task: Task,
    before: Option<Swimlane>,
    after: Option<Swimlane>,
    source_name: String,
}

impl From<Change> for StrategyChange {
    fn from(change: Change) -> Self {
        Self {
            task: change.task,
            before: change.before,
            after: change.after,
            source_name: change.source_name,
        }
    }
}

fn changes_of(changes: Vec<Change>) -> Vec<StrategyChange> {
    changes.into_iter().map(Into::into).collect()
}

#[derive(Deserialize)]
struct Restart {
    phase: String,
    #[serde(rename = "resumePrompt")]
    resume_prompt: Option<String>,
    #[serde(rename = "accountId")]
    account_id: Option<String>,
    #[serde(rename = "sessionStartContext")]
    session_start_context: Option<String>,
}

#[derive(Deserialize)]
struct Page {
    id: u32,
    #[serde(default)]
    gone: bool,
}

/// What the scheduler says of a message.
fn report_of(told: &Value) -> InjectionReport {
    InjectionReport {
        task_id: "t".to_owned(),
        session_id: "s".to_owned(),
        commands: Vec::new(),
        outcome: match told["outcome"].as_str().unwrap() {
            "confirmed" => ReportOutcome::Confirmed,
            "unconfirmed" => ReportOutcome::Unconfirmed,
            "failed" => ReportOutcome::Failed,
            "cancelled" => ReportOutcome::Cancelled,
            other => unreachable!("{other}"),
        },
        unconfirmed_commands: Vec::new(),
        discarded_draft: None,
        interrupted_turn: false,
        escalated: false,
        reason: told["reason"].as_str().map(str::to_owned),
        text_reached_agent: false,
        reached_permission_prompt: false,
    }
}

impl App {
    /// The column as it is stored, with these fields changed.
    fn column(&self, project_id: &str, lane_id: &str, changes: Map<String, Value>) -> Swimlane {
        let repos = self.fake.repos();
        let repos = repos.of(Some(project_id)).unwrap();
        let stored = repos.swimlanes().get_by_id(lane_id).unwrap().unwrap();
        let mut stored = json!(stored);
        stored.as_object_mut().unwrap().extend(changes);
        serde_json::from_value(stored).unwrap()
    }

    fn edit(&self, values: &Values<'_>) -> Result<(), Failure> {
        let (project_id, lane_id) = (values.text(0), values.text(1));
        let before = values.get::<Option<_>>(2);
        let before = before.map(|before| self.column(&project_id, &lane_id, before));
        let after = self.column(&project_id, &lane_id, values.get(3));
        let project_id = Some(&*project_id);
        let changes = self
            .propagation
            .column_changes(project_id, before.as_ref(), &after)?;
        self.propagation.propagate("COLUMN", &changes, project_id)
    }
}

/// Nothing, or why it failed.
fn ended(result: Result<(), Failure>) -> Answer {
    match result {
        Ok(()) => Answer::Nothing,
        Err(error) => Answer::Now(Err(error)),
    }
}

pub(super) fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let App {
        fake, propagation, ..
    } = app;
    let optional = |index: usize| values.get::<Option<String>>(index);
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "sql" => fake.execute("p", &values.text(0)),
        "close" => fake.close(&values.text(0)),
        "rows" => return Answer::Now(Ok(fake.rows("p", &values.text(0)))),
        "lock" => {
            let place =
                kangentic_ipc_task_lifecycle::app::TaskLocks::lock(&*app.locks, &values.text(0));
            let (bench, milliseconds) = (fake.bench.clone(), values.get(1));
            crate::detach(&*fake.bench, async move {
                let _held = place.await;
                let _ = wait(&bench, milliseconds).await;
            });
        }
        "recap" => app.settings.recaps.mark(&values.text(0), RecapKind::Return),
        "recap-of" => {
            let kind = app.settings.recaps.kind(&values.text(0));
            return Answer::Now(Ok(json!(kind.map(|_| "return"))));
        }
        "told" => {
            let told = app.sender.1.borrow().clone().unwrap();
            told(report_of(&values.get(0))).unwrap();
        }
        "suspend" => {
            let source = values.get(2);
            return ended(app.reconcile.apply_suspend_db_writes(
                &values.text(0),
                &values.text(1),
                source,
            ));
        }
        "restart" => {
            let (reconcile, asked) = (app.reconcile.clone(), values.get::<Restart>(2));
            let (project_id, task_id) = (values.text(0), values.text(1));
            assert_eq!(asked.phase, "switching-model");
            let request = RestartRequest {
                phase: SpawnPhase::SwitchingModel,
                resume_prompt: asked.resume_prompt,
                account_id: asked.account_id,
                session_start_context: asked.session_start_context,
            };
            return Answer::later(async move {
                let restart =
                    reconcile.restart_for_settings_change(&project_id, "/p", &task_id, request);
                Ok(match restart.await {
                    SettingsRestart::Restarted => json!({ "ok": true }),
                    SettingsRestart::Declined(reason) => json!({ "ok": false, "reason": reason }),
                })
            });
        }
        "link" => {
            let linked = app
                .reconcile
                .reconcile_task_session_ref(&values.text(0), &values.text(1));
            let linked = linked.map(|linked| {
                let live = linked.live_session.map(|session| session.id);
                json!([linked.task.session_id, live])
            });
            return Answer::Now(linked);
        }
        "pick" => {
            let sender = values.get::<Option<Page>>(0);
            let sender = sender.map(|page| SenderPage {
                id: page.id,
                is_destroyed: page.gone,
            });
            let (settings, input, project_id) = (app.settings.clone(), values.get(1), optional(2));
            return Answer::later(async move {
                let picked = settings.set_runtime_override(sender, &input, project_id.as_deref());
                Ok(json!(picked.await?))
            });
        }
        "apply" => {
            let (settings, task_id) = (app.settings.clone(), values.text(0));
            let changed: Map<String, Value> = values.get(1);
            let changed = SettingsFieldsChanged {
                model: changed["model"] == json!(true),
                effort: changed["effort"] == json!(true),
            };
            return Answer::later(async move {
                let applied = settings.apply_to_live_session("p", "/p", &task_id, changed);
                Ok(json!(applied.await?))
            });
        }
        "propagate" => {
            let changes = changes_of(values.get(1));
            return ended(propagation.propagate(&values.text(0), &changes, optional(2).as_deref()));
        }
        "edit" => return ended(app.edit(values)),
        "changes" => {
            let before = values.get::<Option<Swimlane>>(1);
            let changes =
                propagation.column_changes(optional(0).as_deref(), before.as_ref(), &values.get(2));
            let settings = |lane: &Option<Swimlane>| {
                let lane = lane.as_ref();
                json!(lane.map(|lane| json!([
                    lane.model_override,
                    lane.effort_override,
                    lane.auto_spawn
                ])))
            };
            let shown = |change: &StrategyChange| {
                let (before, after) = (settings(&change.before), settings(&change.after));
                json!([change.task.id, before, after, change.source_name])
            };
            return Answer::Now(changes.map(|changes| changes.iter().map(shown).collect()));
        }
        "profiles" => {
            let (previous, next): (Vec<BoardProfile>, Vec<BoardProfile>) =
                (values.get(0), values.get(1));
            return ended(propagation.propagate_profiles(&previous, &next, optional(2).as_deref()));
        }
        _ => unreachable!("{method}"),
    }
    Answer::Nothing
}

#[test]
fn a_pause_writes_down_what_the_session_was() {
    replay("session-suspends", app, call);
}

#[test]
fn a_session_starts_again_with_new_settings() {
    replay("settings-restarts", app, call);
}

#[test]
fn a_task_points_at_the_session_it_really_has() {
    replay("session-links", app, call);
}

#[test]
fn a_task_gets_the_model_and_effort_the_user_picks() {
    replay("setting-picks", app, call);
}

#[test]
fn an_edited_column_brings_its_settings_to_its_sessions() {
    replay("column-edits", app, call);
    replay("newer/column-edits-on-boards", app, call);
}

#[test]
fn an_edited_profile_brings_its_settings_to_its_sessions() {
    replay("profile-edits", app, call);
}

#[test]
fn a_column_that_starts_agents_or_stops_doing_so_has_a_plan() {
    for case in cases("auto-spawn-plans") {
        let changes = changes_of(case.argument(0));
        let [held, busy]: [Vec<String>; 2] = [case.argument(1), case.argument(2)];
        let is_in = |ids: &[String], id: &str| ids.iter().any(|listed| listed == id);
        let plan =
            plan_auto_spawn_reconcile(&changes, |id| is_in(&held, id), |id| is_in(&busy, id));
        let to_spawn = plan.to_spawn.iter().map(|entry| {
            json!({
                "taskId": entry.task_id, "taskTitle": entry.task_title, "swimlaneId": entry.swimlane_id,
                "sourceName": entry.source_name,
            })
        });
        let to_suspend = plan.to_suspend.iter().map(|entry| {
            json!({
                "taskId": entry.task_id, "sessionId": entry.session_id, "swimlaneId": entry.swimlane_id,
                "sourceName": entry.source_name,
            })
        });
        case.assert_returns(&json!({
            "toSpawn": to_spawn.collect::<Value>(),
            "toSuspend": to_suspend.collect::<Value>(),
        }));
    }
}

/// What the log says of a task that got another session, or none, names both.
#[test]
fn the_log_says_which_session_a_task_was_moved_to() {
    let log = Log::listen();
    replay("session-links", app, call);
    for said in [
        &["Re-linked", "task over", "live session new", "(was: null)"][..],
        &["Re-linked", "task t ", "live session s3", "(was: s)"],
        &["Cleared stale", "task over", "registry status: missing"],
        &["Cleared stale", "task t ", "registry status: suspended"],
    ] {
        log.assert_says(said, &[]);
    }
}

/// A message that could not be typed after a restart is in the log, with why.
#[test]
fn a_resume_prompt_that_was_not_typed_is_in_the_log() {
    let log = Log::listen();
    replay("settings-restarts", app, call);
    for why in ["failed", "cancelled", "why"] {
        let line = format!("The resume prompt for task t was not typed in: {why}");
        log.assert_says(&[&line], &[]);
    }
}

/// An edit that cannot restart an agent, because its project's folder is unknown, says so instead of doing nothing.
#[test]
fn a_restart_left_out_for_want_of_a_project_is_in_the_log() {
    let log = Log::listen();
    replay("column-edits", app, call);
    let line =
        "Skipping model-change restart for task t from \"Executing\": no resolved project context.";
    log.assert_says(&["WARN", line], &[]);
}

/// A column switch that could not stop or start an agent leaves the board looking done, so the log says which.
#[test]
fn an_agent_a_column_switch_could_not_stop_or_start_is_in_the_log() {
    let log = Log::listen();
    replay("column-edits", app, call);
    log.assert_says(
        &[
            "WARN",
            "Could not suspend session for task t",
            "It holds on",
        ],
        &[],
    );
    log.assert_says(
        &["WARN", "Could not spawn agent for task t", "No worktree"],
        &[],
    );
}

/// A pick for an agent that waits in the queue may not reach the command it starts with, and the log says when.
#[test]
fn a_queued_session_that_keeps_its_command_is_in_the_log() {
    let log = Log::listen();
    replay("setting-picks", app, call);
    let line = "Queued session s keeps its command; its settings apply from its next spawn.";
    log.assert_says(&[line], &[]);
}

#[test]
fn an_agent_is_not_stopped_when_its_pause_cannot_be_written_down() {
    let task = "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id, \
                session_id) SELECT 't', 't', id, 0, 't', 't', 1, 's' FROM swimlanes LIMIT 1";
    let world = json!({ "open": { "id": "p", "path": "/p" }, "sql": { "p": [task] } });
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(world).unwrap());
    app.fake.execute(
        "p",
        "CREATE TRIGGER refused BEFORE UPDATE ON tasks BEGIN SELECT RAISE(ABORT, 'refused'); END",
    );

    let request = RestartRequest::idle(SpawnPhase::SwitchingModel);
    let restart = app
        .reconcile
        .restart_for_settings_change("p", "/p", "t", request);
    let SettingsRestart::Declined(why) = restart.now_or_never().unwrap() else {
        panic!("it restarted");
    };

    assert!(why.starts_with("suspend failed: "), "{why}");
    let events = bench.events();
    let asked = |name: &str| events.iter().any(|event| event[0] == name);
    assert!(!asked("suspend"), "{events:?}");
}
