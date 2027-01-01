//! A person reopens a done task, which pauses its workflow until the task is done again: `workflow-reopen.ts`.

use indexmap::IndexMap;
use kangentic_shared_types::{
    Number, Task, Workflow, WorkflowReopenNoticeEvent, WorkflowReopenNoticeEventKind,
    WorkflowReopenedTask, WorkflowState,
};

use crate::error::{Result, WorkflowError};
use crate::service::PauseOptions;
use crate::service::first_eight;
use crate::service::home::given;
use crate::workflows::Workflows;

/// The tasks a reopen took out of Done in one workflow, so that a move that fails can take it back.
#[derive(Debug, Clone, PartialEq)]
pub struct ReopenRecord {
    pub home_project_id: String,
    pub workflow_id: String,
    pub entries: Vec<WorkflowReopenedTask>,
}

impl Workflows {
    /// `pauseForReopen`: pauses the workflow of each task that is about to leave Done.
    ///
    /// # Errors
    /// When a workflow cannot be paused. What was paused before it is resumed.
    pub async fn pause_for_reopen(
        &self,
        project_id: &str,
        tasks: &[Task],
    ) -> Result<Vec<ReopenRecord>> {
        let mut groups: IndexMap<(String, String), Vec<&Task>> = IndexMap::new();
        for task in tasks {
            let Some(workflow_id) = given(task.workflow_id.as_ref()) else {
                continue;
            };
            let home_project_id = task.workflow_project_id.as_deref().unwrap_or(project_id);
            let key = (home_project_id.to_owned(), workflow_id.to_owned());
            groups.entry(key).or_default().push(task);
        }
        let mut records: Vec<ReopenRecord> = Vec::new();
        for ((home_project_id, workflow_id), reopened) in groups {
            let reopened_at = self.app.stamps.now();
            let entries = reopened.iter().map(|task| WorkflowReopenedTask {
                task_id: task.id.clone(),
                reopened_at: reopened_at.clone(),
            });
            let record = ReopenRecord {
                home_project_id,
                workflow_id,
                entries: entries.collect(),
            };
            match self.record_reopen(&record, &reopened).await {
                Ok(true) => records.push(record),
                Ok(false) => {}
                Err(error) => {
                    records.push(record);
                    self.undo_reopen(project_id, &records).await;
                    return Err(error);
                }
            }
        }
        Ok(records)
    }

    /// Whether the workflow waits for the tasks now.
    async fn record_reopen(&self, record: &ReopenRecord, reopened: &[&Task]) -> Result<bool> {
        let workflow = self.stored_workflow(&record.home_project_id, &record.workflow_id)?;
        let Some(workflow) = workflow else {
            return Ok(false);
        };
        if workflow.state == WorkflowState::Running && self.pause_here(record, reopened).await? {
            return Ok(true);
        }
        self.append_reopened(record)
    }

    /// `pausedHere`: no when the workflow stopped running in the meantime.
    async fn pause_here(&self, record: &ReopenRecord, reopened: &[&Task]) -> Result<bool> {
        let options = PauseOptions {
            caller_session_id: None,
            reopened_tasks: &record.entries,
        };
        let (home_project_id, workflow_id) = (&record.home_project_id, &record.workflow_id);
        let source = "a done task being reopened";
        match self
            .pause_workflow(home_project_id, workflow_id, source, options)
            .await
        {
            Ok(_) => {}
            Err(WorkflowError::Request(_)) => return Ok(false),
            Err(error) => return Err(error),
        }
        let display_ids = reopened.iter().map(|task| task.display_id).collect();
        let kind = WorkflowReopenNoticeEventKind::Paused;
        self.announce_reopen(home_project_id, workflow_id, kind, display_ids);
        Ok(true)
    }

    /// `appendReopened`: a workflow that waits for a reopened task waits for these too.
    fn append_reopened(&self, record: &ReopenRecord) -> Result<bool> {
        let database = self.database(&record.home_project_id)?;
        let workflows = self.workflows_in(&database);
        let Some(mut waited_on) = reopen_wait(workflows.get_by_id(&record.workflow_id)?) else {
            return Ok(false);
        };
        waited_on.retain(|entry| {
            !record
                .entries
                .iter()
                .any(|added| added.task_id == entry.task_id)
        });
        waited_on.extend(record.entries.iter().cloned());
        workflows.set_reopened_tasks(&record.workflow_id, Some(&waited_on))?;
        self.notify_changed(&record.home_project_id, &record.workflow_id);
        Ok(true)
    }

    /// `undoReopen`: takes back what [`pause_for_reopen`](Self::pause_for_reopen) did, for the tasks that never
    /// left Done.
    pub async fn undo_reopen(&self, project_id: &str, records: &[ReopenRecord]) {
        for record in records {
            if let Err(error) = self.undo_one_reopen(project_id, record).await {
                self.report(&error, "reopen_undo");
                tracing::warn!(
                    "[WORKFLOW] Could not take back the reopen of workflow {}: {error}",
                    first_eight(&record.workflow_id)
                );
            }
        }
    }

