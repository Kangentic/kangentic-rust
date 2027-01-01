//! A project's Stop script: after a pause for being idle, and before a task's processes are ended for good.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, select};
use kangentic_database::Stamps;
use kangentic_pty_output::process_tag::reap::TaskProbe;
use kangentic_pty_output::process_tag::tag::TASK_PROCESS_TAG_ENV;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AppConfig, AutomationRunFailure, Project, StopScriptFailedEvent, StopScriptFailure,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::Settings;
use kangentic_workflows::app::Projects;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::bench::{Answer, Bench, Values, replay};
use super::held::Lines;
use super::messages::TestDatabases;
use super::runs::{Parts, Replies, query, whole};
use super::terminal::SessionMembers;
use super::{cases, messages};
use crate::FailureWindow;
use crate::app::{AppState, Failure};
use crate::runner::abort::{AbortController, AbortSignal};
use crate::runner::started::timer_delay;
use crate::stop_script::parked::{
    ParkedStopDeps, ParkedStopResult, ParkedStopTarget, ParkedTaskFacts, stop_parked_task,
    stopped_processes_message,
};
use crate::stop_script::run::{RunStopScript, StopScriptOutcome, classify_stop_script_error};
use crate::stop_script::{
    ProbedTask, ScriptRun, StopScriptHost, StopScriptParts, StopScripts, TerminalStopTask,
};

fn outcome_json(outcome: &StopScriptOutcome) -> Value {
    match outcome {
        StopScriptOutcome::Ok => json!({ "status": "ok" }),
        StopScriptOutcome::Aborted => json!({ "status": "aborted" }),
        StopScriptOutcome::Failed(failure) => json!({ "status": "failed", "failure": failure }),
    }
}

fn outcome_of(value: &Value) -> StopScriptOutcome {
    match value["status"].as_str().unwrap() {
        "ok" => StopScriptOutcome::Ok,
        "aborted" => StopScriptOutcome::Aborted,
        _ => StopScriptOutcome::Failed(serde_json::from_value(value["failure"].clone()).unwrap()),
    }
}

#[test]
fn a_failed_script_is_told_in_a_few_words() {
    for case in cases("stop-script-error") {
        let outcome = classify_stop_script_error(
            &case.argument::<String>(0),
            case.argument(1),
            case.argument(2),
        );
        case.assert_returns(&outcome_json(&outcome));
    }
}

#[test]
fn the_next_agent_reads_what_was_stopped() {
    for case in cases("stopped-processes") {
        let labels: Vec<String> = case.argument(0);
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        case.assert_returns(&stopped_processes_message(
            &labels,
            &case.argument::<String>(1),
        ));
    }
}

/// What the decision is told.
#[derive(Deserialize)]
#[serde(default)]
struct Told {
    #[serde(deserialize_with = "maybe_null")]
    script: Option<String>,
    off: bool,
    quits: RefCell<VecDeque<bool>>,
    parked: RefCell<VecDeque<Option<GivenFacts>>>,
    running: bool,
    pages: usize,
    probes: RefCell<VecDeque<Option<TaskProbe>>>,
    outcome: Value,
}

/// A missing one is the default, and `null` is none.
fn maybe_null<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GivenFacts {
    title: String,
    worktree_path: Option<String>,
}

const SCRIPT: &str = "npm run stop";

impl Default for Told {
    fn default() -> Self {
        let probe = |processes: Value| {
            let probe = json!({ "taskId": "task", "processes": processes, "connected": false });
            Some(serde_json::from_value(probe).unwrap())
        };
        let server = json!([{ "pid": 501, "startKey": "k-501", "label": "node (vite)" }]);
        Self {
            script: Some(SCRIPT.to_owned()),
            off: false,
            quits: RefCell::new([false].into()),
            parked: RefCell::new(
                [Some(GivenFacts {
                    title: "Fix login".to_owned(),
                    worktree_path: Some("/repo/.kangentic/worktrees/t1".to_owned()),
                })]
                .into(),
            ),
            running: false,
            pages: 0,
            probes: RefCell::new([probe(server), probe(json!([]))].into()),
            outcome: json!({ "status": "ok" }),
        }
    }
}

/// One after the other, and the last one stays.
fn next<Item: Clone>(items: &RefCell<VecDeque<Item>>) -> Item {
    let mut items = items.borrow_mut();
    if items.len() > 1 {
        items.pop_front().unwrap()
    } else {
        items[0].clone()
    }
}

struct Decision(Rc<Bench>, Told);

impl ParkedStopDeps for Decision {
    fn script_of(&self, _: &str) -> Option<String> {
        self.1.script.clone()
    }

    fn is_stopping_enabled(&self) -> bool {
        !self.1.off
    }

    fn is_shutting_down(&self) -> bool {
        next(&self.1.quits)
    }

