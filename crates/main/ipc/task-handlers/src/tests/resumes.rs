//! `fixtures/record/resumes.ts`

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, pending, ready};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_automations::app::{InjectionReport, PasteErrors};
use kangentic_automations::held_messages::{HeldMessages, HeldParts, HoldOutcome, HoldTaskMessage};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, InjectionVerifiers, KeyScheduler, KeysIdle, MessageRules,
    OnReport, PasteOptions, PromptVariables, TerminalPaste, TurnCompletion, TurnWait, TurnWaits,
};
use kangentic_automations::turn_end::{
    AbandonedTurns, AgentMessages, MessageParts, RecapKind, RecapTurns, TurnEndPasses,
};
use kangentic_automations::{AbortSignal, CheckConditions, ConditionAnswer, ConditionsUnchecked};
use kangentic_db_repositories::{OwedMessage, TaskRepository};
use kangentic_ipc_task_lifecycle::agents::idle_pause_lift::WorkflowHolds;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::OwedDelivery;
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BoardProfile, LaunchStartPath, Project, Session, SessionRecord, SessionStatus, SuspendedBy,
    Swimlane, SwimlaneRole, Task,
};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_transition_engine::transition_engine::{SpawnOutcome, SpawnOverrides};
use kangentic_workflows::app::Databases;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::bench::{Answer, Bench, Values, replay};
use super::sessions::{FakeTasks, Signals};
use super::world::{FakeApp, World};
use crate::app::{Failure, Held, MainWindow, Sessions, TaskSessions};
use crate::sessions::launches::{
    AgentLaunches, ConversationStart, EntryStart, OwedToAgents, StartFailures, TaskProject,
};
use crate::sessions::session_resume::{
    PlainResume, ResumeAcceptance, ResumeOptions, ResumeWithoutStart, SessionResumes,
};
use crate::sessions::session_resume_controllers::ResumesInFlight;
use crate::sessions::session_resume_for_agent::{
    AgentResumeParts, OwnersCalls, ResumeForAgent, ResumesForAgents,
};
use crate::sessions::session_resume_on_open::{
    OpenResumeOutcome, ResumeOnOpenOptions, ResumesOnOpen,
};
use crate::sessions::session_start::{SessionStarts, TaskOpen, TaskStart};

/// The tasks' lock, with the task as its row has it.
pub(super) struct RowTasks(pub(super) FakeTasks);

impl TaskSessions for RowTasks {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, Held> {
        self.0.lock(task_id)
    }

    fn reconcile(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<(Task, Option<Session>), Failure> {
        let fake = &self.0.fake;
        let live_session = fake.ask("reconcile", json!([project_id, task_id]))?;
        let database = Databases::get(&**fake, project_id)?;
        let task = TaskRepository::new(&database, &*fake.bench).get_by_id(task_id)?;
        let task = task.ok_or_else(|| format!("Task {task_id} not found"))?;
        Ok((task, serde_json::from_value(live_session)?))
    }

    fn write_suspend(&self, _: &str, _: &str, _: SuspendedBy) -> Result<(), Failure> {
        unreachable!()
    }
}

/// The sessions, and what types into their terminals.
pub(super) struct Terminals {
    fake: Rc<FakeApp>,
    outcomes: RefCell<Vec<Option<OnReport>>>,
    /// The sessions that something is pasted into. No agent comes up to take it.
    pub(super) pastes: RefCell<Vec<String>>,
}

impl AgentSessions for Terminals {
    fn get(&self, session_id: &str) -> Option<Session> {
        Sessions::get(&*self.fake, session_id).or_else(|| self.fake.quiet("started", session_id))
    }

    fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
        let mut sessions = Sessions::list(&*self.fake).into_iter();
        sessions.find(|session| {
            session.task_id == task_id
                && matches!(
                    session.status,
                    SessionStatus::Running | SessionStatus::Queued
                )
        })
    }

    fn is_writable(&self, session_id: &str) -> bool {
        self.fake.quiet("writable", session_id).unwrap_or_default()
    }

