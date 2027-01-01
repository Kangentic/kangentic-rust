//! What the app made of answers does for tasks that begin and end.

use std::cell::Cell;
use std::future::ready;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::app::{
    RunGroupOf, TaskReportOptions, TaskRunningWork, TaskWorktreeRead,
};
use kangentic_agent_core::project_context::{ContextError, TaskEnds, TaskServices, WorktreeEnds};
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_git_worktrees::removal::worktree_removal::WorktreeRemovalOptions;
use kangentic_ipc_task_lifecycle::cleanup::task_delete::TaskArtifacts;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{AutomationRunAgainResult, Task, TaskReport};
use serde_json::{Value, json};

use super::world::{World, failure};

type Step<'a, Answer> = LocalBoxFuture<'a, Result<Answer, ContextError>>;

impl World {
    fn step<'a, Answer: 'static>(
        &self,
        question: Value,
        read: impl FnOnce(Value) -> Answer + 'static,
    ) -> Step<'a, Answer> {
        let asked = self.later(question);
        Box::pin(async move { asked.await.map(read).map_err(|text| failure(&text)) })
    }
}

fn is_yes(answer: &Value) -> bool {
    *answer == json!(true)
}

impl TaskEnds for World {
    fn kill(&self, session_id: &str) -> Result<(), ContextError> {
        let killed = self.ask(json!(["kill", session_id]));
        killed.map(drop).map_err(|text| failure(&text))
    }

    fn await_exit(&self, session_id: &str) -> Step<'static, ()> {
        self.step(json!(["exit", session_id]), drop)
    }

    fn remove(&self, session_id: &str) -> Result<(), ContextError> {
        let removed = self.ask(json!(["remove", session_id]));
        removed.map(drop).map_err(|text| failure(&text))
    }

    fn remove_by_task(&self, task_id: &str) -> Step<'static, ()> {
        self.step(json!(["remove by task", task_id]), drop)
    }

    fn end_design_agent(&self, project_id: &str, task_id: &str) -> Step<'static, ()> {
        self.step(json!(["end design agent", project_id, task_id]), drop)
    }

    fn close_windows(&self, project_id: &str, task_id: &str) -> Result<(), ContextError> {
        let closed = self.ask(json!(["close windows", project_id, task_id]));
        closed.map(drop).map_err(|text| failure(&text))
    }

    fn reap<'a>(&'a self, project_path: &'a str, task: &'a TerminalStopTask) -> Step<'a, bool> {
        let named =
            json!({ "id": task.id, "worktree_path": task.worktree_path, "title": task.title });
        let question = json!(["reap", project_path, [named], { "caller": "mcp_delete" }]);
        let task_id = task.id.clone();
        self.step(question, move |left| {
            left.as_array()
                .is_some_and(|left| left.contains(&json!(task_id)))
        })
    }

    fn remove_session_folders<'a>(
        &'a self,
        project_path: &'a str,
        session_ids: &'a [String],
    ) -> Step<'a, ()> {
        self.step(
            json!(["remove session folders", project_path, session_ids]),
            drop,
        )
    }

    fn wait_for_churn_read<'a>(&'a self, worktree_path: &'a str) -> Step<'a, ()> {
        self.step(json!(["churn read", worktree_path]), drop)
    }

    fn prepare<'a>(&'a self, worktree_path: &'a str) -> Step<'a, ()> {
        self.step(json!(["prepare worktree", worktree_path, "thorough"]), drop)
    }

    fn lock_git<'a>(
        &'a self,
        project_path: &'a str,
        label: String,
    ) -> Step<'a, Box<dyn WorktreeEnds>> {
        let asked = self.ask(json!(["git queue", project_path, { "label": label }]));
        asked.unwrap();
        let turn = GitTurn {
            world: self.clone(),
            has_failed: Rc::default(),
        };
        Box::pin(ready(Ok(Box::new(turn) as Box<dyn WorktreeEnds>)))
    }
}

/// The recording has the end of a turn only when its work did not fail.
struct GitTurn {
    world: World,
    has_failed: Rc<Cell<bool>>,
}

impl GitTurn {
    fn step<Answer: 'static>(
        &self,
        question: Value,
        read: impl FnOnce(Value) -> Answer + 'static,
    ) -> Step<'_, Answer> {
        let (step, has_failed) = (self.world.step(question, read), self.has_failed.clone());
        Box::pin(async move {
            let done = step.await;
            has_failed.set(done.is_err());
            done
        })
    }
}

impl Drop for GitTurn {
    fn drop(&mut self) {
        if !self.has_failed.get() {
            self.world.ask(json!(["git queue ends"])).unwrap();
        }
    }
}