    fn parked_task(&self, _: &ParkedStopTarget) -> Result<Option<ParkedTaskFacts>, Failure> {
        Ok(next(&self.1.parked).map(|facts| ParkedTaskFacts {
            title: facts.title,
            worktree_path: facts.worktree_path,
        }))
    }

    fn is_script_running(&self, _: &str) -> bool {
        self.1.running
    }

    fn probe<'a>(
        &'a self,
        target: &'a ParkedStopTarget,
        worktree_path: Option<&'a str>,
        connections: bool,
    ) -> LocalBoxFuture<'a, Result<Option<TaskProbe>, Failure>> {
        self.0.log(json!([
            "probe",
            target.project_path,
            worktree_path,
            connections
        ]));
        Box::pin(async { Ok(next(&self.1.probes)) })
    }

    fn close_offscreen_pages(&self, _: &str) -> usize {
        self.0.log(json!(["close pages"]));
        self.1.pages
    }

    fn folder_of<'a>(
        &'a self,
        target: &'a ParkedStopTarget,
        worktree_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, String> {
        Box::pin(async move { worktree_path.unwrap_or(&target.project_path).to_owned() })
    }

    fn run_script(
        &self,
        task_id: &str,
        script: String,
        folder: String,
    ) -> LocalBoxFuture<'static, StopScriptOutcome> {
        self.0.log(json!(["script", task_id, script, folder]));
        let outcome = outcome_of(&self.1.outcome);
        Box::pin(async { outcome })
    }

    fn hold_message(&self, target: &ParkedStopTarget, message: String) -> Result<(), Failure> {
        self.0.log(json!(["hold", target.task_id, message]));
        Ok(())
    }

    fn report_failure(
        &self,
        target: &ParkedStopTarget,
        task_title: &str,
        failure: StopScriptFailure,
    ) {
        self.0
            .log(json!(["failure", target.task_id, task_title, failure]));
    }

    fn wait(&self, milliseconds: f64) -> LocalBoxFuture<'static, ()> {
        self.0.log(json!(["wait", whole(milliseconds)]));
        let (sender, over) = oneshot::channel();
        self.0
            .timers
            .after(timer_delay(milliseconds), move || _ = sender.send(()));
        Box::pin(async move { over.await.unwrap() })
    }

    fn now(&self) -> String {
        self.0.now()
    }
}

const fn result_name(result: ParkedStopResult) -> &'static str {
    match result {
        ParkedStopResult::Skipped => "skipped",
        ParkedStopResult::NotPaused => "not-paused",
        ParkedStopResult::AlreadyRunning => "already-running",
        ParkedStopResult::NothingRunning => "nothing-running",
        ParkedStopResult::Unknown => "unknown",
        ParkedStopResult::HeldOff => "held-off",
        ParkedStopResult::Stopped => "stopped",
        ParkedStopResult::NoEffect => "no-effect",
        ParkedStopResult::Failed => "failed",
    }
}

#[test]
fn what_an_idle_task_left_running_is_stopped() {
    replay(
        "parked-stop",
        |bench, told| Rc::new(Decision(bench.clone(), told)),
        |decision, _, _| {
            let decision = decision.clone();
            Answer::later(async move {
                let target = ParkedStopTarget {
                    project_id: "project".to_owned(),
                    project_path: "/repo".to_owned(),
                    task_id: "task".to_owned(),
                };
                let result = stop_parked_task(&*decision, &target).await?;
                Ok(json!(result_name(result)))
            })
        },
    );
}

#[derive(Deserialize)]
#[serde(default)]
struct World {
    replies: Replies,
    sessions: BTreeMap<String, SessionMembers>,
    sql: Vec<String>,
    #[serde(deserialize_with = "maybe_null")]
    script: Option<String>,
    off: bool,
    folders: Vec<String>,
    projects: Option<Vec<(String, String)>>,
}

impl Default for World {
    fn default() -> Self {
        Self {
            replies: Replies::default(),
            sessions: BTreeMap::default(),
            sql: Vec::new(),
            script: Some(SCRIPT.to_owned()),
            off: false,
            folders: Vec::new(),
            projects: None,
        }
    }
}

type ScriptEnd = oneshot::Sender<Result<(), Failure>>;

/// The computer, its projects and the window.
struct Host {
    bench: Rc<Bench>,
    parts: Parts,
    script: Option<String>,
    folders: Vec<String>,
    config: Rc<AppConfig>,
    scripts: RefCell<Vec<Option<ScriptEnd>>>,
    is_window_gone: Cell<bool>,
    is_list_broken: Cell<bool>,
    projects: Vec<Project>,
    is_shutting_down: Cell<bool>,
}

impl StopScriptHost for Host {
    fn stop_script(&self, _: &str) -> Option<String> {
        self.script.clone()
    }