    async fn undo_one_reopen(&self, project_id: &str, record: &ReopenRecord) -> Result<()> {
        let (home_project_id, workflow_id) = (&record.home_project_id, &record.workflow_id);
        let workflow = self
            .workflows_in(&*self.database(home_project_id)?)
            .get_by_id(workflow_id)?;
        let Some(mut waited_on) = reopen_wait(workflow) else {
            return Ok(());
        };
        let mut never_left = Vec::new();
        for recorded in &record.entries {
            let current = waited_on
                .iter()
                .find(|entry| entry.task_id == recorded.task_id);
            if current == Some(recorded) && self.never_left_done(project_id, recorded)? {
                never_left.push(&recorded.task_id);
            }
        }
        if never_left.is_empty() {
            return Ok(());
        }
        waited_on.retain(|entry| !never_left.contains(&&entry.task_id));
        if !waited_on.is_empty() {
            self.workflows_in(&*self.database(home_project_id)?)
                .set_reopened_tasks(workflow_id, Some(&waited_on))?;
            self.notify_changed(home_project_id, workflow_id);
            return Ok(());
        }
        self.resume_workflow(home_project_id, workflow_id, "a reopen whose move failed")
            .await?;
        Ok(())
    }

    /// `stillInDoneFromBefore`
    fn never_left_done(&self, project_id: &str, entry: &WorkflowReopenedTask) -> Result<bool> {
        let Some(database) = self.existing_database(project_id)? else {
            return Ok(false);
        };
        let task = self.tasks_in(&database).get_by_id(&entry.task_id)?;
        let archived_at = task
            .as_ref()
            .and_then(|task| given(task.archived_at.as_ref()));
        Ok(archived_at.is_some_and(|at| at <= entry.reopened_at.as_str()))
    }

    /// `resumeAfterReopen`: the reopened tasks are done again. `waited_on` is what the caller saw the workflow
    /// wait for.
    ///
    /// # Errors
    /// When a database fails.
    pub async fn resume_after_reopen(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task_ids: &[String],
        waited_on: &[WorkflowReopenedTask],
    ) -> Result<()> {
        let display_ids = self.reopened_display_ids(home_project_id, workflow_id, task_ids)?;
        let workflow = self.stored_workflow(home_project_id, workflow_id)?;
        let stored = workflow.and_then(|workflow| workflow.reopened_tasks);
        if !stored.is_some_and(|stored| is_same_wait(&stored, waited_on)) {
            tracing::info!(
                "[WORKFLOW] The reopen wait of {} changed before its resume; the next pass reads it again",
                first_eight(workflow_id)
            );
            return Ok(());
        }
        let source = "its reopened tasks being back in Done";
        match self
            .resume_workflow(home_project_id, workflow_id, source)
            .await
        {
            Ok(_) => {}
            Err(WorkflowError::Request(reason)) => {
                self.forget_reopen_wait(home_project_id, workflow_id)?;
                tracing::info!(
                    "[WORKFLOW] Reopened tasks of {} are back in Done, but it did not resume: {reason}",
                    first_eight(workflow_id)
                );
                return Ok(());
            }
            Err(error) => return Err(error),
        }
        let kind = WorkflowReopenNoticeEventKind::Resumed;
        self.announce_reopen(home_project_id, workflow_id, kind, display_ids);
        Ok(())
    }

    /// `forgetReopenWait`: the workflow stays paused, as if a person had paused it.
    ///
    /// # Errors
    /// When the database fails.
    pub fn forget_reopen_wait(&self, home_project_id: &str, workflow_id: &str) -> Result<()> {
        let database = self.database(home_project_id)?;
        self.workflows_in(&database)
            .set_reopened_tasks(workflow_id, None)?;
        self.notify_changed(home_project_id, workflow_id);
        Ok(())
    }

    /// The numbers of the tasks that are still in the workflow, lowest first.
    fn reopened_display_ids(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task_ids: &[String],
    ) -> Result<Vec<Number>> {
        let mut tasks = self.workflow_tasks(home_project_id, workflow_id)?;
        tasks.retain(|entry| task_ids.contains(&entry.task.id));
        let mut display_ids: Vec<Number> =
            tasks.iter().map(|entry| entry.task.display_id).collect();
        display_ids.sort_by(|left, right| left.get().total_cmp(&right.get()));
        Ok(display_ids)
    }

    /// The workflow, or `None` when it or its project's database is gone.
    pub(crate) fn stored_workflow(
        &self,
        home_project_id: &str,
        workflow_id: &str,
    ) -> Result<Option<Workflow>> {
        match self.existing_database(home_project_id)? {
            Some(database) => Ok(self.workflows_in(&database).get_by_id(workflow_id)?),
            None => Ok(None),
        }
    }

    /// `announceReopenNotice`
    fn announce_reopen(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        kind: WorkflowReopenNoticeEventKind,
        task_display_ids: Vec<Number>,
    ) {
        let labels: Vec<String> = task_display_ids.iter().map(|id| format!("#{id}")).collect();
        let what = match kind {
            WorkflowReopenNoticeEventKind::Paused => "Paused",
            WorkflowReopenNoticeEventKind::Resumed => "Resumed",
        };
        tracing::info!(
            "[WORKFLOW] {what} workflow {} for reopened {}",
            first_eight(workflow_id),
            labels.join(", ")
        );
        self.app
            .notices
            .workflow_reopened(&WorkflowReopenNoticeEvent {
                project_id: home_project_id.to_owned(),
                workflow_id: workflow_id.to_owned(),
                kind,
                task_display_ids,
            });
    }
}

/// The reopened tasks that a paused workflow waits for.
fn reopen_wait(workflow: Option<Workflow>) -> Option<Vec<WorkflowReopenedTask>> {
    let workflow = workflow.filter(|workflow| workflow.state == WorkflowState::Paused)?;
    workflow.reopened_tasks
}

/// `sameWait`
fn is_same_wait(stored: &[WorkflowReopenedTask], waited_on: &[WorkflowReopenedTask]) -> bool {
    stored.len() == waited_on.len() && waited_on.iter().all(|entry| stored.contains(entry))
}