    fn is_agent_starting(&self, session_id: &str) -> bool {
        self.fake.quiet("starting", session_id).unwrap_or_default()
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        None
    }

    fn command_folder(&self, _: &str) -> Option<String> {
        None
    }

    fn queues_paste_mid_turn(&self, session_id: &str) -> bool {
        let queues: Option<bool> = self.fake.tell("mid-turn", json!([session_id]));
        queues.unwrap_or_default()
    }

    fn is_in_bracketed_paste_mode(&self, _: &str) -> bool {
        false
    }

    fn agent_launched(
        &self,
        session_id: &str,
        _: f64,
        _: &AbortSignal,
    ) -> LocalBoxFuture<'static, bool> {
        self.pastes.borrow_mut().push(session_id.to_owned());
        let Some(wait) = self.fake.quiet("launches-after", "") else {
            return Box::pin(ready(false));
        };
        let (over, waits) = oneshot::channel();
        let timers = &self.fake.bench.timers;
        timers.after(Duration::from_millis(wait), move || over.send(()).unwrap());
        Box::pin(async move {
            waits.await.unwrap();
            false
        })
    }

    fn agent_ready(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn input_ready(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        unreachable!()
    }

    fn current_turn_anchor(&self, _: &str) -> Option<TranscriptAnchor> {
        None
    }
}

impl KeyScheduler for Terminals {
    fn schedule(&self, message: AgentMessage, on_outcome: OnReport) {
        let mut outcomes = self.outcomes.borrow_mut();
        self.fake.bench.log(json!([
            "keys",
            outcomes.len(),
            message.task_id,
            message.session_id,
            message.message,
            message.mode,
            message.verifier.is_some(),
            message.freshly_spawned
        ]));
        outcomes.push(Some(on_outcome));
    }

    fn deliver(
        &self,
        message: AgentMessage,
        _: &AbortSignal,
        abort_reason: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let delivered = self.fake.later(
            "deliver",
            json!([
                message.task_id,
                message.session_id,
                message.message,
                message.mode,
                message.verifier.is_some(),
                abort_reason
            ]),
        );
        Box::pin(async move { delivered.await.map(drop) })
    }

    fn has_pending(&self, _: &str) -> bool {
        false
    }

    fn idle(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, KeysIdle> {
        unreachable!()
    }
}

impl TerminalPaste for Terminals {
    fn submit(
        &self,
        _: &str,
        _: &str,
        _: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

/// No turn of a recording ends.
impl TurnWaits for Terminals {
    fn completion(&self, _: &str, _: TurnWait) -> LocalBoxFuture<'static, TurnCompletion> {
        Box::pin(pending())
    }

    fn paint_give_up_ms(&self) -> f64 {
        120_000.0
    }
}

impl PasteErrors for Terminals {
    fn user_facing_detail(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }

