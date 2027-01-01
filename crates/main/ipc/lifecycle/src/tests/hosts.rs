//! `fixtures/record/hosts.ts`

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, place_from_stored};
use kangentic_db_repositories::RemoteCommandTerminalRecord;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::hosting::program_update::{
    HeldRemoteSession, HeldSessionKind, Restartability, SessionsByProject, SuspendOutcome,
};
use kangentic_remote_hosts::sessions::remote_launch::{LaunchAgent, RemoteLaunch};
use kangentic_remote_link::protocol::messages::HelperSessionRecord;
use kangentic_shared_types::{Project, Session, SpawnRemote, SpawnSessionInput, StoredCliTarget};
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::runtime::Runtime;

use super::bench::{Answer, Bench, Values, replay};
use super::fake_disk::FakeDisk;
use super::task_cleanup::asks_disk;
use super::task_git::GitWorld;
use super::terminals::{Events, FakeAgents, history_of};
use super::world::FakeApp;
use crate::agents::program_update_sessions::{
    EndedRestart, EndedTerminal, HostedSessions, PendingWork, ProgramUpdateSessions, RestartEnd,
    SessionRestarts, StillEligible, SystemPause, TerminalEnd,
};
use crate::agents::resume_miss::{FailedResume, LaunchOutputs, ResumeMissOutcome, ResumeMisses};
use crate::app::{AgentSessionReport, Failure};
use crate::command_terminals::remote_command_terminals::{
    RemoteCommandTerminalParts, RemoteCommandTerminals, TerminalHosts, TerminalLaunch,
    TerminalSessions,
};

const TASK: &str = "task-1234567890";

impl FakeApp {
    fn host_answer(
        &self,
        name: &str,
        values: Value,
    ) -> impl Future<Output = Result<Value, HostError>> + 'static {
        let answer = self.later(name, values);
        async {
            answer
                .await
                .map_err(|error| HostError::new(error.to_string()))
        }
    }

    fn is(&self, name: &str, values: Value) -> bool {
        self.tell::<Option<bool>>(name, values).unwrap_or_default()
    }
}

impl LaunchOutputs for FakeApp {
    fn is_conversation_missing(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let class = self.later("output-class", json!([session_id]));
        Box::pin(class.map(|class| Ok(class? == json!("conversation_missing"))))
    }
}

#[derive(Deserialize)]
struct Launch {
    target: StoredCliTarget,
    remote: SpawnRemote,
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
        let sessions = self.host_answer("snapshot", json!([host_id]));
        Box::pin(async {
            let sessions: Option<_> = serde_json::from_value(sessions.await?).unwrap();
            Ok(sessions.unwrap_or_default())
        })
    }

    fn resolve_launch<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
        agent: LaunchAgent<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<RemoteLaunch>, HostError>> {
        let question = json!([project_path, cwd, agent.display_name, agent.remote_cli_name]);
        let launch = self.host_answer("resolve-launch", question);
        Box::pin(async {
            let launch: Option<Launch> = serde_json::from_value(launch.await?).unwrap();
            Ok(launch.map(|launch| RemoteLaunch {
                target: CliTarget::new(place_from_stored(&launch.target).unwrap(), "claude"),
                remote: launch.remote,
            }))
        })
    }
}

impl TerminalSessions for FakeApp {
    fn adopt_remote_session(
        &self,
        request: SpawnRequest,
    ) -> LocalBoxFuture<'static, Result<Option<Session>, Failure>> {
        let mut input = json!(request.input);
        input["parser"] = json!(request.agent.unwrap().name());
        let session = self.later("adopt", json!([input]));
        Box::pin(session.map(|session| Ok(serde_json::from_value(session?).unwrap())))
    }

    fn rename_command_terminal(&self, session_id: &str, name: Option<&str>) {
        self.tell("rename", json!([session_id, name]))
    }

    fn set_command_terminal_label(&self, session_id: &str, label: &str) {
        self.tell("label", json!([session_id, label]))
    }

    fn announce_agent_session_id(&self, report: AgentSessionReport<'_>) {
        let AgentSessionReport {
            session_id,
            task_id,
            project_id,
            agent_session_id,
        } = report;
        let report = json!([session_id, task_id, project_id, agent_session_id]);
        self.tell("agent-session-id", report)
    }
}

impl HostedSessions for FakeApp {
    fn live_on_host(&self, host_id: &str) -> Vec<String> {
        self.tell::<Option<_>>("live", json!([host_id]))
            .unwrap_or_default()
    }

