//! What the commands about workflows ask, answered as `fixtures/stand-ins/main/workflows/workflow-service.ts` does.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_db_repositories::WorkflowRepository;
use kangentic_shared_types::{
    Number, Task, TaskLink, Workflow, WorkflowStartedWaiter, WorkflowSummary,
};
use kangentic_workflows::{
    AddedTaskInput, DeletedWorkflow, FailedDeletion, LinkEndSelector, LinkedTasks,
    LinkedTasksInput, NeverStartedDeletion, PausedWorkflow, PlanInput, PlannedTaskInput,
    ProjectAccess, ProjectAccessWhen, ReleasedWorkflowTask, RemovalDependent, ResumedWorkflow,
    SentBackTask, StartResult, TaskRouteInput, WorkflowError, WorkflowRemoval, WorkflowView,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::World;
use crate::CommandError;
use crate::app::{SendBack, WorkflowCalls, WorkflowChecks};

type Result<T> = std::result::Result<T, CommandError>;

fn planned(task: &PlannedTaskInput) -> Value {
    json!({
        "key": task.key,
        "title": task.title,
        "description": task.description,
        "project": task.project,
        "existingTask": task.existing_task,
        "routeStart": task.route_start,
        "routeLast": task.route_last,
        "skip": task.skip,
        "wait": task.wait,
        "labels": task.labels,
        "priority": task.priority,
        "baseBranch": task.base_branch,
        "useWorktree": task.use_worktree,
        "runMode": task.run_mode,
        "profile": task.profile,
        "agentOverride": task.agent_override,
        "modelOverride": task.model_override,
        "effortOverride": task.effort_override,
        "permissionMode": task.permission_mode,
        "planApproval": task.plan_approval,
        "boardId": task.board_id,
    })
}

fn plan(input: &PlanInput) -> Value {
    let links = input.links.iter().flatten();
    let links = links.map(|link| json!({ "blocker": link.blocker, "blocked": link.blocked }));
    json!({
        "title": input.title,
        "tasks": input.tasks.iter().flatten().map(planned).collect::<Vec<_>>(),
        "links": links.collect::<Vec<_>>(),
        "revision": input.revision,
    })
}

fn end(selector: &LinkEndSelector) -> Value {
    json!([selector.task, selector.project])
}

fn ends(input: &LinkedTasksInput) -> Value {
    json!([end(&input.blocker), end(&input.blocked)])
}

/// A part that is left out stays as it is, and one that is `null` is cleared.
fn given(value: Option<Value>) -> Value {
    value.map_or(json!("kept"), |value| json!([value]))
}

/// A member of an answer, or the default when it is not there.
fn member<T: DeserializeOwned + Default>(answer: &Value, name: &str) -> T {
    let value = answer.get(name).cloned();
    value.map_or_else(T::default, |value| serde_json::from_value(value).unwrap())
}

fn released(value: &Value) -> ReleasedWorkflowTask {
    ReleasedWorkflowTask {
        project_id: member(value, "projectId"),
        task_id: member(value, "taskId"),
        display_id: member(value, "displayId"),
        other_project: member(value, "otherProject"),
        never_started: member(value, "neverStarted"),
    }
}

fn all_released(value: &Value) -> Vec<ReleasedWorkflowTask> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(released)
        .collect()
}

fn dependents(answer: &Value, name: &str) -> Vec<RemovalDependent> {
    let dependent = |value: &Value| RemovalDependent {
        display_id: member(value, "displayId"),
        still_waits_for: member(value, "stillWaitsFor"),
    };
    let dependents = answer[name].as_array().into_iter().flatten();
    dependents.map(dependent).collect()
}

impl World {
    /// What the world says to a call, which fails when it says so.
    fn said_to(&self, call: &str) -> Result<Value> {
        let fails = self.entry("flowFails", call).unwrap_or_default();
        if let Some(refusal) = fails["refused"].as_str() {
            return Err(WorkflowError::Request(refusal.to_owned()).into());
        }
        if let Some(message) = fails["failed"].as_str() {
            return Err(CommandError::App(message.into()));
        }
        Ok(self.entry("flow", call).unwrap_or_default())
    }

