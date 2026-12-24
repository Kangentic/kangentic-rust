//! What the commands ask of the rest of the app for one project, one trait for each part, so that they can be
//! connected one at a time. What has landed of it is connected already.

use std::error::Error;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_database::Stamps;
use kangentic_db_repositories::FailureLog;
use kangentic_search_index::task_knowledge::TaskKnowledge;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{AppConfigBacklogPriority, SwimlaneRole, Task};
use kangentic_workflow_core::app::Databases;

/// Why another part of the app could not do what it was asked.
pub type Failure = Box<dyn Error>;

/// The app around the commands of one project.
pub struct App {
    pub stamps: Rc<dyn Stamps>,
    pub failure_log: Rc<dyn FailureLog>,
    pub databases: Rc<dyn Databases>,
    pub settings: Rc<dyn ProjectSettings>,
    pub agents: Rc<dyn TaskAgents>,
    pub running_work: Rc<dyn RunningWork>,
    pub knowledge: Rc<dyn Knowledge>,
}

impl fmt::Debug for App {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("App").finish_non_exhaustive()
    }
}

/// `getBacklogDisplayConfig`: the names of the priorities and the colors of the labels. Both are empty when the
/// settings cannot be read.
#[derive(Debug, Clone, Default)]
pub struct BacklogDisplay {
    pub priorities: Vec<AppConfigBacklogPriority>,
    pub label_colors: IndexMap<String, String>,
}

/// The settings of the project.
pub trait ProjectSettings {
    /// `getBacklogDisplayConfig`
    fn backlog_display(&self) -> BacklogDisplay;
}

/// `readRunGroups`: which tasks hold an agent, wait for one or are paused.
pub type RunGroupOf = Box<dyn Fn(&str) -> RunGroup>;

/// The agents of the project's tasks.
pub trait TaskAgents {
    fn run_groups(&self) -> RunGroupOf;

    /// `readTaskAgentState`
    fn state(&self, task: &Task, role: Option<SwimlaneRole>) -> TaskAgentState;
}

/// `TaskWorktreeRead`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskWorktreeRead {
    Unreadable,
    Read {
        branch: Option<String>,
        base_branch: String,
        /// `None` when they could not be counted.
        commits_not_on_base: Option<u64>,
        uncommitted_files: u64,
    },
}

/// `TaskRunningWork`: what ends when a task is reset or deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRunningWork {
    pub live_agent: bool,
    /// `None` when the task has no worktree.
    pub worktree: Option<TaskWorktreeRead>,
}

/// The work an agent may not end on its own.
pub trait RunningWork {
    /// `readTaskRunningWork`. The task can be another project's.
    ///
    /// # Errors
    /// When it cannot be read. The task then counts as running.
    fn read<'a>(
        &'a self,
        task: &'a Task,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<TaskRunningWork, Failure>>;

    /// `resolveOwnerApproval`: whether the owner said yes to this in the caller's conversation.
    ///
    /// # Errors
    /// When the conversation cannot be read.
    fn approval<'a>(
        &'a self,
        caller_session_id: &'a str,
        tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, Result<OwnerApproval, Failure>>;
}

/// `TaskKnowledgeRead`
#[derive(Debug, Clone)]
pub enum TaskKnowledgeRead {
    IndexOff,
    IndexOn {
        summaries_on: bool,
        by_task: IndexMap<String, TaskKnowledge>,
    },
}

/// What the Knowledge Graph index knows.
pub trait Knowledge {
    /// `readTaskKnowledge`. A read that fails answers that nothing is known.
    fn of_tasks<'a>(&'a self, task_ids: &'a [String]) -> LocalBoxFuture<'a, TaskKnowledgeRead>;
}