    fn is_idle_at_safe_point(&self, session_id: &str) -> bool {
        self.tell::<Option<String>>("safe-point", json!([session_id]))
            .as_deref()
            == Some("idle")
    }

    fn read_pending_draft(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        let draft = self.later("draft", json!([session_id]));
        Box::pin(draft.map(|draft| Ok(serde_json::from_value(draft?).unwrap())))
    }
}

impl PendingWork for FakeApp {
    fn has_held_message(&self, session_id: &str, task_id: Option<&str>) -> bool {
        self.is("has-held", json!([session_id, task_id]))
    }

    fn has_message(&self, task_id: &str) -> bool {
        self.is("has-message", json!([task_id]))
    }

    fn has_keystrokes(&self, task_id: &str) -> bool {
        self.is("has-keystrokes", json!([task_id]))
    }

    fn has_move_follow_up(&self, task_id: &str) -> bool {
        self.is("has-follow-up", json!([task_id]))
    }

    fn has_turn_end_group(&self, task_id: &str) -> bool {
        self.is("has-group", json!([task_id]))
    }

    fn starting(&self) -> Vec<String> {
        self.quiet("starting", "").unwrap_or_default()
    }

    fn is_under_recovery(&self, task_id: &str) -> bool {
        self.is("under-recovery", json!([task_id]))
    }
}

struct Restart(Rc<FakeApp>, Option<String>);

impl EndedRestart for Restart {
    fn account_id(&self) -> Option<String> {
        self.1.clone()
    }

    fn start_again(
        &self,
        account_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let changes = account_id.map(|account_id| ("accountId".to_owned(), json!(account_id)));
        let changes: Map<_, _> = changes.into_iter().collect();
        self.0.done("start-again", json!([changes]))
    }

    fn give_up(&self) {
        self.0.tell("give-up", json!([]))
    }
}

struct Restarts(Rc<FakeApp>);

impl SessionRestarts for Restarts {
    fn pause_task(
        &self,
        pause: SystemPause,
    ) -> LocalBoxFuture<'static, Result<SuspendOutcome, Failure>> {
        let SystemPause {
            task_id,
            project_id,
            still_eligible,
        } = pause;
        let fake = self.0.clone();
        let pausing = fake.later("pause", json!([task_id, project_id, "system"]));
        Box::pin(async move {
            pausing.await?;
            let Some(live) = fake.quiet::<String>("live-of-task", &task_id) else {
                return Ok(SuspendOutcome::NotLive);
            };
            Ok(if still_eligible(&session(&live))? {
                SuspendOutcome::Paused
            } else {
                SuspendOutcome::Declined
            })
        })
    }

    fn restartability(&self, session_id: &str) -> Restartability {
        self.0.tell("restartability", json!([session_id]))
    }

    fn end_for_restart(
        &self,
        session_id: &str,
        still_eligible: StillEligible,
    ) -> Result<RestartEnd, Failure> {
        let ended: Value = self.0.tell("end-for-restart", json!([session_id]));
        match ended.as_str() {
            Some("failed") => return Ok(RestartEnd::Failed),
            Some(_) => return Ok(RestartEnd::Deferred),
            None => {}
        }
        if !still_eligible()? {
            return Ok(RestartEnd::Deferred);
        }
        let account_id = ended["accountId"].as_str().map(str::to_owned);
        Ok(RestartEnd::Ended(Rc::new(Restart(
            self.0.clone(),
            account_id,
        ))))
    }

    fn end_design_agent(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.0.done("end-design-agent", json!([session_id]))
    }

    fn resume_sessions(
        &self,
        sessions: SessionsByProject,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.0.done("resume-sessions", json!([sessions]))
    }
}

fn session(id: &str) -> Session {
    let session = json!({
        "id": id, "taskId": format!("task-of-{id}"), "projectId": "p", "pid": 1, "status": "running", "shell": "bash",
        "cwd": "/p", "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null, "accountId": null,
    });
    serde_json::from_value(session).unwrap()
}

struct Hosts {
    fake: Rc<FakeApp>,
    runtime: Rc<Runtime>,
    misses: ResumeMisses,
    terminals: Rc<RemoteCommandTerminals>,
    started: RefCell<HashMap<String, Option<TerminalLaunch>>>,
    updates: ProgramUpdateSessions,
    ended: RefCell<Option<EndedTerminal>>,
}

