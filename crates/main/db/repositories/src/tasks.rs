//! A board's tasks (`task-repository.ts`).

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use kangentic_database::{Stamps, write_transaction};
use kangentic_shared_content::artifacts::local_artifacts::parse_local_artifact_summaries;
use kangentic_shared_content::artifacts::platforms::{
    artifact_key, find_named_artifact_links, parse_artifact_url,
};
use kangentic_shared_content::artifacts::task_artifacts::{
    ArtifactMergeResult, ArtifactState, MAX_DISMISSED_ARTIFACTS, apply_artifact_changes,
    artifact_names_by_key, borrow_artifact_names, parse_stored_artifacts, stored_artifacts_text,
};
use kangentic_shared_content::board::label_usage::tally_label_usage;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ArchivedTasksPreview, AutoCommandState, BoardArchivedPreview, LocalArtifactSummary, Number,
    OrUnknown, PermissionMode, PlanApproval, Task, TaskArtifact, TaskArtifactChanges,
    TaskArtifactSource, TaskCreateInput, TaskMoveInput, TaskMoveProvenance, TaskMoveRecordOrigin,
    TaskRunMode, TaskUpdateInput, TaskWorkflowMembership, WorktreeSkipReason,
};
use rusqlite::{Connection, Params, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::dev_ports::DevPortRepository;
use crate::error::{RepositoryError, Result, as_json, refused};
use crate::issue_links::{
    ISSUE_LINKS_SELECT_COLUMN, IssueLinkOwner, IssueLinkRepository, parse_issue_links_column,
};
use crate::labels::{Labelled, delete_label, remap_priorities, rename_label};
use crate::sql::{Row, all, at, column, column_of_all, first, from_row, run};
use crate::string_list::parse_string_list;
use crate::task_moves::{CappedColumnTask, TaskMoveRepository};
use crate::workflow_home_links::WorkflowHomeLinks;

/// How a task chooses its agent: by the column, by a profile, or by its own settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExclusiveFields {
    pub agent_override: Option<String>,
    pub model_override: Option<String>,
    pub effort_override: Option<String>,
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
    pub profile_id: Option<String>,
    pub run_mode: OrUnknown<TaskRunMode>,
}

/// Which of [`ExclusiveFields`] a change sets. One it clears counts as not set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RequestedExclusiveFields {
    pub sets_profile: bool,
    /// The agent, the model, the effort or the permission mode.
    pub sets_own_setting: bool,
    pub run_mode: Option<TaskRunMode>,
}

/// Keeps the three ways apart, because the last one chosen counts: a profile clears the task's own settings, and
/// an own setting clears the profile.
#[must_use]
pub fn apply_profile_exclusivity(
    next: ExclusiveFields,
    requested: RequestedExclusiveFields,
) -> ExclusiveFields {
    let without_own_settings = |profile_id| ExclusiveFields {
        agent_override: None,
        model_override: None,
        effort_override: None,
        permission_mode: None,
        profile_id,
        run_mode: TaskRunMode::ColumnSettings.into(),
    };
    if requested.sets_profile {
        return without_own_settings(next.profile_id);
    }
    if requested.sets_own_setting || requested.run_mode == Some(TaskRunMode::AgentOverride) {
        return ExclusiveFields {
            profile_id: None,
            run_mode: TaskRunMode::AgentOverride.into(),
            ..next
        };
    }
    if requested.run_mode == Some(TaskRunMode::ColumnSettings) {
        return without_own_settings(next.profile_id);
    }
    next
}

fn exclusive_fields(task: &Task) -> ExclusiveFields {
    ExclusiveFields {
        agent_override: task.agent_override.clone(),
        model_override: task.model_override.clone(),
        effort_override: task.effort_override.clone(),
        permission_mode: task.permission_mode.clone(),
        profile_id: task.profile_id.clone(),
        run_mode: task.run_mode.clone(),
    }
}

/// A task's model and effort. An outer `None` leaves its column as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TaskOverrides<'a> {
    pub model_override: Option<Option<&'a str>>,
    pub effort_override: Option<Option<&'a str>>,
}

/// The conversation of a task's Design agent, as the JSON text of its column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentConversation {
    pub task_id: String,
    pub conversation: String,
}

/// A workflow with tasks on this board, and the project it lives in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkflowOnBoard {
    pub workflow_id: String,
    pub workflow_project_id: Option<String>,
}

/// A worktree that was made for a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewWorktree<'a> {
    pub path: &'a str,
    pub branch_name: &'a str,
    pub folder: &'a str,
    pub resolved_base_branch: Option<&'a str>,
    pub fork_point_sha: Option<&'a str>,
}

/// `worktreeFolderUnderRoot(root, path)`: the name of the folder `path` is, when it is directly in `root`.
pub type WorktreeFolderUnderRoot<'a> = &'a dyn Fn(&str, &str) -> Option<String>;

fn read(row: &Row<'_>) -> rusqlite::Result<Task> {
    let text = |name| column::<Option<String>>(row, name);
    let is_set = |number: Number| number != 0.0;
    let automations_disabled: Option<Number> = column(row, "automations_disabled")?;
    let can_push: Option<Number> = column(row, "pr_maintainer_can_push")?;
    let plan_approval: Option<OrUnknown<PlanApproval>> = column(row, "plan_approval")?;
    from_row!(row => Task {
        id, display_id, title, description, swimlane_id, position, agent, session_id, worktree_path,
        worktree_folder, worktree_skip_reason, branch_name, pr_number, pr_url, pr_state, pr_merge_readiness,
        pr_head_sha, pr_head_branch, pr_head_repository, pr_head_local_sha, head_sha, pushed_branch,
        external_id, external_source, external_url, base_branch, resolved_base_branch, use_worktree, priority,
        model_override, effort_override, agent_override, permission_mode, auto_command, profile_id, run_mode,
        workflow_id, workflow_project_id, route_start_swimlane_id, route_last_swimlane_id, canvas_x, canvas_y,
        attachment_count, auto_command_state, auto_command_text, auto_command_error, auto_command_at,
        detail_view_state, archived_at, created_at, updated_at;
        issue_links: parse_issue_links_column(text("issue_links_json")?.as_deref()),
        artifacts: parse_stored_artifacts(text("artifacts")?.as_deref()),
        pr_maintainer_can_push: can_push.map(is_set),
        labels: parse_string_list(text("labels")?.as_deref()),
        automations_disabled: automations_disabled.is_some_and(is_set),
        skipped_swimlane_ids: parse_string_list(text("skipped_swimlane_ids")?.as_deref()),
        wait_swimlane_ids: parse_string_list(text("wait_swimlane_ids")?.as_deref()),
        plan_approval: plan_approval.filter(|approval| approval.known().is_some()),
        local_artifacts: Some(parse_local_artifact_summaries(text("local_artifacts")?.as_deref())),
        external_repository: Some(text("external_repository")?),
    })
}