    /// `spawnWithAbort`, which another task ports.
    fn run_script(&self, run: ScriptRun) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let is_tagged = run.env.contains_key(TASK_PROCESS_TAG_ENV);
        self.bench
            .log(json!(["script", run.command, run.folder, is_tagged]));
        let (sender, ended) = oneshot::channel();
        self.scripts.borrow_mut().push(Some(sender));
        let time_is_up = AbortController::new();
        let time = time_is_up.clone();
        self.bench
            .timers
            .after(timer_delay(run.timeout_ms), move || time.abort());
        let bench = self.bench.clone();
        Box::pin(async move {
            let stopped = AbortSignal::any(&[&run.signal, time_is_up.signal()]);
            let stop = Box::pin(stopped.aborted());
            if let futures_util::future::Either::Left((result, _)) = select(ended, stop).await {
                return result.unwrap();
            }
            bench.log(json!(["script stopped"]));
            let why = if time_is_up.signal().is_aborted() {
                format!("timeout after {}ms", run.timeout_ms)
            } else {
                "external abort".to_owned()
            };
            Err(format!("{} aborted ({why}) (child process killed)", run.label).into())
        })
    }

    fn folder_exists(&self, folder: &str) -> LocalBoxFuture<'static, bool> {
        let is_there = self.folders.iter().any(|there| there == folder);
        Box::pin(async move { is_there })
    }

    fn probe(
        &self,
        project_path: &str,
        tasks: Vec<ProbedTask>,
        connections: bool,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<TaskProbe>>, Failure>> {
        let tasks = tasks
            .into_iter()
            .map(|task| json!({ "id": task.id, "worktreePath": task.worktree_path }));
        let asked = [json!(project_path), tasks.collect(), json!(connections)];
        let answer = self.parts.ask("probe", asked, None);
        Box::pin(async move { Ok(serde_json::from_value(answer.await?)?) })
    }

    fn close_offscreen_pages(&self, _: &str) -> usize {
        0
    }
}

impl AppState for Host {
    fn is_shutting_down(&self) -> bool {
        self.is_shutting_down.get()
    }
}

impl Settings for Host {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        self.global()
    }

    fn global(&self) -> Rc<AppConfig> {
        self.config.clone()
    }

    fn default_base_branch(&self, _: &str) -> String {
        "main".to_owned()
    }
}

fn project(id: &str) -> Project {
    project_at(id, "/repo")
}

fn project_at(id: &str, path: &str) -> Project {
    serde_json::from_value(json!({
        "id": id, "name": "", "path": path, "github_url": null, "default_agent": "", "default_model": null,
        "default_effort": null, "group_id": null, "position": 0, "last_opened": "", "created_at": "",
    }))
    .unwrap()
}

fn closed() -> WorkflowError {
    WorkflowError::Refused("database closed".to_owned())
}

impl Projects for Host {
    fn list(&self) -> Result<Vec<Project>, WorkflowError> {
        if self.is_list_broken.get() {
            return Err(closed());
        }
        Ok(self.projects.clone())
    }

    fn list_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        Ok(Vec::new())
    }

    fn get(&self, project_id: &str) -> Result<Option<Project>, WorkflowError> {
        match project_id {
            "broken" => Err(closed()),
            "gone" => Ok(None),
            id => Ok(Some(project(id))),
        }
    }

    fn is_hidden(&self, _: &str) -> Result<bool, WorkflowError> {
        Ok(false)
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>, WorkflowError> {
        self.list()
    }

    fn context_path(&self, project_id: &str) -> Result<Option<String>, WorkflowError> {
        Ok(self.get(project_id)?.map(|project| project.path))
    }
}

impl FailureWindow for Host {
    fn is_destroyed(&self) -> bool {
        self.is_window_gone.get()
    }

    fn automation_run_failed(&self, _: &AutomationRunFailure) {}

    fn stop_script_failed(&self, event: &StopScriptFailedEvent) {
        self.bench.log(json!(["window", event]));
    }
}

#[derive(Deserialize)]
struct GivenTask {
    id: String,
    worktree_path: Option<String>,
    title: Option<String>,
}

struct App {
    messages: messages::App,
    host: Rc<Host>,
    scripts: Rc<StopScripts>,
    controllers: RefCell<Vec<AbortController>>,
}

