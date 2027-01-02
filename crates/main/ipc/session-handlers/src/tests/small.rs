//! `fixtures/record/small.ts`, without dictation.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_pty_sessions::events::{Events, ManagerEvent};
use kangentic_shared_types::{
    ActivityState, Number, PlanApproval, Session, SessionUsage, ShellPaneOwner,
    UsageDashboardStats, Workflow, WorkflowAgentStatus, WorkflowCanvasPosition,
    WorkflowDeleteFailure, WorkflowDeleteOptions, WorkflowDetail, WorkflowDraftLink,
    WorkflowFinishedTakeIn, WorkflowJoinCandidate, WorkflowListEntry, WorkflowPauseReport,
    WorkflowResumeReport, WorkflowSummary, WorkflowSupersession,
};
use kangentic_usage_stats::UsageStatsRequest;
use kangentic_workflows::{
    AgentGrid, ReleasedWorkflowTask, TaskOnBoard, ViewTaskInput, WorkflowError,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::typed;
use super::world::{FakeApp, World};
use crate::app::{Failure, Sessions};
use crate::shell_pane::{ShellPaneMessages, ShellStarts};
use crate::usage_stats::{DashboardStats, LiveUsage, UsageStatsMessages};
use crate::workflows::{
    WorkflowAgentNews, WorkflowMessages, WorkflowPlace, WorkflowRequests, follow_workflow_agents,
};

impl ShellStarts for FakeApp {
    fn start(
        &self,
        project_id: &str,
        owner: &ShellPaneOwner,
    ) -> LocalBoxFuture<'static, Result<Session, Failure>> {
        let started = self.later("start-shell", json!([project_id, owner]));
        Box::pin(async move { Ok(typed(started.await?)) })
    }
}

impl LiveUsage for FakeApp {
    fn sessions(&self) -> Vec<Session> {
        Sessions::list(self)
    }

    fn usage(&self, project_id: Option<&str>) -> IndexMap<String, SessionUsage> {
        self.tell("usage", project_id.into_iter().collect())
    }

    fn tool_call_count(&self, session_id: &str) -> Number {
        self.quiet("tool-calls", session_id).unwrap_or(Number::ZERO)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.quiet("agent-name", session_id)
    }
}

impl DashboardStats for FakeApp {
    fn read(
        &self,
        request: UsageStatsRequest,
    ) -> LocalBoxFuture<'_, Result<UsageDashboardStats, Failure>> {
        let UsageStatsRequest {
            scope,
            period,
            drill,
            custom_window,
            live_sessions,
        } = request;
        let read = self.later(
            "dashboard",
            json!([scope, period, drill, custom_window, live_sessions]),
        );
        Box::pin(async move { Ok(typed(read.await?)) })
    }
}

fn failed(error: Failure) -> WorkflowError {
    WorkflowError::App(error)
}

/// The fields of a task that a page sent.
fn sent(input: ViewTaskInput) -> Value {
    let mut fields = Map::new();
    let mut add = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            fields.insert(name.to_owned(), value);
        }
    };
    add("title", input.title.map(|title| json!(title)));
    add("description", input.description.map(|text| json!(text)));
    add("labels", input.labels.map(|labels| json!(labels)));
    add("priority", input.priority.map(|priority| json!(priority)));
    add("projectId", input.project_id.map(|id| json!(id)));
    fields.extend(input.run_settings);
    Value::Object(fields)
}

fn size(grid: AgentGrid) -> Value {
    let sides = [("cols", grid.cols), ("rows", grid.rows)];
    let known = sides
        .into_iter()
        .filter_map(|(name, side)| Some((name.to_owned(), json!(side?))));
    Value::Object(known.collect())
}

impl FakeApp {
    /// What a workflow function that begins with the workflow answers.
    fn flow<T: DeserializeOwned>(
        &self,
        name: &str,
        place: WorkflowPlace<'_>,
        more: Value,
    ) -> Result<T, WorkflowError> {
        self.ask(name, at(place, more)).map(typed).map_err(failed)
    }

    fn later_flow<T: DeserializeOwned>(
        &self,
        name: &str,
        values: Value,
    ) -> LocalBoxFuture<'static, Result<T, WorkflowError>> {
        let answer = self.later(name, values);
        Box::pin(async move { answer.await.map(typed).map_err(failed) })
    }
}