/// A list as its column keeps it, where an empty one is NULL.
fn stored_list(ids: &[String]) -> Result<Option<String>> {
    (!ids.is_empty()).then(|| as_json(&ids)).transpose()
}

/// Clears every column a workflow writes.
macro_rules! clear_workflow_columns {
    ($filter:literal) => {
        concat!(
            "UPDATE tasks SET workflow_id = NULL, workflow_project_id = NULL, route_start_swimlane_id = NULL, route_last_swimlane_id = NULL, skipped_swimlane_ids = NULL, wait_swimlane_ids = NULL, canvas_x = NULL, canvas_y = NULL, plan_approval = NULL WHERE ",
            $filter
        )
    };
}

/// As many `?` as there are values, for a list in a query.
fn places(count: usize) -> String {
    vec!["?"; count].join(", ")
}

/// From 1 to 100 rows, whatever was asked for.
fn page_size(limit: Number) -> f64 {
    limit.get().floor().clamp(1.0, 100.0)
}

pub struct TaskRepository<'a> {
    connection: &'a Connection,
    stamps: &'a dyn Stamps,
}

impl<'a> TaskRepository<'a> {
    #[must_use]
    pub fn new(connection: &'a Connection, stamps: &'a dyn Stamps) -> Self {
        Self { connection, stamps }
    }

    /// The tasks on the board, or in one column of it. Archived tasks are left out.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list(&self, swimlane_id: Option<&str>) -> Result<Vec<Task>> {
        match swimlane_id.filter(|id| !id.is_empty()) {
            Some(id) => self.many(
                "WHERE t.swimlane_id = ? AND t.archived_at IS NULL ORDER BY t.position ASC",
                [id],
            ),
            None => self.many(
                "WHERE t.archived_at IS NULL ORDER BY t.swimlane_id, t.position ASC",
                [],
            ),
        }
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_id(&self, id: &str) -> Result<Option<Task>> {
        self.one("WHERE t.id = ?", [id])
    }