    fn flow(&self, call: &str, event: Value) -> Result<Value> {
        self.waits(call);
        self.note(event);
        self.said_to(call)
    }

    async fn flow_wait(&self, call: &str, event: Value) -> Result<Value> {
        self.note_wait(event).await;
        self.said_to(call)
    }

    fn workflow_now(&self, workflow_id: &str, changed: &Value) -> Workflow {
        let workflows = WorkflowRepository::new(&self.databases["a"], &*self.stamps, self);
        let mut workflow = json!(workflows.get_by_id(workflow_id).unwrap());
        for (name, value) in changed.as_object().into_iter().flatten() {
            workflow[name] = value.clone();
        }
        serde_json::from_value(workflow).unwrap()
    }

    fn first_task(&self) -> Task {
        self.task_now("t1").unwrap()
    }
}

impl WorkflowCalls for World {
    fn ready(&self) -> Result<()> {
        if self.part("notReady") {
            let refusal = "Workflows are not ready yet. Try again in a moment.";
            return Err(CommandError::Refused(refusal.to_owned()));
        }
        Ok(())
    }

    fn read(&self, home: &str, workflow_id: &str) -> Result<WorkflowView> {
        self.waits("a look at a workflow");
        self.said_to("read")?;
        let tasks = self.entry("flow", "tasks").unwrap_or_default();
        Ok(WorkflowView {
            workflow: self.workflow_now(workflow_id, &Value::Null),
            home_project_id: home.to_owned(),
            tasks: member(&tasks, workflow_id),
            hidden_boards: Vec::new(),
        })
    }

    fn summarize(&self, _: &str, workflow: Workflow) -> Result<WorkflowSummary> {
        self.waits("the numbers of a workflow");
        self.said_to("summarize")?;
        let summaries = self.entry("flow", "summary").unwrap_or_default();
        let summary = &summaries[&workflow.id];
        Ok(WorkflowSummary {
            workflow,
            task_count: Number::ZERO,
            done_count: Number::ZERO,
            in_progress_count: member(summary, "inProgressCount"),
            queued_count: Number::ZERO,
            blocked_count: Number::ZERO,
            never_started_count: Number::ZERO,
            board_tasks: indexmap::IndexMap::new(),
            agent: None,
            stalled_tasks: Vec::new(),
            hidden_boards: Vec::new(),
            paused_tasks: member(summary, "pausedTasks"),
        })
    }