impl WorktreeEnds for GitTurn {
    fn remove<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Step<'a, bool> {
        let owner = options.owner.as_ref().unwrap();
        let asked = json!({
            "caller": options.caller.unwrap().as_str(),
            "owner": { "id": owner.id, "branch": owner.branch },
            "reapLeftRunning": options.reap_left_running,
        });
        self.step(json!(["remove worktree", worktree_path, asked]), |gone| {
            is_yes(&gone)
        })
    }

    fn prune(&self) -> Step<'_, ()> {
        self.step(json!(["prune worktrees"]), drop)
    }

    fn remove_branch<'a>(&'a self, branch_name: &'a str) -> Step<'a, ()> {
        self.step(json!(["remove branch", branch_name]), drop)
    }
}

/// A report that says one thing, where a task's start would be.
fn report_that_says(text: &Value) -> TaskReport {
    let runs = json!({
        "runCount": 0, "runtimeMs": null, "activeMs": null, "waitingMs": null, "costUsd": null,
        "toolCallCount": 0, "compactionCount": 0,
    });
    let agents = json!({
        "inputTokens": null, "outputTokens": null, "cacheReadTokens": null, "toolCallCount": 0,
        "costUsd": null,
    });
    let background_calls = json!({ "durationMs": null, "costUsd": null, "tokens": null });
    let report = json!({
        "summary": null, "startedAt": text, "endedAt": null, "route": [], "activity": null,
        "conversations": [], "agents": [], "agentTokenSource": "sessions", "backgroundCalls": [],
        "totals": { "runs": runs, "agents": agents, "backgroundCalls": background_calls },
        "knowledge": null, "summaryState": { "kind": "off" },
    });
    serde_json::from_value(report).unwrap()
}

impl TaskServices for World {
    fn start_agent(&self, project_id: &str, task: &Task, column_id: &str) -> Step<'static, ()> {
        self.step(json!(["start agent", project_id, task.id, column_id]), drop)
    }

    /// The recorded answer has less than a real one. The rest is made up.
    fn run_automation<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        automation_id: &'a str,
    ) -> Step<'a, AutomationRunAgainResult> {
        let question = json!(["run automation", project_id, task_id, automation_id]);
        self.step(question, |mut answer| {
            let made_up = json!({
                "runId": "r1", "automationName": "", "columnName": "", "status": "succeeded", "detail": null,
            });
            let answer_members = answer.as_object_mut().unwrap();
            answer_members.extend(made_up.as_object().unwrap().clone());
            serde_json::from_value(answer).unwrap()
        })
    }

    /// The recorded answer is a word. The one here is the same for every task.
    fn run_groups(&self, project_id: &str) -> RunGroupOf {
        let groups = self.ask(json!(["run groups", project_id])).unwrap();
        assert_eq!(groups, json!("groups"));
        Box::new(|_| RunGroup::Holding)
    }

    fn report<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        options: TaskReportOptions,
    ) -> Step<'a, TaskReport> {
        assert!(!options.without_ledger && !options.without_index);
        let asked = json!({ "commitLimit": options.commit_limit });
        let question = json!(["task report", project_id, task_id, asked]);
        self.step(question, |text| report_that_says(&text))
    }

    fn is_live_or_starting(&self, task_id: &str) -> bool {
        is_yes(&self.ask(json!(["live session", task_id])).unwrap())
    }

    /// The real one looks for the agent last, which `ipc-lifecycle` proves. The recording has the order of its
    /// stand-in.
    fn running_work<'a>(
        &'a self,
        task: &'a Task,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, TaskRunningWork> {
        let live_agent = self.is_live_or_starting(&task.id);
        let is_there = |text: &&String| !text.is_empty();
        let worktree = task.worktree_path.as_ref().filter(is_there).map(|_| {
            let own = task
                .resolved_base_branch
                .clone()
                .filter(|base| is_there(&base));
            let base_branch = own.unwrap_or_else(|| {
                let base = self
                    .ask(json!(["base branch", task.id, project_path]))
                    .unwrap();
                base.as_str().unwrap().to_owned()
            });
            TaskWorktreeRead::Read {
                branch: None,
                base_branch,
                commits_not_on_base: None,
                uncommitted_files: 0,
            }
        });
        Box::pin(ready(TaskRunningWork {
            live_agent,
            worktree,
        }))
    }
}

impl TaskArtifacts for World {
    fn remove(&self, _project_path: Option<&str>, _task_id: &str) -> LocalBoxFuture<'static, ()> {
        panic!("no recording removes them")
    }
}