    /// The task with the number the board shows.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_display_id(&self, display_id: Number) -> Result<Option<Task>> {
        self.one("WHERE t.display_id = ?", [display_id.get()])
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_session_id(&self, session_id: &str) -> Result<Option<Task>> {
        self.one(
            "WHERE t.session_id = ? AND t.archived_at IS NULL LIMIT 1",
            [session_id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_by_branch_name(&self, branch_name: &str) -> Result<Option<Task>> {
        self.one(
            "WHERE t.branch_name = ? AND t.archived_at IS NULL ORDER BY t.updated_at DESC LIMIT 1",
            [branch_name],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_by_pr_number(&self, pr_number: Number) -> Result<Vec<Task>> {
        self.many(
            "WHERE t.pr_number = ? ORDER BY t.updated_at DESC",
            [pr_number.get()],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_by_branch_or_pushed_branch(&self, branch_name: &str) -> Result<Vec<Task>> {
        self.many(
            "WHERE (t.branch_name = ?1 OR t.pushed_branch = ?1) ORDER BY t.updated_at DESC",
            [branch_name],
        )
    }

    /// The next number of the board. The last one is kept apart, so a deleted task's number is never used
    /// again.
    fn allocate_display_id(&self) -> Result<Number> {
        let sql = "SELECT value FROM project_meta WHERE key = 'display_id_high_water'";
        let stored: Option<String> = first(self.connection, sql, [], |row| at(row, 0))?;
        let high_water = stored
            .as_deref()
            .and_then(js::parse_int)
            .unwrap_or_default();
        let sql = "SELECT COALESCE(MAX(display_id), 0) FROM tasks";
        let max: Option<Number> = first(self.connection, sql, [], |row| at(row, 0))?;
        let display_id = Number::new(high_water.max(max.map_or(0.0, Number::get)) + 1.0);
        self.change(
            "INSERT INTO project_meta (key, value) VALUES ('display_id_high_water', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [display_id.to_string()],
        )?;
        Ok(display_id)
    }

    /// Records the folder of a task's worktree, once.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_worktree_folder(&self, id: &str, folder: &str) -> Result<()> {
        self.change(
            "UPDATE tasks SET worktree_folder = ? WHERE id = ? AND worktree_folder IS NULL",
            [folder, id],
        )
    }

    /// Forgets the folder of a task that has no worktree.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn clear_worktree_folder(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE tasks SET worktree_folder = NULL WHERE id = ? AND worktree_path IS NULL",
            [id],
        )
    }

    /// Records the worktree that was made for a task. The commit its branch began at is forgotten when the
    /// branch is another one.
    ///
    /// # Errors
    /// When there is no such task, or `SQLite` fails.
    pub fn record_worktree(&self, id: &str, worktree: NewWorktree<'_>) -> Result<()> {
        let filled =
            |text: Option<&'_ str>| text.filter(|text| !text.is_empty()).map(str::to_owned);
        write_transaction(self.connection, |_| {
            let mut task = self.existing(id)?;
            let is_same_branch = task.branch_name.as_deref() == Some(worktree.branch_name);
            task.worktree_path = Some(worktree.path.to_owned());
            task.branch_name = Some(worktree.branch_name.to_owned());
            if let Some(base) = filled(worktree.resolved_base_branch) {
                task.resolved_base_branch = Some(base);
            }
            task.updated_at = self.stamps.now();
            self.write(&task, false)?;
            if let Some(sha) = filled(worktree.fork_point_sha) {
                self.set_fork_point_sha(id, Some(&sha))?;
            } else if !is_same_branch {
                self.set_fork_point_sha(id, None)?;
            }
            self.set_worktree_folder(id, worktree.folder)?;
            self.set_worktree_skip_reason(id, None)
        })
    }

    /// Records why a task that asked for a worktree has none.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_worktree_skip_reason(
        &self,
        task_id: &str,
        reason: Option<WorktreeSkipReason>,
    ) -> Result<()> {
        self.change(
            "UPDATE tasks SET worktree_skip_reason = ? WHERE id = ?",
            (reason.map(WorktreeSkipReason::as_str), task_id),
        )
    }

    /// The commit the task's branch began at.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_fork_point_sha(&self, task_id: &str) -> Result<Option<String>> {
        self.text("SELECT fork_point_sha FROM tasks WHERE id = ?", task_id)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_fork_point_sha(&self, task_id: &str, sha: Option<&str>) -> Result<()> {
        self.change(
            "UPDATE tasks SET fork_point_sha = ? WHERE id = ?",
            (sha, task_id),
        )
    }

    /// Finds the worktree folder of a task from before the folder was recorded, by where its last session ran.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn recover_legacy_worktree_folder(
        &self,
        task_id: &str,
        worktrees_root: &str,
        folder_under_root: WorktreeFolderUnderRoot<'_>,
    ) -> Result<Option<String>> {
        let sql = "SELECT cwd FROM sessions WHERE task_id = ? ORDER BY started_at DESC LIMIT 1";
        let folder = self
            .text(sql, task_id)?
            .filter(|cwd| !cwd.is_empty())
            .and_then(|cwd| folder_under_root(worktrees_root, &cwd));
        if let Some(folder) = &folder {
            self.set_worktree_folder(task_id, folder)?;
        }
        Ok(folder)
    }

    /// The place after a column's last task. An archived task still has its place.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn next_position_in_swimlane(&self, swimlane_id: &str) -> Result<Number> {
        let sql = "SELECT COALESCE(MAX(position), -1) + 1 FROM tasks WHERE swimlane_id = ?";
        let position = first(self.connection, sql, [swimlane_id], |row| at(row, 0))?;
        Ok(position.unwrap_or(Number::ZERO))
    }

    /// Adds a task last in its column. Artifact links in its description become its artifacts.
    ///
    /// # Errors
    /// When there is no such column, or `SQLite` fails.
    pub fn create(&self, input: TaskCreateInput) -> Result<Task> {
        write_transaction(self.connection, |_| self.create_within_transaction(input))
    }

    fn create_within_transaction(&self, input: TaskCreateInput) -> Result<Task> {
        let now = self.stamps.now();
        let id = self.stamps.new_id();
        let position = self.next_position_in_swimlane(&input.swimlane_id)?;
        let display_id = self.allocate_display_id()?;
        let next = ExclusiveFields {
            agent_override: input.agent_override.flatten(),
            model_override: input.model_override.flatten(),
            effort_override: input.effort_override.flatten(),
            permission_mode: input.permission_mode.flatten(),
            profile_id: input.profile_id.flatten(),
            run_mode: input
                .run_mode
                .clone()
                .unwrap_or_else(|| TaskRunMode::ColumnSettings.into()),
        };
        let requested = RequestedExclusiveFields {
            sets_profile: next.profile_id.is_some(),
            sets_own_setting: next.agent_override.is_some()
                || next.model_override.is_some()
                || next.effort_override.is_some()
                || next.permission_mode.is_some(),
            run_mode: input.run_mode.and_then(|mode| mode.known()),
        };
        let exclusive = apply_profile_exclusivity(next, requested);
        let branch_name = input.custom_branch_name.as_deref().map(js::trim);
        let workflow = input.workflow.as_ref();
        let mut task = Task {
            id,
            display_id,
            title: input.title,
            description: input.description,
            issue_links: Vec::new(),
            artifacts: Vec::new(),
            swimlane_id: input.swimlane_id,
            position,
            agent: None,
            session_id: None,
            worktree_path: None,
            worktree_folder: None,
            worktree_skip_reason: None,
            branch_name: branch_name
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
            pr_number: None,
            pr_url: None,
            pr_state: None,
            pr_merge_readiness: None,
            pr_head_sha: None,
            pr_head_branch: None,
            pr_head_repository: None,
            pr_maintainer_can_push: None,
            pr_head_local_sha: None,
            head_sha: None,
            pushed_branch: None,
            external_id: input.external_id,
            external_source: input.external_source,
            external_url: input.external_url,
            base_branch: input.base_branch.filter(|branch| !branch.is_empty()),
            resolved_base_branch: None,
            use_worktree: input
                .use_worktree
                .flatten()
                .map(|uses| Number::new(f64::from(u8::from(uses)))),
            labels: input.labels.unwrap_or_default(),
            priority: input.priority.unwrap_or(Number::ZERO),
            model_override: exclusive.model_override,
            effort_override: exclusive.effort_override,
            agent_override: exclusive.agent_override,
            permission_mode: exclusive.permission_mode,
            auto_command: input.auto_command.flatten(),
            profile_id: exclusive.profile_id,
            run_mode: exclusive.run_mode,
            automations_disabled: input.automations_disabled.unwrap_or_default(),
            workflow_id: workflow.map(|workflow| workflow.workflow_id.clone()),
            workflow_project_id: workflow.map(|workflow| workflow.workflow_project_id.clone()),
            route_start_swimlane_id: workflow
                .and_then(|workflow| workflow.route_start_swimlane_id.clone()),
            route_last_swimlane_id: workflow
                .and_then(|workflow| workflow.route_last_swimlane_id.clone()),
            skipped_swimlane_ids: workflow
                .map(|workflow| workflow.skipped_swimlane_ids.clone())
                .unwrap_or_default(),
            wait_swimlane_ids: workflow
                .map(|workflow| workflow.wait_swimlane_ids.clone())
                .unwrap_or_default(),
            canvas_x: workflow.and_then(|workflow| workflow.canvas_x),
            canvas_y: workflow.and_then(|workflow| workflow.canvas_y),
            plan_approval: workflow.and_then(|workflow| workflow.plan_approval.clone()),
            attachment_count: Number::ZERO,
            auto_command_state: None,
            auto_command_text: None,
            auto_command_error: None,
            auto_command_at: None,
            detail_view_state: None,
            archived_at: None,
            created_at: input.created_at.unwrap_or_else(|| now.clone()),
            updated_at: now.clone(),
            local_artifacts: None,
            external_repository: Some(input.external_repository),
        };
        self.insert(&task)?;
        if let Some(workflow) = workflow {
            self.write_workflow_columns(&task.id, workflow)?;
        }
        self.record_move(
            &task.id,
            None,
            &task.swimlane_id,
            &moved_by(TaskMoveRecordOrigin::Create),
        )?;
        let dismissed = input.dismissed_artifacts.unwrap_or_default();
        if !dismissed.is_empty() {
            let last = &dismissed[dismissed.len().saturating_sub(MAX_DISMISSED_ARTIFACTS)..];
            let sql = "UPDATE tasks SET dismissed_artifacts = ? WHERE id = ?";
            self.change(sql, [&as_json(&last)?, &task.id])?;
        }
        let given = TaskArtifactChanges {
            add: input.artifacts.filter(|artifacts| !artifacts.is_empty()),
            source: Some(
                input
                    .artifact_source
                    .unwrap_or_else(|| TaskArtifactSource::User.into()),
            ),
            ..TaskArtifactChanges::default()
        };
        if given.add.is_some()
            && let Some(result) = self.write_artifact_changes(&task.id, &given, &now)?
        {
            task.artifacts = result.state.artifacts;
        }
        if let Some(result) = self.detect_description_artifacts(&task, &now)? {
            task.artifacts = result.state.artifacts;
        }
        let issue_links = input.issue_links.unwrap_or_default();
        if !issue_links.is_empty() {
            let owner = IssueLinkOwner::Task(&task.id);
            self.links().add(owner, &issue_links)?;
            task.issue_links = self.links().list(owner)?;
        }
        Ok(task)
    }

    fn insert(&self, task: &Task) -> Result<()> {
        self.change(
            "INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, branch_name, external_id, external_source, external_url, external_repository, base_branch, use_worktree, labels, priority, model_override, effort_override, agent_override, permission_mode, auto_command, profile_id, run_mode, automations_disabled, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                task.id,
                task.display_id.get(),
                task.title,
                task.description,
                task.swimlane_id,
                task.position.get(),
                task.branch_name,
                task.external_id,
                task.external_source,
                task.external_url,
                task.external_repository.as_ref().and_then(Option::as_ref),
                task.base_branch,
                task.use_worktree.map(Number::get),
                as_json(&task.labels)?,
                task.priority.get(),
                task.model_override,
                task.effort_override,
                task.agent_override,
                task.permission_mode.as_ref().map(OrUnknown::as_str),
                task.auto_command,
                task.profile_id,
                task.run_mode.as_str(),
                task.automations_disabled,
                task.created_at,
                task.updated_at,
            ],
        )
    }