    fn check_models<'a>(
        &'a self,
        home: &'a str,
        tasks: &'a [PlannedTaskInput],
    ) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let tasks: Vec<Value> = tasks.iter().map(planned).collect();
            self.flow_wait("check-models", json!(["check-models", home, tasks]))
                .await?;
            Ok(())
        })
    }

    fn check_model<'a>(
        &'a self,
        home: &'a str,
        task: &'a PlannedTaskInput,
        label: &'a str,
    ) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.flow_wait(
                "check-model",
                json!(["check-model", home, planned(task), label]),
            )
            .await?;
            Ok(())
        })
    }

    /// Only a world that answers it writes it down, as in the recordings.
    fn automation_agent_for_reply<'a>(
        &'a self,
        project_ids: &'a [String],
    ) -> LocalBoxFuture<'a, Result<String>> {
        Box::pin(async move {
            let answer = self.said_to("automation-agent")?;
            if !answer.is_null() {
                self.note(json!(["automation-agent", project_ids]));
            }
            Ok(answer.as_str().unwrap_or_default().to_owned())
        })
    }

    fn save_plan(&self, home: &str, workflow_id: &str, input: &PlanInput) -> Result<Workflow> {
        let saved = self.flow("save", json!(["save", home, workflow_id, plan(input)]))?;
        Ok(self.workflow_now(workflow_id, &saved))
    }

    fn create(&self, home: &str, brief: Option<&str>, input: &PlanInput) -> Result<Workflow> {
        let created = self.flow("create", json!(["create", home, brief, plan(input)]))?;
        Ok(self.workflow_now("w1", &created))
    }

    fn start<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        reset_task_ids: &'a [String],
    ) -> LocalBoxFuture<'a, Result<StartResult>> {
        Box::pin(async move {
            let event = json!(["start", home, workflow_id, reset_task_ids]);
            let started = self.flow_wait("start", event).await?;
            Ok(StartResult {
                workflow: self.workflow_now(workflow_id, &Value::Null),
                created_count: 0,
                link_count: member(&started, "linkCount"),
                superseded_source: member(&started, "supersededSource"),
                counted_finished: member(&started, "countedFinished"),
            })
        })
    }

    fn pause<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        source: &'a str,
        caller_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<PausedWorkflow>> {
        Box::pin(async move {
            let event = json!(["pause", home, workflow_id, source, caller_session_id]);
            let paused = self.flow_wait("pause", event).await?;
            Ok(PausedWorkflow {
                workflow: self.workflow_now(workflow_id, &Value::Null),
                caller_pauses_after_turn: member(&paused, "callerPausesAfterTurn"),
                report: kangentic_shared_types::WorkflowPauseReport {
                    paused: member(&paused, "paused"),
                    not_live: member(&paused, "notLive"),
                    failed: member(&paused, "failed"),
                },
            })
        })
    }

    fn resume<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        source: &'a str,
    ) -> LocalBoxFuture<'a, Result<ResumedWorkflow>> {
        Box::pin(async move {
            let event = json!(["resume", home, workflow_id, source]);
            let resumed = self.flow_wait("resume", event).await?;
            Ok(ResumedWorkflow {
                workflow: self.workflow_now(workflow_id, &Value::Null),
                report: kangentic_shared_types::WorkflowResumeReport {
                    resumed: member(&resumed, "resumed"),
                    started: member(&resumed, "started"),
                    already_running: member(&resumed, "alreadyRunning"),
                    failed: member(&resumed, "failed"),
                },
            })
        })
    }

    fn rename(&self, home: &str, workflow_id: &str, title: &str) -> Result<Workflow> {
        let renamed = self.flow("rename", json!(["rename", home, workflow_id, title]))?;
        let mut changed = json!({ "title": title });
        for (name, value) in renamed.as_object().into_iter().flatten() {
            changed[name] = value.clone();
        }
        Ok(self.workflow_now(workflow_id, &changed))
    }

    fn add_task(&self, home: &str, workflow_id: &str, input: AddedTaskInput) -> Result<Task> {
        assert!(
            input.run_settings.is_none(),
            "an agent gives them with the task"
        );
        let waits_for: Vec<Value> = input.waits_for.iter().map(end).collect();
        let event = json!(["add", home, workflow_id, planned(&input.task), waits_for]);
        self.flow("add", event)?;
        Ok(self.first_task())
    }

    fn link(&self, home: &str, workflow_id: &str, input: &LinkedTasksInput) -> Result<LinkedTasks> {
        let joined = self.flow("link", json!(["link", home, workflow_id, ends(input)]))?;
        let joined = joined.as_array().into_iter().flatten();
        Ok(LinkedTasks {
            link: TaskLink {
                id: String::new(),
                workflow_id: workflow_id.to_owned(),
                blocker_project_id: String::new(),
                blocker_task_id: String::new(),
                blocked_project_id: String::new(),
                blocked_task_id: String::new(),
                created_at: String::new(),
            },
            joined: joined
                .map(|id| self.task_now(id.as_str().unwrap()).unwrap())
                .collect(),
        })
    }

    fn unlink(&self, home: &str, workflow_id: &str, input: &LinkedTasksInput) -> Result<bool> {
        let removed = self.flow("unlink", json!(["unlink", home, workflow_id, ends(input)]))?;
        Ok(removed == json!(true))
    }

    fn set_route(&self, home: &str, workflow_id: &str, input: &TaskRouteInput) -> Result<Task> {
        let event = json!([
            "route",
            home,
            workflow_id,
            end(&input.task),
            given(input.route_start.as_ref().map(|name| json!(name))),
            given(input.route_last.as_ref().map(|name| json!(name))),
            given(input.skip.as_ref().map(|names| json!(names))),
            given(input.wait.as_ref().map(|names| json!(names))),
        ]);
        self.flow("route", event)?;
        Ok(self.first_task())
    }

    fn remove(
        &self,
        home: &str,
        workflow_id: &str,
        task: &LinkEndSelector,
    ) -> Result<WorkflowRemoval> {
        let removal = self.flow("remove", json!(["remove", home, workflow_id, end(task)]))?;
        Ok(WorkflowRemoval {
            task: self.first_task(),
            freed: dependents(&removal, "freed"),
            still_waiting: dependents(&removal, "stillWaiting"),
        })
    }

    fn send_back<'a>(
        &'a self,
        home: &'a str,
        workflow_id: &'a str,
        task: &'a LinkEndSelector,
    ) -> LocalBoxFuture<'a, Result<SentBackTask>> {
        Box::pin(async move {
            let event = json!(["send-back", home, workflow_id, end(task)]);
            let waits_for = self.flow_wait("send-back", event).await?;
            Ok(SentBackTask {
                task: self.first_task(),
                waits_for: serde_json::from_value(waits_for).unwrap_or_default(),
            })
        })
    }

    fn delete(&self, home: &str, workflow_id: &str) -> Result<DeletedWorkflow> {
        let left = self.flow("delete", json!(["delete", home, workflow_id]))?;
        Ok(DeletedWorkflow {
            workflow: self.workflow_now(workflow_id, &Value::Null),
            released: all_released(&left),
        })
    }

    fn delete_never_started(
        &self,
        released_tasks: Vec<ReleasedWorkflowTask>,
    ) -> LocalBoxFuture<'_, NeverStartedDeletion> {
        Box::pin(async move {
            let ids: Vec<&String> = released_tasks.iter().map(|task| &task.task_id).collect();
            let event = json!(["delete-never-started", ids]);
            let answer = self.flow_wait("delete-never-started", event).await.unwrap();
            let failed = answer["failed"].as_array().into_iter().flatten();
            NeverStartedDeletion {
                deleted: all_released(&answer["deleted"]),
                kept: all_released(&answer["kept"]),
                failed: failed
                    .map(|failure| FailedDeletion {
                        task: released(failure),
                        reason: member(failure, "reason"),
                    })
                    .collect(),
            }
        })
    }

    fn request_project_access(
        self: Rc<Self>,
        home: &str,
        workflow_id: &str,
        project_id: &str,
    ) -> Result<ProjectAccess> {
        let access = self.flow("access", json!(["access", home, workflow_id, project_id]))?;
        Ok(ProjectAccess {
            name: member(&access, "name"),
            path: member(&access, "path"),
            when: match access["when"].as_str().unwrap() {
                "home" => ProjectAccessWhen::Home,
                "already" => ProjectAccessWhen::Already,
                "now" => ProjectAccessWhen::Now,
                "next-turn" => ProjectAccessWhen::NextTurn,
                "next-start" => ProjectAccessWhen::NextStart,
                "unsupported" => ProjectAccessWhen::Unsupported,
                "elsewhere" => ProjectAccessWhen::Elsewhere,
                other => panic!("no access {other}"),
            },
        })
    }
}

impl WorkflowChecks for World {
    fn start_resets(&self, home: &str, workflow_id: &str) -> Result<Vec<WorkflowStartedWaiter>> {
        let resets = self.flow("resets", json!(["resets", home, workflow_id]))?;
        Ok(serde_json::from_value(resets).unwrap_or_default())
    }

    fn send_back(&self, home: &str, workflow_id: &str, task: &LinkEndSelector) -> Result<SendBack> {
        let event = json!(["send-back-check", home, workflow_id, end(task)]);
        self.flow("send-back-check", event)?;
        Ok(SendBack {
            project_id: "b".to_owned(),
            task: self.first_task(),
            todo_name: "Inbox".to_owned(),
        })
    }

    fn project_id(&self, home: &str, selector: &str) -> Result<String> {
        let project_id = self.flow("project", json!(["project", home, selector]))?;
        Ok(project_id.as_str().unwrap_or("a").to_owned())
    }
}