fn at(place: WorkflowPlace<'_>, more: Value) -> Value {
    let Value::Array(more) = more else {
        panic!("{more} is no list");
    };
    let place = [json!(place.project_id), json!(place.workflow_id)];
    place.into_iter().chain(more).collect()
}

fn released(answer: &Value) -> Vec<ReleasedWorkflowTask> {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let tasks = answer.as_array().unwrap().iter();
    let tasks = tasks.map(|task| ReleasedWorkflowTask {
        project_id: text(&task["projectId"]),
        task_id: text(&task["taskId"]),
        display_id: typed(task["displayId"].clone()),
        other_project: typed(task["board"].clone()),
        never_started: task["neverStarted"] == true,
    });
    tasks.collect()
}

impl WorkflowRequests for FakeApp {
    fn require_agent_idle(&self, workflow_id: &str) -> Result<(), WorkflowError> {
        self.ask("idle", json!([workflow_id]))
            .map(drop)
            .map_err(failed)
    }

    fn list(&self, project_id: &str) -> Result<Vec<WorkflowSummary>, WorkflowError> {
        self.ask("list", json!([project_id]))
            .map(typed)
            .map_err(failed)
    }

    fn list_all(&self) -> Result<Vec<WorkflowListEntry>, WorkflowError> {
        self.ask("list-all", json!([])).map(typed).map_err(failed)
    }

    fn list_supersessions(
        &self,
        project_id: &str,
    ) -> Result<Vec<WorkflowSupersession>, WorkflowError> {
        let answer = self.ask("supersessions", json!([project_id]));
        answer.map(typed).map_err(failed)
    }

    fn detail(&self, place: WorkflowPlace<'_>) -> Result<WorkflowDetail, WorkflowError> {
        self.flow("detail", place, json!([]))
    }

    fn create(
        &self,
        project_id: &str,
        source_task_id: Option<&str>,
    ) -> Result<Workflow, WorkflowError> {
        let answer = self.ask("create", json!([project_id, source_task_id]));
        answer.map(typed).map_err(failed)
    }

    fn rename(&self, place: WorkflowPlace<'_>, title: &str) -> Result<Workflow, WorkflowError> {
        self.flow("rename", place, json!([title]))
    }

    fn set_plan_approval(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        approval: Option<PlanApproval>,
    ) -> Result<(), WorkflowError> {
        self.flow("plan-approval", place, json!([key, approval]))
    }

    fn delete(&self, place: WorkflowPlace<'_>) -> Result<Vec<ReleasedWorkflowTask>, WorkflowError> {
        let deleted: Value = self.flow("delete", place, json!([]))?;
        Ok(released(&deleted["released"]))
    }