    /// Adds, removes and renames a task's artifacts. `None` when there is no such task.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn apply_artifact_changes(
        &self,
        task_id: &str,
        changes: &TaskArtifactChanges,
    ) -> Result<Option<ArtifactMergeResult>> {
        write_transaction(self.connection, |_| {
            self.write_artifact_changes(task_id, changes, &self.stamps.now())
        })
    }

    /// Stores what the task's artifacts folder holds. Answers whether that is something else than before.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_local_artifacts(
        &self,
        task_id: &str,
        summaries: &[LocalArtifactSummary],
    ) -> Result<bool> {
        let next = as_json(&summaries)?;
        // Read first, because an UPDATE takes the write lock even when it changes no row.
        let sql = "SELECT local_artifacts FROM tasks WHERE id = ?";
        let stored: Option<Option<String>> =
            first(self.connection, sql, [task_id], |row| at(row, 0))?;
        if stored.is_none_or(|stored| stored.as_ref() == Some(&next)) {
            return Ok(false);
        }
        let sql = "UPDATE tasks SET local_artifacts = ? WHERE id = ?";
        self.change(sql, [&next, task_id])?;
        Ok(true)
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn get_design_agent_conversation(&self, task_id: &str) -> Result<Option<String>> {
        self.text(
            "SELECT design_agent_conversation FROM tasks WHERE id = ?",
            task_id,
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_design_agent_conversation(
        &self,
        task_id: &str,
        conversation: Option<&str>,
    ) -> Result<()> {
        self.change(
            "UPDATE tasks SET design_agent_conversation = ? WHERE id = ?",
            (conversation, task_id),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_design_agent_conversations(&self) -> Result<Vec<DesignAgentConversation>> {
        let sql = "SELECT id, design_agent_conversation FROM tasks WHERE design_agent_conversation IS NOT NULL";
        Ok(all(self.connection, sql, [], |row| {
            Ok(DesignAgentConversation {
                task_id: at(row, 0)?,
                conversation: at(row, 1)?,
            })
        })?)
    }

    /// The links the user took off a task, which are not added again when an agent mentions them.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn get_dismissed_artifacts(&self, task_id: &str) -> Result<Vec<String>> {
        let stored = self.text(
            "SELECT dismissed_artifacts FROM tasks WHERE id = ?",
            task_id,
        )?;
        Ok(parse_string_list(stored.as_deref()))
    }

    fn write_artifact_changes(
        &self,
        task_id: &str,
        changes: &TaskArtifactChanges,
        now: &str,
    ) -> Result<Option<ArtifactMergeResult>> {
        let sql = "SELECT artifacts, dismissed_artifacts FROM tasks WHERE id = ?";
        let stored: Option<(Option<String>, Option<String>)> =
            first(self.connection, sql, [task_id], |row| {
                Ok((at(row, 0)?, at(row, 1)?))
            })?;
        let Some((artifacts, dismissed)) = stored else {
            return Ok(None);
        };
        let state = ArtifactState {
            artifacts: parse_stored_artifacts(artifacts.as_deref()),
            dismissed: parse_string_list(dismissed.as_deref()),
        };
        let mut result = apply_artifact_changes(&state, changes, now);
        self.borrow_names(task_id, &mut result)?;
        if result.changed {
            let artifacts = stored_artifacts_text(&result.state.artifacts)
                .map_err(|error| RepositoryError::Failed(error.to_string()))?;
            self.change(
                "UPDATE tasks SET artifacts = ?, dismissed_artifacts = ? WHERE id = ?",
                [&artifacts, &as_json(&result.state.dismissed)?, task_id],
            )?;
        }
        Ok(Some(result))
    }

    /// Gives an added artifact with no name the one it has on another task.
    fn borrow_names(&self, task_id: &str, result: &mut ArtifactMergeResult) -> Result<()> {
        let wanted: HashSet<String> = result
            .added
            .iter()
            .filter(|artifact| artifact.name.is_none())
            .map(|artifact| artifact_key(&artifact.url))
            .collect();
        if wanted.is_empty() {
            return Ok(());
        }
        let lists = self.lists_with_artifacts(task_id, &wanted)?;
        let names = artifact_names_by_key(lists.iter().map(Vec::as_slice), &wanted);
        let unnamed = result.added.clone();
        if borrow_artifact_names(&mut result.added, &names) {
            for (was, is) in unnamed.iter().zip(&result.added) {
                for artifact in result
                    .state
                    .artifacts
                    .iter_mut()
                    .filter(|artifact| *artifact == was)
                {
                    artifact.clone_from(is);
                }
            }
        }
        Ok(())
    }

    /// The artifacts of every other task that mentions one of these links, the oldest task first.
    fn lists_with_artifacts(
        &self,
        task_id: &str,
        keys: &HashSet<String>,
    ) -> Result<Vec<Vec<TaskArtifact>>> {
        let mut needles: HashSet<String> = HashSet::new();
        for url in keys.iter().filter_map(|key| parse_artifact_url(key)) {
            let path = url.path().trim_end_matches('/');
            // A path this short is in too many links.
            if path.len() < 8 {
                needles.insert(url.host_str().unwrap_or_default().to_lowercase());
                continue;
            }
            needles.insert(path.to_lowercase());
            // A stored link may have the path as its page wrote it.
            needles.extend(crate::js::decode_uri(path).map(|path| path.to_lowercase()));
        }
        let sql = "SELECT id, created_at, artifacts FROM tasks WHERE id <> ? AND artifacts <> '[]' AND instr(lower(artifacts), ?) > 0";
        let mut rows: HashMap<String, (String, String)> = HashMap::new();
        for needle in &needles {
            rows.extend(all(self.connection, sql, [task_id, needle], |row| {
                Ok((at(row, 0)?, (at(row, 1)?, at(row, 2)?)))
            })?);
        }
        let mut rows: Vec<(String, String, String)> = rows
            .into_iter()
            .map(|(id, (created_at, artifacts))| (created_at, id, artifacts))
            .collect();
        rows.sort_unstable();
        Ok(rows
            .iter()
            .map(|(.., artifacts)| parse_stored_artifacts(Some(artifacts)))
            .collect())
    }

    fn detect_description_artifacts(
        &self,
        task: &Task,
        now: &str,
    ) -> Result<Option<ArtifactMergeResult>> {
        let links = find_named_artifact_links(&task.description, true);
        if links.is_empty() {
            return Ok(None);
        }
        let changes = TaskArtifactChanges {
            add: Some(links),
            source: Some(TaskArtifactSource::Detected.into()),
            ..TaskArtifactChanges::default()
        };
        self.write_artifact_changes(&task.id, &changes, now)
    }

    /// Puts a task in a workflow, or takes it out. A workflow needs the task's automations, so they are turned
    /// on.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_workflow_membership(
        &self,
        task_id: &str,
        membership: Option<&TaskWorkflowMembership>,
    ) -> Result<()> {
        let Some(membership) = membership else {
            return self.change(clear_workflow_columns!("id = ?"), [task_id]);
        };
        write_transaction(self.connection, |_| {
            self.write_workflow_columns(task_id, membership)?;
            self.change(
                "UPDATE tasks SET automations_disabled = 0 WHERE id = ? AND automations_disabled = 1",
                [task_id],
            )
        })
    }

    /// Sets which columns a workflow's task goes through.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_route(
        &self,
        task_id: &str,
        start_swimlane_id: Option<&str>,
        last_swimlane_id: Option<&str>,
        skipped_swimlane_ids: &[String],
    ) -> Result<()> {
        let skipped = stored_list(skipped_swimlane_ids)?;
        self.change(
            "UPDATE tasks SET route_start_swimlane_id = ?, route_last_swimlane_id = ?, skipped_swimlane_ids = ? WHERE id = ?",
            (start_swimlane_id, last_swimlane_id, skipped, task_id),
        )
    }

    /// Sets the columns where a workflow's task waits for a person.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn set_waits(&self, task_id: &str, wait_swimlane_ids: &[String]) -> Result<()> {
        self.change(
            "UPDATE tasks SET wait_swimlane_ids = ? WHERE id = ?",
            (stored_list(wait_swimlane_ids)?, task_id),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_canvas_position(
        &self,
        task_id: &str,
        canvas_x: Option<Number>,
        canvas_y: Option<Number>,
    ) -> Result<()> {
        self.change(
            "UPDATE tasks SET canvas_x = ?, canvas_y = ? WHERE id = ?",
            (
                canvas_x.map(Number::get),
                canvas_y.map(Number::get),
                task_id,
            ),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_plan_approval(
        &self,
        task_id: &str,
        plan_approval: Option<PlanApproval>,
    ) -> Result<()> {
        self.change(
            "UPDATE tasks SET plan_approval = ? WHERE id = ?",
            (plan_approval.map(PlanApproval::as_str), task_id),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn workflow_ids_on_board(&self) -> Result<IndexSet<String>> {
        let sql = "SELECT DISTINCT workflow_id FROM tasks WHERE workflow_id IS NOT NULL";
        let ids: Vec<String> = column_of_all(self.connection, sql, [])?;
        Ok(ids.into_iter().collect())
    }

    /// A workflow's tasks on this board, archived ones included.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_by_workflow(&self, workflow_id: &str) -> Result<Vec<Task>> {
        self.many(
            "WHERE t.workflow_id = ? ORDER BY t.display_id ASC",
            [workflow_id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn list_workflow_memberships(&self) -> Result<Vec<WorkflowOnBoard>> {
        let sql = "SELECT DISTINCT workflow_id, workflow_project_id FROM tasks WHERE workflow_id IS NOT NULL";
        Ok(all(
            self.connection,
            sql,
            [],
            |row| from_row!(row => WorkflowOnBoard { workflow_id, workflow_project_id }),
        )?)
    }

    /// Takes every task out of its workflow. Answers how many.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn release_all_workflow_members(&self) -> Result<usize> {
        Ok(run(
            self.connection,
            clear_workflow_columns!("workflow_id IS NOT NULL"),
            [],
        )?)
    }

    /// Takes the tasks out of the workflows that live in a project. Answers how many.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn release_members_of_home(&self, home_project_id: &str) -> Result<usize> {
        Ok(run(
            self.connection,
            clear_workflow_columns!("workflow_project_id = ?"),
            [home_project_id],
        )?)
    }

    fn write_workflow_columns(
        &self,
        task_id: &str,
        membership: &TaskWorkflowMembership,
    ) -> Result<()> {
        self.change(
            "UPDATE tasks SET workflow_id = ?, workflow_project_id = ?, route_start_swimlane_id = ?, route_last_swimlane_id = ?, skipped_swimlane_ids = ?, wait_swimlane_ids = ?, canvas_x = ?, canvas_y = ?, plan_approval = ? WHERE id = ?",
            params![
                membership.workflow_id,
                membership.workflow_project_id,
                membership.route_start_swimlane_id,
                membership.route_last_swimlane_id,
                stored_list(&membership.skipped_swimlane_ids)?,
                stored_list(&membership.wait_swimlane_ids)?,
                membership.canvas_x.map(Number::get),
                membership.canvas_y.map(Number::get),
                membership.plan_approval.as_ref().map(OrUnknown::as_str),
                task_id,
            ],
        )
    }

    /// Changes what `input` has.
    ///
    /// # Errors
    /// When there is no such task, or `SQLite` fails.
    pub fn update(&self, input: TaskUpdateInput) -> Result<Task> {
        write_transaction(self.connection, |_| self.update_within_transaction(input))
    }

    fn update_within_transaction(&self, input: TaskUpdateInput) -> Result<Task> {
        let mut task = self.existing(&input.id)?;
        let requested = RequestedExclusiveFields {
            sets_profile: matches!(input.profile_id, Some(Some(_))),
            sets_own_setting: matches!(input.agent_override, Some(Some(_)))
                || matches!(input.model_override, Some(Some(_)))
                || matches!(input.effort_override, Some(Some(_)))
                || matches!(input.permission_mode, Some(Some(_))),
            run_mode: input.run_mode.as_ref().and_then(OrUnknown::known),
        };
        let forgets_branch = matches!(input.branch_name, Some(None));
        let has_new_description = input
            .description
            .as_ref()
            .is_some_and(|description| *description != task.description);
        macro_rules! take {
            ($($field:ident),* $(,)?) => {
                $(if let Some(value) = input.$field {
                    task.$field = value;
                })*
            };
        }
        take!(
            agent_override,
            model_override,
            effort_override,
            permission_mode,
            title,
            description,
            swimlane_id,
            position,
            agent,
            session_id,
            worktree_path,
            branch_name,
            pr_number,
            pr_url,
            pr_state,
            pr_merge_readiness,
            pr_head_sha,
            pr_head_branch,
            pr_head_repository,
            pr_maintainer_can_push,
            pr_head_local_sha,
            head_sha,
            pushed_branch,
            base_branch,
            resolved_base_branch,
            use_worktree,
            labels,
            priority,
            profile_id,
            run_mode,
            automations_disabled,
        );
        task.updated_at = self.stamps.now();
        let exclusive = apply_profile_exclusivity(exclusive_fields(&task), requested);
        task.agent_override = exclusive.agent_override;
        task.model_override = exclusive.model_override;
        task.effort_override = exclusive.effort_override;
        task.permission_mode = exclusive.permission_mode;
        task.profile_id = exclusive.profile_id;
        task.run_mode = exclusive.run_mode;
        self.write(&task, forgets_branch)?;
        if let Some(changes) = &input.artifact_changes
            && let Some(result) =
                self.write_artifact_changes(&task.id, changes, &task.updated_at)?
        {
            task.artifacts = result.state.artifacts;
        }
        if has_new_description
            && let Some(result) = self.detect_description_artifacts(&task, &task.updated_at)?
        {
            task.artifacts = result.state.artifacts;
        }
        if let Some(changes) = &input.issue_link_changes {
            let owner = IssueLinkOwner::Task(&task.id);
            if self.links().apply(owner, changes)? {
                task.issue_links = self.links().list(owner)?;
            }
        }
        Ok(task)
    }

    /// Writes every column an update can touch. A task that forgets its branch forgets where it began.
    fn write(&self, task: &Task, forgets_branch: bool) -> Result<()> {
        self.change(
            "UPDATE tasks SET title = ?, description = ?, swimlane_id = ?, position = ?, agent = ?, session_id = ?, worktree_path = ?, branch_name = ?, pr_number = ?, pr_url = ?, pr_state = ?, pr_merge_readiness = ?, pr_head_sha = ?, pr_head_branch = ?, pr_head_repository = ?, pr_maintainer_can_push = ?, pr_head_local_sha = ?, head_sha = ?, pushed_branch = ?, base_branch = ?, resolved_base_branch = ?, use_worktree = ?, labels = ?, priority = ?, model_override = ?, effort_override = ?, agent_override = ?, permission_mode = ?, profile_id = ?, run_mode = ?, automations_disabled = ?, updated_at = ?,
               fork_point_sha = CASE WHEN ? = 1 THEN NULL ELSE fork_point_sha END
             WHERE id = ?",
            params![
                task.title,
                task.description,
                task.swimlane_id,
                task.position.get(),
                task.agent,
                task.session_id,
                task.worktree_path,
                task.branch_name,
                task.pr_number.map(Number::get),
                task.pr_url,
                task.pr_state.as_ref().map(OrUnknown::as_str),
                task.pr_merge_readiness.as_ref().map(OrUnknown::as_str),
                task.pr_head_sha,
                task.pr_head_branch,
                task.pr_head_repository,
                task.pr_maintainer_can_push,
                task.pr_head_local_sha,
                task.head_sha,
                task.pushed_branch,
                task.base_branch,
                task.resolved_base_branch,
                task.use_worktree.map(Number::get),
                as_json(&task.labels)?,
                task.priority.get(),
                task.model_override,
                task.effort_override,
                task.agent_override,
                task.permission_mode.as_ref().map(OrUnknown::as_str),
                task.profile_id,
                task.run_mode.as_str(),
                task.automations_disabled,
                task.updated_at,
                forgets_branch,
                task.id,
            ],
        )
    }

    /// Changes the model and the effort alone, for a session that runs.
    ///
    /// # Errors
    /// When there is no such task, or `SQLite` fails.
    pub fn update_overrides(&self, task_id: &str, overrides: TaskOverrides<'_>) -> Result<()> {
        let task = self.existing(task_id)?;
        let mut next = exclusive_fields(&task);
        if let Some(model) = overrides.model_override {
            next.model_override = model.map(str::to_owned);
        }
        if let Some(effort) = overrides.effort_override {
            next.effort_override = effort.map(str::to_owned);
        }
        let requested = RequestedExclusiveFields {
            sets_own_setting: matches!(overrides.model_override, Some(Some(_)))
                || matches!(overrides.effort_override, Some(Some(_))),
            ..RequestedExclusiveFields::default()
        };
        let next = apply_profile_exclusivity(next, requested);
        self.change(
            "UPDATE tasks SET model_override = ?, effort_override = ?, profile_id = ?, run_mode = ?, updated_at = ? WHERE id = ?",
            (
                next.model_override,
                next.effort_override,
                next.profile_id,
                next.run_mode.as_str(),
                self.stamps.now(),
                task_id,
            ),
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn set_detail_view_state(
        &self,
        task_id: &str,
        detail_view_state: Option<&str>,
    ) -> Result<()> {
        self.change(
            "UPDATE tasks SET detail_view_state = ? WHERE id = ?",
            (detail_view_state, task_id),
        )
    }

    /// Moves a task to a place in a column, or after its last task. A move within a column leaves no record.
    ///
    /// # Errors
    /// When there is no such task or column, or `SQLite` fails.
    pub fn move_to(&self, input: &TaskMoveInput, provenance: &TaskMoveProvenance) -> Result<()> {
        let task = self.existing(&input.task_id)?;
        let target = &input.target_swimlane_id;
        write_transaction(self.connection, |_| {
            let position = match input.target_position {
                Some(position) => position,
                None => self.next_position_in_swimlane(target)?,
            };
            self.close_gap(&task)?;
            self.change(
                "UPDATE tasks SET position = position + 1 WHERE swimlane_id = ? AND position >= ?",
                (target, position.get()),
            )?;
            self.change(
                "UPDATE tasks SET swimlane_id = ?, position = ?, updated_at = ? WHERE id = ?",
                (target, position.get(), self.stamps.now(), &task.id),
            )?;
            if task.swimlane_id != *target {
                self.record_move(&task.id, Some(&task.swimlane_id), target, provenance)?;
            }
            Ok(())
        })
    }

    /// Moves the tasks after this one up.
    fn close_gap(&self, task: &Task) -> Result<()> {
        self.change(
            "UPDATE tasks SET position = position - 1 WHERE swimlane_id = ? AND position > ?",
            (&task.swimlane_id, task.position.get()),
        )
    }

    /// The tasks in columns that limit their agents.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_capped_column_tasks(&self) -> Result<Vec<CappedColumnTask>> {
        TaskMoveRepository::new(self.connection).list_capped_column_tasks()
    }

    fn record_move(
        &self,
        task_id: &str,
        from_swimlane_id: Option<&str>,
        to_swimlane_id: &str,
        provenance: &TaskMoveProvenance,
    ) -> Result<()> {
        let owner_requested = provenance.origin == TaskMoveRecordOrigin::Agent
            && provenance.owner_requested == Some(true);
        self.change(
            "INSERT INTO task_moves (id, task_id, from_swimlane_id, to_swimlane_id, origin, reason, owner_requested, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                self.stamps.new_id(),
                task_id,
                from_swimlane_id,
                to_swimlane_id,
                provenance.origin.as_str(),
                provenance.reason.as_ref().and_then(Option::as_ref),
                owner_requested,
                self.stamps.now(),
            ],
        )
    }

    /// Numbers a column's tasks in the order of `ordered_task_ids`. One in another column is passed over.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn reorder_within_swimlane(
        &self,
        swimlane_id: &str,
        ordered_task_ids: &[String],
    ) -> Result<()> {
        write_transaction(self.connection, |_| {
            for (position, id) in (0_i64..).zip(ordered_task_ids) {
                self.change(
                    "UPDATE tasks SET position = ?1 WHERE id = ?2 AND swimlane_id = ?3 AND position != ?1",
                    (position, id, swimlane_id),
                )?;
            }
            Ok(())
        })
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn archive(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE tasks SET archived_at = ?1, updated_at = ?1 WHERE id = ?2",
            [&self.stamps.now(), id],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn clear_archived(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE tasks SET archived_at = NULL, updated_at = ? WHERE id = ?",
            [&self.stamps.now(), id],
        )
    }

    /// Records what came of the message a column sent the task's agent.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn record_auto_command_outcome(
        &self,
        id: &str,
        state: AutoCommandState,
        command: &str,
        error: Option<&str>,
    ) -> Result<()> {
        self.change(
            "UPDATE tasks SET auto_command_state = ?, auto_command_text = ?, auto_command_error = ?, auto_command_at = ? WHERE id = ?",
            (state.as_str(), command, error, self.stamps.now(), id),
        )
    }

    /// Puts an archived task back on the board. `None` when there is no such task.
    ///
    /// # Errors
    /// When there is no such column, or `SQLite` fails.
    pub fn unarchive(
        &self,
        id: &str,
        target_swimlane_id: &str,
        position: Number,
    ) -> Result<Option<Task>> {
        let before = self.get_by_id(id)?;
        let now = self.stamps.now();
        write_transaction(self.connection, |_| {
            self.change(
                "UPDATE tasks SET archived_at = NULL, swimlane_id = ?, position = ?, updated_at = ? WHERE id = ?",
                (target_swimlane_id, position.get(), &now, id),
            )?;
            if let Some(before) = &before {
                let provenance = moved_by(TaskMoveRecordOrigin::Unarchive);
                self.record_move(
                    id,
                    Some(&before.swimlane_id),
                    target_swimlane_id,
                    &provenance,
                )?;
            }
            Ok::<_, RepositoryError>(())
        })?;
        self.get_by_id(id)
    }

    /// The archived tasks, the last archived first.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_archived(&self) -> Result<Vec<Task>> {
        self.many(
            "WHERE t.archived_at IS NOT NULL ORDER BY t.archived_at DESC",
            [],
        )
    }

    /// # Errors
    /// When `SQLite` fails.
    pub fn count_all(&self) -> Result<Number> {
        self.count("SELECT COUNT(*) FROM tasks")
    }

    /// How many tasks are archived, of one board or of all.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn count_archived(&self, board_id: Option<&str>) -> Result<Number> {
        let Some(board_id) = board_id else {
            return self.count("SELECT COUNT(*) FROM tasks WHERE archived_at IS NOT NULL");
        };
        let sql = "SELECT COUNT(*) FROM tasks WHERE archived_at IS NOT NULL AND swimlane_id IN (SELECT id FROM swimlanes WHERE board_id = ?)";
        let count = first(self.connection, sql, [board_id], |row| at(row, 0))?;
        Ok(count.unwrap_or(Number::ZERO))
    }

    /// The last archived tasks of each board, up to 100 of each, with how many there are and the labels of the rest.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_archived_preview(&self, limit: Number) -> Result<BoardArchivedPreview> {
        let total_count = self.count_archived(None)?;
        let (tasks, older_count_by_board) = self.newest_archived(limit, total_count)?;
        let shown: HashSet<&String> = tasks.iter().map(|task| &task.id).collect();
        let sql = "SELECT id, labels FROM tasks WHERE archived_at IS NOT NULL";
        let rows: Vec<(String, String)> = all(self.connection, sql, [], |row| {
            Ok((at(row, 0)?, at(row, 1)?))
        })?;
        let older: Vec<Vec<String>> = rows
            .iter()
            .filter(|(id, _)| !shown.contains(id))
            .map(|(_, labels)| parse_string_list(Some(labels)))
            .collect();
        let tally = tally_label_usage(older.iter().map(|labels| Some(labels.as_slice())));
        let counts = tally.counts.into_iter();
        Ok(BoardArchivedPreview {
            total_count,
            older_count_by_board,
            older_label_counts: counts
                .map(|(label, count)| {
                    (
                        label,
                        Number::from(i64::try_from(count).unwrap_or(i64::MAX)),
                    )
                })
                .collect(),
            tasks,
        })
    }

    /// The last archived tasks of each board, and how many more each board has.
    fn newest_archived(
        &self,
        limit: Number,
        total_count: Number,
    ) -> Result<(Vec<Task>, IndexMap<String, Number>)> {
        let limit = page_size(limit);
        let columns: Vec<(String, Option<String>)> = all(
            self.connection,
            "SELECT id, board_id FROM swimlanes",
            [],
            |row| Ok((at(row, 0)?, at(row, 1)?)),
        )?;
        let mut columns_by_board: IndexMap<String, Vec<String>> = IndexMap::new();
        for (id, board_id) in columns {
            let board_id = board_id.unwrap_or_default();
            columns_by_board.entry(board_id).or_default().push(id);
        }
        let mut older = IndexMap::new();
        let mut keep_older = |board_id: &str, count: Number| {
            if count.get() > limit {
                older.insert(board_id.to_owned(), Number::new(count.get() - limit));
            }
        };
        if columns_by_board.len() <= 1 {
            let tasks = self.many(
                "WHERE t.archived_at IS NOT NULL ORDER BY t.archived_at DESC LIMIT ?",
                [limit],
            )?;
            if let Some(board_id) = columns_by_board.keys().next() {
                keep_older(board_id, total_count);
            }
            return Ok((tasks, older));
        }
        // Every load of a board runs this, so both reads per board stay inside `idx_tasks_archived_by_column`.
        let mut newest: Vec<String> = Vec::new();
        for (board_id, columns) in &columns_by_board {
            let on_board = format!(
                "FROM tasks WHERE swimlane_id IN ({}) AND archived_at IS NOT NULL",
                places(columns.len())
            );
            let count: Option<Number> = first(
                self.connection,
                &format!("SELECT COUNT(*) {on_board}"),
                params_from_iter(columns),
                |row| at(row, 0),
            )?;
            keep_older(board_id, count.unwrap_or(Number::ZERO));
            // The limit is a whole number of up to three digits, so it stands in the text.
            newest.extend(column_of_all::<String>(
                self.connection,
                &format!("SELECT id {on_board} ORDER BY archived_at DESC LIMIT {limit}"),
                params_from_iter(columns),
            )?);
        }
        let tasks = self.many(
            &format!(
                "WHERE t.id IN ({}) ORDER BY t.archived_at DESC",
                places(newest.len())
            ),
            params_from_iter(&newest),
        )?;
        Ok((tasks, older))
    }

    /// Up to 100 archived tasks from `offset` on, with how many there are.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_archived_page(
        &self,
        limit: Number,
        offset: Number,
    ) -> Result<ArchivedTasksPreview> {
        Ok(ArchivedTasksPreview {
            total_count: self.count_archived(None)?,
            tasks: self.many(
                "WHERE t.archived_at IS NOT NULL ORDER BY t.archived_at DESC LIMIT ? OFFSET ?",
                [page_size(limit), offset.get().floor().max(0.0)],
            )?,
        })
    }

    /// Every task in a column, archived ones included.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn list_all_in_swimlane(&self, swimlane_id: &str) -> Result<Vec<Task>> {
        self.many(
            "WHERE t.swimlane_id = ? ORDER BY t.position ASC",
            [swimlane_id],
        )
    }

    /// Answers how many tasks had the label.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn rename_label(&self, old_name: &str, new_name: &str) -> Result<usize> {
        let now = self.stamps.now();
        rename_label(self.connection, Labelled::Tasks, old_name, new_name, &now)
    }

    /// Gives each task the level `new_level` has for its own. Answers how many changed.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn remap_priorities(&self, new_level: impl Fn(Number) -> Option<Number>) -> Result<usize> {
        let now = self.stamps.now();
        remap_priorities(self.connection, Labelled::Tasks, new_level, &now)
    }

    /// Answers how many tasks had the label.
    ///
    /// # Errors
    /// When `SQLite` fails.
    pub fn delete_label(&self, name: &str) -> Result<usize> {
        delete_label(self.connection, Labelled::Tasks, name, &self.stamps.now())
    }

    /// Deletes a task with its links, and gives its dev server ports back.
    ///
    /// # Errors
    /// When `SQLite` fails. A link in another project that could not be removed does not stop it.
    pub fn delete(
        &self,
        id: &str,
        dev_ports: DevPortRepository<'_>,
        home_links: &WorkflowHomeLinks,
    ) -> Result<()> {
        let Some(task) = self.get_by_id(id)? else {
            return Ok(());
        };
        write_transaction(self.connection, |_| {
            self.change("DELETE FROM session_messages_sent WHERE task_id = ?", [id])?;
            self.change("DELETE FROM tasks WHERE id = ?", [id])?;
            self.change("DELETE FROM task_issue_links WHERE task_id = ?", [id])?;
            self.close_gap(&task)?;
            if task.workflow_id.is_some() {
                let sql =
                    "DELETE FROM task_links WHERE blocker_task_id = ?1 OR blocked_task_id = ?1";
                self.change(sql, [id])?;
            }
            Ok::<_, RepositoryError>(())
        })?;
        if task.workflow_id.is_some()
            && task.workflow_project_id.is_some()
            && let Err(error) = home_links.remove(&task)
        {
            let start: String = id.chars().take(8).collect();
            tracing::warn!(
                "[TaskRepository] Could not remove the links of deleted task {start} in its workflow's home: {error}"
            );
        }
        dev_ports.release_by_task_id(id);
        Ok(())
    }

    fn links(&self) -> IssueLinkRepository<'a> {
        IssueLinkRepository::new(self.connection, self.stamps)
    }

    fn existing(&self, id: &str) -> Result<Task> {
        match self.get_by_id(id)? {
            Some(task) => Ok(task),
            None => refused(format!("Task {id} not found")),
        }
    }

    fn one(&self, filter: &str, values: impl Params) -> Result<Option<Task>> {
        Ok(first(self.connection, &select(filter), values, read)?)
    }

    fn many(&self, filter: &str, values: impl Params) -> Result<Vec<Task>> {
        Ok(all(self.connection, &select(filter), values, read)?)
    }

    /// A column of text of one row.
    fn text(&self, sql: &str, id: &str) -> Result<Option<String>> {
        let text: Option<Option<String>> = first(self.connection, sql, [id], |row| at(row, 0))?;
        Ok(text.flatten())
    }

    fn count(&self, sql: &str) -> Result<Number> {
        let count = first(self.connection, sql, [], |row| at(row, 0))?;
        Ok(count.unwrap_or(Number::ZERO))
    }

    fn change(&self, sql: &str, values: impl Params) -> Result<()> {
        run(self.connection, sql, values)?;
        Ok(())
    }
}

/// A query for whole tasks.
fn select(filter: &str) -> String {
    format!(
        "SELECT t.*, COALESCE(ac.cnt, 0) as attachment_count, {ISSUE_LINKS_SELECT_COLUMN}
         FROM tasks t
         LEFT JOIN (
           SELECT task_id, COUNT(*) as cnt
           FROM task_attachments
           GROUP BY task_id
         ) ac ON ac.task_id = t.id
         {filter}"
    )
}

/// A move with nothing said about it but who made it.
fn moved_by(origin: TaskMoveRecordOrigin) -> TaskMoveProvenance {
    TaskMoveProvenance {
        origin: origin.into(),
        reason: None,
        owner_requested: None,
    }
}