impl App {
    fn new(bench: &Rc<Bench>, world: World) -> Self {
        let messages = messages::App::new(
            bench,
            messages::World {
                replies: world.replies,
                sessions: world.sessions,
                sql: world.sql,
            },
        );
        let host = Rc::new(Host {
            bench: bench.clone(),
            parts: messages.terminal.parts.clone(),
            script: world.script,
            folders: world.folders,
            config: Rc::new(AppConfig {
                stop_leftover_processes: !world.off,
                ..AppConfig::default()
            }),
            scripts: RefCell::default(),
            is_window_gone: Cell::default(),
            is_list_broken: Cell::default(),
            projects: match world.projects {
                Some(projects) => projects
                    .iter()
                    .map(|(id, path)| project_at(id, path))
                    .collect(),
                None => vec![project("project")],
            },
            is_shutting_down: Cell::default(),
        });
        let scripts = StopScripts::new(StopScriptParts {
            host: host.clone(),
            state: host.clone(),
            databases: Rc::new(TestDatabases(messages.database.clone())),
            settings: host.clone(),
            projects: host.clone(),
            window: host.clone(),
            held: messages.held.clone(),
            timers: bench.timers.clone(),
            background: bench.clone(),
        });
        Self {
            messages,
            host,
            scripts,
            controllers: RefCell::default(),
        }
    }

    fn signal(&self, is_move: bool) -> Option<AbortSignal> {
        let controller = is_move.then(AbortController::new)?;
        let signal = controller.signal().clone();
        self.controllers.borrow_mut().push(controller);
        Some(signal)
    }

    fn end_script(&self, index: usize, result: Result<(), Failure>) {
        if let Some(script) = self.host.scripts.borrow_mut()[index].take() {
            // One that was stopped has nobody who listens.
            _ = script.send(result);
        }
    }

    fn reap(&self, values: &Values<'_>) -> Answer {
        let tasks = values.get::<Vec<GivenTask>>(1).into_iter();
        let tasks = tasks.map(|task| TerminalStopTask {
            id: task.id,
            worktree_path: task.worktree_path,
            title: task.title,
        });
        let (path, tasks) = (values.get::<Option<String>>(0), tasks.collect::<Vec<_>>());
        let (scripts, signal) = (self.scripts.clone(), self.signal(values.get(2)));
        Answer::later(async move {
            scripts
                .stop_before_reap(path.as_deref(), &tasks, signal.as_ref())
                .await;
            Ok(Value::Null)
        })
    }

    fn call(&self, method: &str, values: &Values<'_>) -> Answer {
        match method {
            "paused" => self.scripts.start_parked(&values.text(1), &values.text(0)),
            "look" => (0..values.get::<u32>(0)).for_each(|_| self.scripts.tick_held_off()),
            "reap" => return self.reap(values),
            "run" => {
                let run = self.scripts.runs.run(RunStopScript {
                    task_id: values.text(0),
                    script: "stop".to_owned(),
                    folder: "/repo".to_owned(),
                    timeout_ms: values.get(1),
                    signal: self.signal(values.get(2)),
                });
                return Answer::later(async move { Ok(outcome_json(&run.await)) });
            }
            "running" => {
                return Answer::Now(Ok(json!(self.scripts.runs.is_running(&values.text(0)))));
            }
            "abort" => {
                let controller = self.controllers.borrow()[values.get::<usize>(0)].clone();
                controller.abort();
            }
            "ends" => {
                let (code, stdout, stderr) = (values.get::<i64>(1), values.text(2), values.text(3));
                let printed = [js::trim(&stderr), js::trim(&stdout)];
                let printed = printed.into_iter().find(|text| !text.is_empty());
                let said = printed.unwrap_or_default();
                let error = format!("stop script exited with code {code}: {said}");
                let result = if code == 0 { Ok(()) } else { Err(error.into()) };
                self.end_script(values.get(0), result);
            }
            "fails" => self.end_script(values.get(0), Err(values.text(1).into())),
            "window-gone" => self.host.is_window_gone.set(values.get(0)),
            "list-breaks" => self.host.is_list_broken.set(true),
            "quit" => self.host.is_shutting_down.set(true),
            "sql" => self
                .messages
                .database
                .execute_batch(&values.text(0))
                .unwrap(),
            "held" => {
                let sql =
                    "SELECT task_id, message, status FROM session_messages_sent ORDER BY rowid";
                return Answer::Now(Ok(query(&self.messages.database, sql)));
            }
            other => panic!("no method {other}"),
        }
        Answer::Nothing
    }
}

#[test]
fn the_script_runs_after_a_pause_and_before_a_reap() {
    replay("stop-scripts", App::new, App::call);
}

/// Why an agent is not told what was stopped for it can be read in the log.
#[test]
fn says_that_a_message_of_what_was_stopped_could_not_be_held() {
    kangentic_port_fixtures::keep_every_line();
    let lines = Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    let app = App::new(&Bench::new(), World::default());
    let target = ParkedStopTarget {
        project_id: "project".to_owned(),
        project_path: "/repo".to_owned(),
        task_id: "gone".to_owned(),
    };
    ParkedStopDeps::hold_message(&*app.scripts, &target, "Stopped.".to_owned()).unwrap();
    assert!(lines.say("[STOP-SCRIPT] task gone: no message held: No task found for \"gone\"."));
}