fn app(bench: &Rc<Bench>, world: GitWorld) -> Hosts {
    let (fake, disk): (_, Arc<FakeDisk>) = world.into_app(bench);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let agents = Rc::new(FakeAgents(fake.clone()));
    Hosts {
        runtime: Rc::new(runtime),
        misses: ResumeMisses {
            sessions: fake.clone(),
            outputs: fake.clone(),
            agents: agents.clone(),
            repos: fake.repos(),
            locks: fake.clone(),
            disk: SessionDisk {
                files: disk,
                platform: Platform::Linux,
            },
            reports: fake.clone(),
        },
        terminals: RemoteCommandTerminals::new(RemoteCommandTerminalParts {
            repos: fake.repos(),
            hosts: fake.clone(),
            sessions: fake.clone(),
            agents,
            history: history_of(&fake, Rc::new(Events::default())),
            app: fake.clone(),
            reports: fake.clone(),
            background: bench.clone(),
            platform: Platform::Linux,
        }),
        started: RefCell::default(),
        updates: ProgramUpdateSessions {
            sessions: fake.clone(),
            work: fake.clone(),
            restarts: Rc::new(Restarts(fake.clone())),
        },
        ended: RefCell::default(),
        fake,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Held {
    session_id: String,
    task_id: Option<String>,
    project_id: String,
    kind: HeldSessionKind,
}

fn held(values: &Values<'_>) -> HeldRemoteSession {
    let held: Held = values.get(0);
    HeldRemoteSession {
        session_id: held.session_id,
        task_id: held.task_id,
        project_id: held.project_id,
        kind: held.kind,
    }
}

const fn kind_name(kind: HeldSessionKind) -> &'static str {
    match kind {
        HeldSessionKind::Task => "task",
        HeldSessionKind::CommandTerminal => "command-terminal",
        HeldSessionKind::Workflow => "workflow",
        HeldSessionKind::Shell => "shell",
    }
}

fn of_updates(app: &Hosts, method: &str, values: &Values<'_>) -> Answer {
    let (fake, updates) = (&app.fake, &app.updates);
    let asked = fake.clone();
    let still_eligible: StillEligible =
        Rc::new(move || Ok(asked.ask("still-eligible", json!([]))? == json!(true)));
    let done = |work: LocalBoxFuture<'static, Result<(), Failure>>| {
        Answer::later(work.map(|ended| ended.map(|()| Value::Null)))
    };
    Answer::Now(Ok(match method {
        "held" => {
            let held = updates.held_sessions(&values.text(0)).into_iter();
            let held = held.map(|held| {
                json!({
                    "sessionId": held.session_id, "taskId": held.task_id, "projectId": held.project_id,
                    "kind": kind_name(held.kind),
                })
            });
            held.collect()
        }
        "is-safe" => json!(updates.is_at_safe_point(&held(values))),
        "is-starting" => json!(updates.has_start_in_flight()),
        "has-draft" => {
            let draft = updates.has_fresh_draft(&values.text(0));
            return Answer::later(draft.map(|draft| Ok(json!(draft?))));
        }
        "suspend" => {
            let suspended = updates.suspend_task(&held(values), still_eligible);
            return Answer::later(suspended.map(|outcome| {
                Ok(json!(match outcome? {
                    SuspendOutcome::Paused => "paused",
                    SuspendOutcome::NotLive => "not-live",
                    SuspendOutcome::Declined => "declined",
                }))
            }));
        }
        "can-restart" => json!(match updates.terminal_restartability(&held(values)) {
            Restartability::Restart => "restart",
            Restartability::Unused => "unused",
            Restartability::Unresumable => "unresumable",
        }),
        "end-unused" => {
            updates.end_unused_terminal(&held(values));
            return Answer::Nothing;
        }
        "end-shell" => return done(updates.end_shell(&held(values))),
        "end-for-update" => {
            let ended = updates.end_terminal(&held(values), still_eligible);
            return Answer::Now(ended.map(|ended| {
                json!(match ended {
                    TerminalEnd::Ended(terminal) => {
                        app.ended.replace(Some(terminal));
                        "ended"
                    }
                    TerminalEnd::Deferred => "deferred",
                    TerminalEnd::Failed => "failed",
                })
            }));
        }
        "start-again" => return done(app.ended.borrow().as_ref().unwrap().start_again()),
        "give-up" => {
            app.ended.borrow().as_ref().unwrap().give_up();
            return Answer::Nothing;
        }
        "resume-all" => {
            let projects: Vec<(String, IndexSet<String>)> = values.get(0);
            return done(updates.resume_tasks(projects.into_iter().collect::<IndexMap<_, _>>()));
        }
        _ => panic!("no method {method}"),
    }))
}