    fn delete_never_started(
        &self,
        released: Vec<ReleasedWorkflowTask>,
    ) -> LocalBoxFuture<'_, (usize, Vec<WorkflowDeleteFailure>)> {
        let tasks = released.into_iter().map(|task| {
            json!({
                "projectId": task.project_id, "taskId": task.task_id, "displayId": task.display_id,
                "board": task.other_project, "neverStarted": task.never_started,
            })
        });
        let tasks: Value = tasks.collect();
        let ended = self.later("delete-never-started", json!([tasks]));
        Box::pin(async move {
            let ended = ended.await.unwrap();
            let deleted = ended["deleted"].as_array().unwrap().len();
            (deleted, typed(ended["failed"].clone()))
        })
    }

    fn start<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        reset_task_ids: &'a [String],
    ) -> LocalBoxFuture<'a, Result<Vec<WorkflowFinishedTakeIn>, WorkflowError>> {
        let asked = at(place, json!([{ "resetTaskIds": reset_task_ids }]));
        let started = self.later_flow::<Value>("start", asked);
        Box::pin(async move { Ok(typed(started.await?["countedFinished"].clone())) })
    }

    fn pause<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        source: &'a str,
    ) -> LocalBoxFuture<'a, Result<WorkflowPauseReport, WorkflowError>> {
        self.later_flow("pause", at(place, json!([source])))
    }

    fn resume<'a>(
        &'a self,
        place: WorkflowPlace<'a>,
        source: &'a str,
    ) -> LocalBoxFuture<'a, Result<WorkflowResumeReport, WorkflowError>> {
        self.later_flow("resume", at(place, json!([source])))
    }

    fn add_task(
        &self,
        place: WorkflowPlace<'_>,
        input: ViewTaskInput,
    ) -> Result<String, WorkflowError> {
        self.flow("add", place, json!([sent(input)]))
    }

    fn update_task(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        input: ViewTaskInput,
    ) -> Result<(), WorkflowError> {
        self.flow("update", place, json!([key, sent(input)]))
    }

    fn remove_task(&self, place: WorkflowPlace<'_>, key: &str) -> Result<(), WorkflowError> {
        self.flow("remove", place, json!([key]))
    }

    fn set_link(
        &self,
        place: WorkflowPlace<'_>,
        link: &WorkflowDraftLink,
        linked: bool,
    ) -> Result<(), WorkflowError> {
        self.flow("link", place, json!([link.blocker, link.blocked, linked]))
    }

    fn join_candidates(
        &self,
        place: WorkflowPlace<'_>,
        board_project_id: &str,
    ) -> Result<Vec<WorkflowJoinCandidate>, WorkflowError> {
        self.flow("candidates", place, json!([board_project_id]))
    }

    fn add_card_blocker(
        &self,
        place: WorkflowPlace<'_>,
        blocked_key: &str,
        card: TaskOnBoard<'_>,
    ) -> Result<(), WorkflowError> {
        let asked = json!([blocked_key, card.project_id, card.task_id]);
        self.flow("card-blocker", place, asked)
    }

    fn set_route(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        column_ids: &[String],
    ) -> Result<(), WorkflowError> {
        self.flow("route", place, json!([key, column_ids]))
    }

    fn set_wait(
        &self,
        place: WorkflowPlace<'_>,
        key: &str,
        column_ids: Option<&[String]>,
    ) -> Result<(), WorkflowError> {
        self.flow("wait", place, json!([key, column_ids]))
    }

    fn set_positions(
        &self,
        place: WorkflowPlace<'_>,
        positions: Option<&[WorkflowCanvasPosition]>,
    ) -> Result<(), WorkflowError> {
        self.flow("positions", place, json!([positions]))
    }

    fn open_agent(
        &self,
        place: WorkflowPlace<'_>,
        grid: AgentGrid,
    ) -> LocalBoxFuture<'static, Result<WorkflowAgentStatus, WorkflowError>> {
        self.later_flow("open-agent", at(place, json!([size(grid)])))
    }

    fn resume_agent(
        &self,
        place: WorkflowPlace<'_>,
        grid: AgentGrid,
    ) -> LocalBoxFuture<'static, Result<WorkflowAgentStatus, WorkflowError>> {
        self.later_flow("resume-agent", at(place, json!([size(grid)])))
    }

    fn pause_agent<'a>(
        &'a self,
        workflow_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), WorkflowError>> {
        self.later_flow("pause-agent", json!([workflow_id]))
    }
}

struct App {
    shells: ShellPaneMessages,
    usage: UsageStatsMessages,
    workflows: WorkflowMessages,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    App {
        shells: ShellPaneMessages {
            shells: fake.clone(),
        },
        usage: UsageStatsMessages {
            sessions: fake.clone(),
            stats: fake.clone(),
        },
        workflows: WorkflowMessages { workflows: fake },
    }
}

/// `undefined` for `Ok(())`.
fn quietly(result: Result<(), WorkflowError>) -> Answer {
    match result {
        Ok(()) => Answer::Nothing,
        Err(error) => Answer::Now(Err(error.into())),
    }
}

fn said(result: Result<impl Serialize, WorkflowError>) -> Answer {
    Answer::Now(match result {
        Ok(answer) => Ok(json!(answer)),
        Err(error) => Err(error.into()),
    })
}