    fn wrote_nothing(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn reached_permission_prompt(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn sender_message(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }
}

impl PromptVariables for Terminals {
    fn for_task(&self, _: &str, _: &Task) -> Result<TemplateVars, Failure> {
        unreachable!()
    }
}

/// Small rules that other crates have.
pub(super) struct TestRules;

impl MessageRules for TestRules {
    fn is_slash_command(&self, message: &str) -> bool {
        JsRegex::new(r"^/[A-Za-z][\w:.-]*(?:\s|$)", "").is_match(js::trim_start(message))
    }

    fn longest_message(&self) -> usize {
        20_000
    }

    fn agent_can_run(&self, _: &Task, _: Option<SwimlaneRole>) -> bool {
        true
    }

    fn can_resume(&self, _: Option<&SessionRecord>) -> bool {
        true
    }
}

impl InjectionVerifiers for FakeApp {
    fn for_agent(&self, _: &str, agent: Option<&str>, task_id: &str) -> Option<CommandVerifier> {
        let is_known: Option<bool> = self.tell("verifier", json!([agent, task_id]));
        let verifier: CommandVerifier = Rc::new(|_, _, _| Box::pin(async { Ok(true) }));
        is_known.unwrap_or_default().then_some(verifier)
    }
}

impl WorkflowHolds for FakeApp {
    fn is_workflow_paused(&self, task: &Task, project_id: &str) -> Result<bool, Failure> {
        Ok(self.ask("workflow-state", json!([task.id, project_id]))? == json!("paused"))
    }

    fn is_under_recovery(&self, task_id: &str) -> bool {
        let is_under: Option<bool> = self.tell("under-recovery", json!([task_id]));
        is_under.unwrap_or_default()
    }
}

impl OwnersCalls for FakeApp {
    fn is_owners_call<'a>(
        &'a self,
        caller_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, bool> {
        let answer = self.later("owner", json!([caller_session_id]));
        Box::pin(async move { answer.await.unwrap() == json!(true) })
    }
}

impl OwedToAgents for FakeApp {
    fn owe_while_queued(
        &self,
        project_id: &str,
        session_id: &str,
        swimlane_id: &str,
        messages: &[OwedMessage],
    ) -> Result<(), Failure> {
        let asked = json!([project_id, session_id, swimlane_id, messages]);
        self.ask("owe", asked).map(drop)
    }

    fn deliver(&self, owed: OwedDelivery) -> Result<(), Failure> {
        let verified = owed.verifier.is_some();
        let asked = json!([
            owed.project_id,
            owed.task_id,
            owed.session_id,
            owed.messages,
            verified
        ]);
        self.ask("deliver-owed", asked).map(drop)
    }
}

impl StartFailures for FakeApp {
    fn preflight(
        &self,
        cause: &'static str,
        error: &(dyn Error + 'static),
        agent: Option<&str>,
        start_path: LaunchStartPath,
    ) {
        self.tell(
            "preflight",
            json!([cause, error.to_string(), agent, start_path]),
        )
    }

    fn spawn_blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
        start_path: LaunchStartPath,
    ) -> Result<(), Failure> {
        let asked = json!([
            task.id,
            step.as_str(),
            error.to_string(),
            project_id,
            start_path
        ]);
        self.ask("blocked", asked).map(drop)
    }
}

/// Starts no agent. An answer says which session a start would have made.
pub(super) struct Launches(pub(super) Rc<FakeApp>);

fn started(fake: &FakeApp, task_id: &str, answer: &Value) {
    if let Some(session_id) = answer["starts"].as_str() {
        // Older than every other, so that the paused one stays the latest.
        let row = format!(
            "INSERT OR IGNORE INTO sessions (id, task_id, session_type, command, cwd, started_at, status)
             VALUES ('{session_id}', '{task_id}', 'claude_agent', 'claude', '/repo', '2026-01-01T00:00:00.000Z', 'running');
             UPDATE tasks SET session_id = '{session_id}', agent = 'claude' WHERE id = '{task_id}'"
        );
        fake.execute("p", &row);
    }
}

pub(super) fn throw_if_called_off(signal: &AbortSignal) -> Result<(), Failure> {
    if signal.is_aborted() {
        return Err(AbortError.into());
    }
    Ok(())
}

impl AgentLaunches for Launches {
    fn ensure_worktree(
        &self,
        project: &TaskProject,
        task: &Task,
        on_progress: Rc<dyn Fn(&str)>,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        on_progress("creating-worktree");
        let made = self
            .0
            .later("worktree", json!([task.id, project.id, project.path]));
        let signal = signal.clone();
        Box::pin(async move {
            made.await?;
            on_progress("starting-agent");
            throw_if_called_off(&signal)
        })
    }

    fn profile(&self, project: &TaskProject, task: &Task) -> Option<BoardProfile> {
        self.0.tell("profile", json!([task.id, project.path]))
    }

    fn overrides(
        &self,
        task: &Task,
        lane: Option<&Swimlane>,
        project: Option<&Project>,
    ) -> SpawnOverrides {
        let model = lane.and_then(|lane| lane.model_override.as_ref());
        let asked = json!([
            task.id,
            lane.map(|lane| &lane.id),
            model,
            project.map(|project| &project.id)
        ]);
        let answer = self.0.ask("overrides", asked).unwrap();
        let text = |name: &str| answer[name].as_str().map(str::to_owned);
        SpawnOverrides {
            agent: text("agent"),
            model: text("model"),
            effort: text("effort"),
            ..SpawnOverrides::default()
        }
    }

    fn condition_check(&self, _: &TaskProject, task: &Task, lane: &Swimlane) -> CheckConditions {
        let (fake, task_id, lane_id) = (self.0.clone(), task.id.clone(), lane.id.clone());
        Rc::new(move |rows, limits| {
            let asked: Vec<_> = rows.iter().map(|row| (&row.id, &row.condition)).collect();
            #[expect(clippy::cast_possible_truncation, reason = "whole milliseconds")]
            let timeout = limits.timeout_ms.unwrap() as i64;
            let answer = fake.later("check", json!([task_id, lane_id, asked, timeout]));
            let (fake, signal, row_id) = (fake.clone(), limits.signal.unwrap(), rows[0].id.clone());
            Box::pin(async move {
                let met = answer.await?;
                fake.bench.log(json!(["checked", signal.is_aborted()]));
                Ok(match met.as_bool() {
                    None => Err(ConditionsUnchecked {
                        reason: "No answer".to_owned(),
                        call_id: None,
                    }),
                    Some(met) => Ok([(
                        row_id,
                        ConditionAnswer {
                            met,
                            reason: None,
                            call_id: None,
                        },
                    )]
                    .into_iter()
                    .collect()),
                })
            })
        })
    }

    fn resume_suspended(
        &self,
        start: ConversationStart,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, Failure>> {
        let overrides = &start.overrides;
        let mut given = json!({
            "forceFresh": overrides.force_fresh, "keepSessionMode": overrides.keep_session_mode,
            "startPath": overrides.start_path, "resumeOnly": overrides.resume_only,
            "firstMessage": overrides.first_message, "opens": overrides.owed_prompt_opening.is_some(),
        });
        let chosen = [
            ("agent", &overrides.agent),
            ("model", &overrides.model),
            ("effort", &overrides.effort),
        ];
        for (name, value) in chosen {
            if let Some(value) = value {
                given[name] = json!(value);
            }
        }
        let going_on = self.0.later(
            "go-on",
            json!([
                start.task.id,
                start.permission_mode,
                start.skip_prompt_template,
                start.resume_prompt,
                given
            ]),
        );
        let fake = self.0.clone();
        Box::pin(async move {
            let answer = going_on.await?;
            throw_if_called_off(&start.signal)?;
            if let Some(owed) = answer.get("owed") {
                let opens = start.overrides.owed_prompt_opening.as_ref().unwrap();
                fake.bench.log(json!(["opening", opens(owed.as_str())]));
            }
            started(&fake, &start.task.id, &answer);
            let outcome = &answer["outcome"];
            let text = |name: &str| outcome[name].as_str().map(str::to_owned);
            Ok(SpawnOutcome {
                recap_only: outcome["recapOnly"] == true,
                unsent_prompt: text("unsentPrompt"),
                typed_opening: text("typedOpening"),
                declined: outcome["declined"] == true,
                ..SpawnOutcome::default()
            })
        })
    }

    fn enter(&self, start: EntryStart) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let from = start.from_swimlane_id.as_deref().unwrap_or("*");
        let entering = self.0.later(
            "enter",
            json!([
                start.task.id,
                from,
                start.to_lane.id,
                start.to_lane.model_override,
                start.project.id,
                start.project.path,
                start.suppress_auto_command,
                start.continuation_prompt,
                start.start_path
            ]),
        );
        let fake = self.0.clone();
        Box::pin(async move {
            started(&fake, &start.task.id, &entering.await?);
            Ok(())
        })
    }

    fn start_explicitly(
        &self,
        project_id: &str,
        task: &Task,
        swimlane_id: &str,
        start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let asked = json!([project_id, task.id, swimlane_id, start_path]);
        let start = self.0.later("start", asked);
        Box::pin(async move { start.await.map(drop) })
    }
}

struct App {
    fake: Rc<FakeApp>,
    terminals: Rc<Terminals>,
    resumes: SessionResumes,
    opens: ResumesOnOpen,
    starts: SessionStarts,
    for_agents: Rc<ResumesForAgents>,
}

/// The messages held for the tasks, and what they are made of.
pub(super) struct HeldOnes {
    pub(super) terminals: Rc<Terminals>,
    pub(super) passes: Rc<TurnEndPasses>,
    pub(super) to_agents: Rc<AgentMessages>,
    recaps: Rc<RecapTurns>,
    pub(super) messages: Rc<HeldMessages>,
}

pub(super) fn held_ones(fake: &Rc<FakeApp>) -> HeldOnes {
    let bench = &fake.bench;
    let terminals = Rc::new(Terminals {
        fake: fake.clone(),
        outcomes: RefCell::default(),
        pastes: RefCell::default(),
    });
    let recaps = RecapTurns::new(bench.timers.clone());
    let passes = TurnEndPasses::new(Rc::new(AbandonedTurns::default()));
    let to_agents = AgentMessages::new(MessageParts {
        sessions: terminals.clone(),
        turns: terminals.clone(),
        keys: terminals.clone(),
        terminal: terminals.clone(),
        paste_errors: terminals.clone(),
        rules: Rc::new(TestRules),
        passes: passes.clone(),
        timers: bench.timers.clone(),
        background: bench.clone(),
    });
    HeldOnes {
        messages: HeldMessages::new(HeldParts {
            databases: fake.clone(),
            stamps: bench.clone(),
            variables: terminals.clone(),
            reports: fake.clone(),
            messages: to_agents.clone(),
            recaps: recaps.clone(),
        }),
        terminals,
        passes,
        to_agents,
        recaps,
    }
}

pub(super) fn held_messages(fake: &Rc<FakeApp>) -> Rc<HeldMessages> {
    held_ones(fake).messages
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    let HeldOnes {
        terminals,
        recaps,
        messages,
        ..
    } = held_ones(&fake);
    let window = fake.clone();
    let resumes = SessionResumes {
        repos: fake.repos(),
        sessions: terminals.clone(),
        tasks: Rc::new(RowTasks(FakeTasks {
            fake: fake.clone(),
            signals: Rc::new(Signals::default()),
        })),
        resumes: ResumesInFlight::default(),
        progress: SpawnProgress::new(
            bench.timers.clone(),
            Rc::new(move |task_id, label| {
                if !window.is_destroyed() {
                    window.tell("send", json!(["task:spawnProgress", task_id, label]))
                }
            }),
        ),
        held: messages,
        recaps,
        verifiers: fake.clone(),
        launches: Rc::new(Launches(fake.clone())),
        owed: fake.clone(),
        failures: fake.clone(),
        reports: fake.clone(),
    };
    let opens = ResumesOnOpen::new(resumes.clone(), fake.clone());
    App {
        starts: SessionStarts {
            resumes: resumes.clone(),
            opens: opens.clone(),
            sessions: fake.clone(),
            background: bench.clone(),
        },
        for_agents: ResumesForAgents::new(AgentResumeParts {
            resumes: resumes.clone(),
            sessions: fake.clone(),
            workflows: fake.clone(),
            owners: fake.clone(),
            app: fake.clone(),
            timers: bench.timers.clone(),
            background: bench.clone(),
        }),
        opens,
        resumes,
        terminals,
        fake,
    }
}

const fn acceptance_name(acceptance: ResumeAcceptance) -> &'static str {
    match acceptance {
        ResumeAcceptance::Live => "live",
        ResumeAcceptance::Resuming => "resuming",
    }
}

const fn outcome_name(outcome: OpenResumeOutcome) -> &'static str {
    match outcome {
        OpenResumeOutcome::NotEligible => "not-eligible",
        OpenResumeOutcome::Live => "live",
        OpenResumeOutcome::Starting => "starting",
    }
}

fn asked_options(fake: &Rc<FakeApp>, asked: &Value) -> ResumeOptions {
    let text = |name: &str| asked[name].as_str().map(str::to_owned);
    let mut options = ResumeOptions {
        project_id: text("project"),
        resume_prompt: text("prompt"),
        start_path: serde_json::from_value(asked["path"].clone()).unwrap(),
        ..ResumeOptions::default()
    };
    if asked["hooks"] == true {
        let (accepts, fails, nothing) = (fake.clone(), fake.clone(), fake.clone());
        options.on_accepted = Some(Rc::new(move |acceptance| {
            accepts
                .ask("accepted", json!([acceptance_name(acceptance)]))
                .map(drop)
        }));
        options.on_failed = Some(Rc::new(move |step, error, task| {
            fails
                .ask("failed", json!([step.as_str(), error.to_string(), task.id]))
                .map(drop)
        }));
        options.on_nothing_started = Some(Rc::new(move |reason| {
            let reason = match reason {
                ResumeWithoutStart::Live => "live",
                ResumeWithoutStart::StartFailed => "start_failed",
            };
            nothing.ask("nothing-started", json!([reason])).map(drop)
        }));
    }
    if asked["plain"] == true {
        let (asks, declines) = (fake.clone(), fake.clone());
        options.plain = Some(PlainResume {
            still_eligible: Rc::new(move |task| {
                let answer = asks.ask("eligible", json!([task.id]))?;
                Ok(answer.as_bool().unwrap_or(true))
            }),
            on_declined: Rc::new(move || declines.ask("declined", json!([])).map(drop)),
        });
    }
    options
}

pub(super) fn held_message(task_id: &str, message: &str) -> HoldTaskMessage {
    HoldTaskMessage {
        project_id: "p".to_owned(),
        task_id: task_id.to_owned(),
        message: message.to_owned(),
        ..HoldTaskMessage::default()
    }
}

fn hold(app: &App, task_id: &str, message: &str) -> HoldOutcome {
    let held = &app.resumes.held;
    held.hold(&held_message(task_id, message), None).unwrap()
}

/// Writes down how a start that goes on by itself ended.
fn note_end(bench: &Rc<Bench>, settled: LocalBoxFuture<'static, Result<(), Failure>>) {
    use kangentic_workflows::agent::agent_app::Background as _;
    let log = bench.clone();
    bench.spawn(Box::pin(async move {
        log.log(match settled.await {
            Ok(()) => json!(["settled"]),
            Err(error) => json!(["settled", error.to_string()]),
        });
    }));
}

fn open(app: &App, values: &Values<'_>) -> Answer {
    let asked: Value = values.get(1);
    let tells = app.fake.clone();
    let options = ResumeOnOpenOptions {
        start_path: serde_json::from_value(asked["path"].clone()).unwrap(),
        on_decided: (asked["hooks"] == true).then(|| {
            Box::new(move |outcome| {
                tells
                    .ask("decided", json!([outcome_name(outcome)]))
                    .map(drop)
            }) as _
        }),
    };
    let opened = app
        .opens
        .resume(&values.text(0), asked["project"].as_str(), options);
    Answer::later(async move { Ok(json!(outcome_name(opened.await))) })
}

fn agent(app: &App, values: &Values<'_>) -> Answer {
    let (task_id, caller, message): (String, Option<String>, Option<String>) =
        (values.text(0), values.get(1), values.get(2));
    let (for_agents, held) = (app.for_agents.clone(), app.resumes.held.clone());
    Answer::later(async move {
        let input = ResumeForAgent {
            project_id: "p",
            task_id: &task_id,
            caller_session_id: caller.as_deref(),
            hold_message: message.map(|message| {
                let message = held_message(&task_id, &message);
                Box::new(move || held.hold(&message, None).unwrap()) as _
            }),
        };
        Ok(json!(for_agents.resume(input).await?))
    })
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let now = |answer: Value| Answer::Now(Ok(answer));
    let bench = app.fake.bench.clone();
    match method {
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "execute" => app.fake.execute(&values.text(0), &values.text(1)),
        "close" => app.fake.close(&values.text(0)),
        "rows" => return now(app.fake.rows(&values.text(0), &values.text(1))),
        "refusal" => {
            let refusal = app
                .resumes
                .refusal_before_lock(&values.text(0), &values.text(1));
            return now(json!(refusal));
        }
        "entered" => {
            let task = {
                let database = Databases::get(&*app.fake, "p").unwrap();
                TaskRepository::new(&database, &*bench)
                    .get_by_id("t")
                    .unwrap()
                    .unwrap()
            };
            let entered = app.resumes.entered_while_paused("p", &task).unwrap();
            return now(entered.map_or(
                Value::Null,
                |entered| json!({ "fromSwimlaneId": entered.from_swimlane_id }),
            ));
        }
        "resume" => {
            let options = asked_options(&app.fake, &values.get(1));
            let resume = app.resumes.resume(&values.text(0), options);
            return Answer::later(
                async move { Ok(json!(resume.await?.map(|session| session.id))) },
            );
        }
        "call-off" => app.resumes.resumes.abort(&values.text(0)),
        "resuming" => return now(json!(app.resumes.resumes.is_in_flight(&values.text(0)))),
        "hold" => drop(hold(app, &values.text(0), &values.text(1))),
        "hand-over" => {
            let sent_to: Option<String> = values.get(1);
            let held = &app.resumes.held;
            held.hand_over("p", &values.text(0), sent_to.as_deref());
        }
        "keys-done" => {
            let heard = app.terminals.outcomes.borrow_mut()[values.get::<usize>(0)].take();
            let outcome = values.text(1);
            heard.unwrap()(&InjectionReport {
                session_id: "new".to_owned(),
                may_have_reached_agent: outcome != "cancelled",
                outcome: values.get(1),
                reason: None,
            });
        }
        "pastes" => return now(json!(app.terminals.pastes.take())),
        "recap" => app.resumes.recaps.mark(&values.text(0), RecapKind::Expired),
        "is-recap" => return now(json!(app.resumes.recaps.is_expired(&values.text(0)))),
        "open" => return open(app, values),
        "start" => {
            let (starts, task_id) = (app.starts.clone(), values.text(0));
            return Answer::later(async move {
                Ok(json!(match starts.start("p", &task_id).await? {
                    TaskStart::Live => "live",
                    TaskStart::Starting { settled } => {
                        note_end(&bench, settled);
                        "starting"
                    }
                }))
            });
        }
        "phone-open" => {
            let (starts, task_id) = (app.starts.clone(), values.text(0));
            return Answer::later(async move {
                Ok(json!(match starts.open("p", &task_id).await {
                    TaskOpen::NotEligible => "not-eligible",
                    TaskOpen::Live => "live",
                    TaskOpen::Starting { settled } => {
                        note_end(
                            &bench,
                            Box::pin(async move {
                                settled.await;
                                Ok(())
                            }),
                        );
                        "starting"
                    }
                }))
            });
        }
        "agent" => return agent(app, values),
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn says_why_a_task_has_no_resume() {
    replay("resume-refusals", app, call);
}

#[test]
fn plans_a_resume_under_the_lock_of_its_task() {
    replay("resume-plans", app, call);
}

#[test]
fn says_to_the_agent_what_it_is_owed() {
    replay("resume-openings", app, call);
}

#[test]
fn makes_the_start_that_an_entry_while_paused_did_not_make() {
    replay("resume-entries", app, call);
    replay("newer/resume-entries-on-boards", app, call);
}

#[test]
fn sends_nothing_in_a_plain_resume() {
    replay("plain-resumes", app, call);
}

#[test]
fn lifts_an_idle_pause_when_the_task_is_opened() {
    replay("resumes-on-open", app, call);
}

#[test]
fn starts_an_agent_for_a_phone() {
    replay("session-starts", app, call);
}

#[test]
fn resumes_a_task_for_an_agent() {
    replay("resumes-for-agents", app, call);
}
