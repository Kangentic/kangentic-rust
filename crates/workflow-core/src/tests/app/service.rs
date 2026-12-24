//! The part of the made-up app that the service asks: `fixtures/record/service-app.ts` for the port.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_domain::js;
use kangentic_shared_types::{BoardProfile, Number, Session, SessionStatus, SuspendedBy, Task};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::launch::soon;
use super::{FakeApp, Log, name_key};
use crate::WorkflowError;
use crate::app::Sessions;
use crate::error::Result;
use crate::service_app::{
    EngineCore, Held, PauseOutcome, PlannedAgents, PlannedOverrides, Selectors, TaskAgents, TaskRemovals,
};

impl FakeApp {
    fn fail_when(&self, member: &str, task_id: &str) -> Result<()> {
        let reason: Option<String> = self.turns.of(member, task_id);
        reason.map_or(Ok(()), |reason| Err(WorkflowError::App(reason.into())))
    }

    fn fail_as_told(&self, member: &str) -> Result<()> {
        let reason: Option<String> = self.turns.get(member);
        reason.map_or(Ok(()), |reason| Err(WorkflowError::App(reason.into())))
    }

    fn stored_task(&self, project_id: &str, task_id: &str) -> Option<Task> {
        let workflows = self.workflows.get().and_then(std::rc::Weak::upgrade).unwrap();
        let database = self.open(project_id);
        workflows.tasks_in(&database).get_by_id(task_id).unwrap()
    }
}

/// The engine's core is another crate's. This is what its loop check says of a few links.
impl EngineCore for FakeApp {
    fn would_create_cycle(&self, links: &[(&str, &str)], blocker_id: &str, blocked_id: &str) -> bool {
        let mut reached = vec![blocked_id];
        let mut next = 0;
        while let Some(&task_id) = reached.get(next) {
            if task_id == blocker_id {
                return true;
            }
            for (blocker, blocked) in links {
                if *blocker == task_id && !reached.contains(blocked) {
                    reached.push(blocked);
                }
            }
            next += 1;
        }
        false
    }
}

impl Selectors for FakeApp {
    fn task(&self, tasks: &TaskRepository<'_>, selector: &str) -> Result<Option<Task>> {
        let number = js::trim(selector);
        let number: Option<f64> = number.strip_prefix('#').unwrap_or(number).parse().ok();
        if let Some(number) = number
            && let Some(task) = tasks.get_by_display_id(Number::new(number))?
        {
            return Ok(Some(task));
        }
        Ok(tasks.get_by_id(selector)?)
    }

    fn profile<'a>(&self, profiles: &'a [BoardProfile], selector: &str) -> Option<&'a BoardProfile> {
        let by_id = profiles.iter().find(|profile| profile.id == js::trim(selector));
        by_id.or_else(|| {
            profiles
                .iter()
                .find(|profile| name_key(&profile.name) == name_key(selector))
        })
    }
}

impl PlannedAgents for FakeApp {
    fn is_registered(&self, agent: &str) -> bool {
        self.names().iter().any(|name| name == agent)
    }

    fn names(&self) -> Vec<String> {
        self.registered_agents()
    }

    fn rejection<'a>(&'a self, overrides: PlannedOverrides<'a>) -> LocalBoxFuture<'a, Option<String>> {
        self.log.push(json!(["validate", {
            "agentOverride": overrides.agent, "modelOverride": overrides.model, "effortOverride": overrides.effort,
            "laneAgentOverride": overrides.column_agent, "projectDefaultAgent": overrides.project_agent,
            "cliPathOverrides": overrides.cli_paths, "discoveredModelsByAgent": overrides.discovered_models,
        }]));
        let asked = [overrides.agent, overrides.model, overrides.effort];
        let mut asked = asked.into_iter().flatten();
        soon(asked.find_map(|name| self.turns.of("rejections", name)))
    }
}

/// Says that it is over when it is dropped.
struct OwnCall {
    log: Rc<Log>,
    session_id: String,
}

impl Drop for OwnCall {
    fn drop(&mut self) {
        self.log.push(json!(["own-call-over", self.session_id]));
    }
}

impl TaskAgents for FakeApp {
    fn pause<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        only_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<PauseOutcome>> {
        let live = self.find_live_by_task(task_id);
        let is_for_one = only_session_id.is_some();
        self.log
            .push(json!(["pause-task", project_id, task_id, is_for_one]));
        self.meanwhile("pause-task");
        if let Err(error) = self.fail_when("pauseFails", task_id) {
            return soon(Err(error));
        }
        soon(Ok(match live {
            None => PauseOutcome::NotLive,
            Some(live) if only_session_id.is_some_and(|only| only != live.id) => PauseOutcome::Declined,
            Some(live) => {
                self.set_status(&live.id, SessionStatus::Suspended);
                PauseOutcome::Paused
            }
        }))
    }