fn change(app: &App, channel: &str, values: &Values<'_>) -> Answer {
    let (project_id, workflow_id, key) = (values.text(1), values.text(2), || values.text(3));
    let place = WorkflowPlace {
        project_id: &project_id,
        workflow_id: &workflow_id,
    };
    let workflows = &app.workflows;
    match channel {
        "addTask" => said(workflows.add_task(place, values.get(3))),
        "updateTask" => quietly(workflows.update_task(place, &key(), values.get(4))),
        "removeTask" => quietly(workflows.remove_task(place, &key())),
        "setLink" => {
            let link = WorkflowDraftLink {
                blocker: key(),
                blocked: values.text(4),
            };
            quietly(workflows.set_link(place, &link, values.get(5)))
        }
        "addCardBlocker" => {
            let (project_id, task_id) = (values.text(4), values.text(5));
            let card = TaskOnBoard {
                project_id: &project_id,
                task_id: &task_id,
            };
            quietly(workflows.add_card_blocker(place, &key(), card))
        }
        "setRoute" => {
            let column_ids: Option<Vec<String>> = values.get(4);
            quietly(workflows.set_route(place, &key(), column_ids.as_deref()))
        }
        "setWait" => {
            let column_ids: Option<Vec<String>> = values.get(4);
            quietly(workflows.set_wait(place, &key(), column_ids.as_deref()))
        }
        "setTaskPlanApproval" => {
            quietly(workflows.set_task_plan_approval(place, &key(), Some(&values.get::<Value>(4))))
        }
        "setPositions" => quietly(workflows.set_positions(place, Some(&values.get::<Value>(3)))),
        "get" => said(workflows.detail(place)),
        "rename" => said(workflows.rename(place, &key())),
        "listJoinCandidates" => said(workflows.join_candidates(place, &key())),
        other => change_later(app, other, values),
    }
}

fn change_later(app: &App, channel: &str, values: &Values<'_>) -> Answer {
    let (project_id, workflow_id) = (values.text(1), values.text(2));
    let (channel, workflows) = (channel.to_owned(), app.workflows.clone());
    let (third, fourth): (Value, Value) = (values.get(3), values.get(4));
    Answer::later(async move {
        let place = WorkflowPlace {
            project_id: &project_id,
            workflow_id: &workflow_id,
        };
        Ok(match channel.as_str() {
            "start" => json!(workflows.start(place, &typed::<Vec<String>>(third)).await?),
            "pause" => json!(workflows.pause(place).await?),
            "resume" => json!(workflows.resume(place).await?),
            "delete" => {
                let options: Option<WorkflowDeleteOptions> = typed(third);
                json!(workflows.delete(place, options.as_ref()).await?)
            }
            "agentOpen" => json!(workflows.open_agent(place, &third, &fourth).await?),
            "agentResume" => json!(workflows.resume_agent(place, &third, &fourth).await?),
            "agentPause" => json!(workflows.pause_agent(&workflow_id).await?),
            other => panic!("nothing listens to {other}"),
        })
    })
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    assert_eq!(method, "send");
    match values.text(0).as_str() {
        "session:shellStart" => {
            let (shells, project_id, owner) = (app.shells.clone(), values.get(1), values.get(2));
            Answer::later(async move { Ok(json!(shells.start(&project_id, &owner).await?)) })
        }
        "usage:getDashboardStats" => {
            let usage = app.usage.clone();
            let (scope, period, drill, window) =
                (values.get(1), values.get(2), values.get(3), values.get(4));
            let read = async move {
                Ok(json!(
                    usage.dashboard_stats(scope, period, drill, window).await?
                ))
            };
            Answer::later(read)
        }
        "workflow:list" => said(app.workflows.list(&values.text(1))),
        "workflow:listAll" => said(app.workflows.list_all()),
        "workflow:listSupersessions" => said(app.workflows.list_supersessions(&values.text(1))),
        "workflow:create" => {
            let source: Option<String> = values.get(2);
            said(app.workflows.create(&values.text(1), source.as_deref()))
        }
        channel => change(app, channel.strip_prefix("workflow:").unwrap(), values),
    }
}

#[test]
fn starts_a_shell_only_beside_a_task_or_a_command_terminal() {
    replay("shell-panes", app, call);
}

#[test]
fn counts_the_sessions_that_run_on_the_usage_page() {
    replay("usage-stats", app, call);
}

#[test]
fn asks_whether_a_workflow_s_agent_works_before_its_plan_changes() {
    replay("workflows", app, call);
}