fn mark_miss(app: &Hosts, values: &Values<'_>) -> Answer {
    let (session_id, project_id) = (values.text(0), values.text(1));
    let misses = app.misses.clone();
    let marking = async move {
        let failed = FailedResume {
            session_id: &session_id,
            task_id: TASK,
            project_id: &project_id,
        };
        Ok(json!(match misses.mark(failed).await {
            ResumeMissOutcome::Marked => "marked",
            ResumeMissOutcome::LeftUnmarked => "left_unmarked",
            ResumeMissOutcome::HostRetry => "host_retry",
            ResumeMissOutcome::NotAMiss => "not_a_miss",
        }))
    };
    Answer::Later(asks_disk(&app.runtime, Box::pin(marking)))
}

fn call(app: &Hosts, method: &str, values: &Values<'_>) -> Answer {
    let (fake, terminals) = (&app.fake, &app.terminals);
    let nothing_or = |ended: Result<(), Failure>| match ended {
        Ok(()) => Answer::Nothing,
        Err(error) => Answer::Now(Err(error)),
    };
    match method {
        "now" => fake.now_answers(&values.text(0), values.get(1)),
        "sql" => fake.execute(&values.text(0), &values.text(1)),
        "records" => {
            let query = "SELECT id, status, launch_failed_at, conversation_missing_at FROM sessions ORDER BY id";
            return Answer::Now(Ok(fake.rows("p", query)));
        }
        "rows" => {
            let query = "SELECT * FROM remote_command_terminals ORDER BY slot";
            return Answer::Now(Ok(fake.rows("p", query)));
        }
        "miss" => return mark_miss(app, values),
        "start" => {
            let input: SpawnSessionInput = values.get(0);
            return nothing_or(terminals.record(&input).map(|launch| {
                app.started
                    .borrow_mut()
                    .insert(input.id.unwrap_or_default(), launch);
            }));
        }
        "start-over" => drop(app.started.borrow_mut().remove(&values.text(0))),
        "is-launching" => return Answer::Now(Ok(json!(terminals.is_launching(&values.text(0))))),
        "list" => {
            let records = terminals.list(&values.text(0));
            let records = records.map(|records: Vec<RemoteCommandTerminalRecord>| json!(records));
            return Answer::Now(records);
        }
        "slots" => return Answer::Now(terminals.slots(&values.text(0)).map(|slots| json!(slots))),
        "conversation" => {
            let (project_id, session_id) = (values.text(0), values.text(1));
            return nothing_or(terminals.set_conversation(
                &project_id,
                &session_id,
                &values.text(2),
            ));
        }
        "end-terminal" => return nothing_or(terminals.end(&values.text(0), &values.text(1))),
        "settle-failed" => {
            let (terminals, project) = (terminals.clone(), values.get::<Project>(0));
            let session_id = values.text(1);
            return Answer::later(async move {
                terminals.settle_failed(&project, &session_id).await;
                Ok(Value::Null)
            });
        }
        "recover" => {
            let recovery = terminals.recover(&values.get(0));
            return Answer::later(recovery.map(|()| Ok(Value::Null)));
        }
        _ => return of_updates(app, method, values),
    }
    Answer::Nothing
}

#[test]
fn marks_a_resume_that_found_no_conversation() {
    replay("resume-misses", app, call);
}

#[test]
fn keeps_the_command_terminals_of_a_host() {
    replay("remote-command-terminals", app, call);
}

#[test]
fn stops_sessions_for_an_update_as_the_original() {
    replay("program-update-sessions", app, call);
}

/// Nobody has to wait for a recovery.
#[test]
fn recovers_when_nobody_waits() {
    let case = &super::cases("remote-command-terminals")[4];
    let bench = Bench::new();
    let terminals = app(&bench, case.argument(0)).terminals;
    let steps: Vec<Vec<Value>> = case.argument(1);
    let input = serde_json::from_value(steps[0][1].clone()).unwrap();
    drop(terminals.record(&input).unwrap());
    let project = serde_json::from_value(steps[2][1].clone()).unwrap();
    drop(terminals.recover(&project));
    bench.settle();
    let asked: Vec<Value> = bench
        .events()
        .iter()
        .map(|event| event[0].clone())
        .collect();
    assert_eq!(json!(asked), json!(["snapshot", "resolve-launch", "adopt"]));
}