    fn resume<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Session>>> {
        self.log.push(json!(["resume-task", project_id, task_id]));
        self.meanwhile("resume-task");
        if let Err(error) = self.fail_when("resumeFails", task_id) {
            return soon(Err(error));
        }
        let session = json!({
            "id": "resumed", "taskId": task_id, "projectId": project_id, "pid": 1, "status": "running", "shell": "sh",
            "cwd": "/a", "startedAt": "t", "exitCode": null, "resuming": true, "agentSessionId": null,
        });
        let is_cancelled = self.turns.lists("resumeCancelled", task_id);
        soon(Ok(
            (!is_cancelled).then(|| serde_json::from_value(session).unwrap())
        ))
    }

    fn start(&self, project_id: &str, task: &Task, swimlane_id: &str) -> LocalBoxFuture<'static, Result<()>> {
        let (task, options) = (
            json!({ "id": task.id, "title": task.title }),
            json!({ "startPath": "workflow" }),
        );
        self.log
            .push(json!(["start-task", project_id, task, swimlane_id, options]));
        soon(self.fail_as_told("startFails"))
    }

    fn reconcile(&self, project_id: &str, task_id: &str) -> Result<(Task, Option<Session>)> {
        let task = self.stored_task(project_id, task_id);
        let task = task.ok_or_else(|| WorkflowError::Refused(format!("Task {task_id} not found")))?;
        Ok((task, self.find_live_by_task(task_id)))
    }

    fn lock<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, Held> {
        self.log.push(json!(["lock", task_id]));
        self.meanwhile("lock");
        soon(Box::new(()))
    }

    fn is_held_pause(&self, suspended_by: SuspendedBy) -> bool {
        ["user", "auto", "low_memory"].contains(&suspended_by.as_str())
    }

    fn mark_own_call(&self, session_id: &str) -> Held {
        self.log.push(json!(["own-call", session_id]));
        Box::new(OwnCall {
            log: self.log.clone(),
            session_id: session_id.to_owned(),
        })
    }

    fn wait_for_own_turn<'a>(&'a self, session_id: &'a str, call: &'a str) -> LocalBoxFuture<'a, Result<()>> {
        self.log.push(json!(["own-turn", session_id, call]));
        self.meanwhile("own-turn");
        soon(self.fail_as_told("ownTurnFails"))
    }
}

impl TaskRemovals for FakeApp {
    fn delete<'a>(
        &'a self,
        project_id: &'a str,
        project_path: Option<&'a str>,
        task_id: &'a str,
        only_if: &'a dyn Fn(&Task) -> bool,
    ) -> LocalBoxFuture<'a, Result<bool>> {
        self.log
            .push(json!(["delete-task", project_id, project_path, task_id]));
        self.meanwhile("delete-task");
        if let Err(error) = self.fail_when("deleteFails", task_id) {
            return soon(Err(error));
        }
        let task = self.stored_task(project_id, task_id);
        if task.is_some_and(|task| !only_if(&task)) {
            return soon(Ok(false));
        }
        let database = self.open(project_id);
        database
            .execute("DELETE FROM tasks WHERE id = ?", [task_id])
            .unwrap();
        soon(Ok(true))
    }

    /// What the original's `TaskRepository.delete` does.
    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<()> {
        let sql = "SELECT swimlane_id, position, workflow_id IS NOT NULL FROM tasks WHERE id = ?";
        let (column_id, position, is_member): (String, f64, bool) =
            database.query_row(sql, [task_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        kangentic_database::write_transaction(database, |database| {
            database.execute("DELETE FROM session_messages_sent WHERE task_id = ?", [task_id])?;
            database.execute("DELETE FROM tasks WHERE id = ?", [task_id])?;
            database.execute("DELETE FROM task_issue_links WHERE task_id = ?", [task_id])?;
            let shift = "UPDATE tasks SET position = position - 1 WHERE swimlane_id = ? AND position > ?";
            database.execute(shift, params![column_id, position])?;
            if is_member {
                let unlink = "DELETE FROM task_links WHERE blocker_task_id = ?1 OR blocked_task_id = ?1";
                database.execute(unlink, [task_id])?;
            }
            Ok(())
        })
    }
}

/// A move that sends a task back says in which workflow.
pub(super) fn with_send_back(mut event: Value, sent_back_in: Option<&str>) -> Value {
    if let Some(workflow_id) = sent_back_in {
        event["sentBackIn"] = json!(workflow_id);
    }
    event
}