/// The recorder writes a missing value as `null` and stops at a `TypeError`. What is expected is `setViewPositions`
/// and `setViewPlanApproval` of the original, whose `new Map` keeps the last entry of a key.
#[test]
fn tells_a_missing_value_from_null_and_takes_the_last_place_of_a_card() {
    let bench = Bench::new();
    let app = app(&bench, World::default());
    let place = WorkflowPlace {
        project_id: "p",
        workflow_id: "w",
    };
    let error = |result: Result<(), WorkflowError>| result.unwrap_err().to_string();
    let set = |positions: Value| app.workflows.set_positions(place, Some(&positions));
    assert_eq!(
        error(app.workflows.set_positions(place, None)),
        "Card places must be a list, or null to clear them."
    );
    assert_eq!(
        error(app.workflows.set_task_plan_approval(place, "k", None)),
        error(
            app.workflows
                .set_task_plan_approval(place, "k", Some(&json!("other")))
        )
    );
    assert_eq!(
        error(set(json!([{ "key": "a", "x": 1, "y": 2 }, null]))),
        "Cannot read properties of null (reading 'key')"
    );
    drop(bench.events());
    set(json!([
        { "key": "a", "x": 1, "y": 1 }, { "key": "b", "x": 1, "y": 1 },
        { "key": "a", "x": 2, "y": 2 }, { "key": "b", "x": "far", "y": 1 },
    ]))
    .unwrap();
    let told = json!(["positions", "p", "w", [{ "key": "a", "x": 2, "y": 2 }]]);
    assert_eq!(bench.events().last(), Some(&told));
}

impl WorkflowAgentNews for FakeApp {
    fn absent(&self, session_id: &str) {
        self.bench.log(json!(["absent", session_id]));
    }

    fn activity(&self, session_id: &str, activity: ActivityState) {
        self.bench.log(json!(["activity", session_id, activity]));
    }

    fn exited(&self, session_id: &str, exit_code: i64, is_intentional: bool) {
        self.bench
            .log(json!(["exited", session_id, exit_code, is_intentional]));
    }

    fn idle_timeout(&self, session_id: &str) {
        self.bench.log(json!(["idle-timeout", session_id]));
    }

    fn session_removed(&self, session_id: &str) {
        self.bench.log(json!(["removed", session_id]));
    }

    fn reported_conversation(&self, session_id: &str, project_id: &str, agent_session_id: &str) {
        self.bench.log(json!([
            "conversation",
            session_id,
            project_id,
            agent_session_id
        ]));
    }
}

/// The six events `registerWorkflowAgentLifecycle` listens to, each with the values its listener reads.
#[test]
fn tells_workflows_what_their_agents_sessions_do() {
    let bench = Bench::new();
    let events = Events::default();
    let fake: Rc<dyn WorkflowAgentNews> = FakeApp::new(&bench, World::default());
    let session: Session = typed(json!({
        "id": "s", "taskId": "", "projectId": "p", "pid": null, "status": "running", "shell": "bash", "cwd": "/p",
        "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
    }));
    let session = Box::new(session);
    let id = || "s".to_owned();
    let news = [
        ManagerEvent::AgentAbsent {
            session_id: id(),
            session: session.clone(),
        },
        ManagerEvent::Activity {
            session_id: id(),
            activity: ActivityState::Idle,
            reason: None,
        },
        ManagerEvent::Exit {
            session_id: id(),
            exit_code: 3,
            intentional: true,
        },
        ManagerEvent::IdleTimeout {
            session_id: id(),
            task_id: "t".to_owned(),
            minutes: 5.0,
        },
        ManagerEvent::SessionRemoved {
            session_id: id(),
            session,
        },
        ManagerEvent::AgentSessionId {
            session_id: id(),
            task_id: "t".to_owned(),
            project_id: "p".to_owned(),
            agent_session_id: "a".to_owned(),
        },
        ManagerEvent::AgentRan { session_id: id() },
    ];
    let following = follow_workflow_agents(&events, &fake);
    for event in &news {
        events.emit(event);
    }
    let heard = [
        json!(["absent", "s"]),
        json!(["activity", "s", "idle"]),
        json!(["exited", "s", 3, true]),
        json!(["idle-timeout", "s"]),
        json!(["removed", "s"]),
        json!(["conversation", "s", "p", "a"]),
    ];
    assert_eq!(bench.events(), heard);
    drop(following);
    events.emit(&news[0]);
    assert!(bench.events().is_empty());
}
