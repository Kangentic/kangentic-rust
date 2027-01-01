//! `task-delete.ts`: a task goes, with all it had.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_config::config::ConfigManager;
use kangentic_config::databases::LentGlobal;
use kangentic_db_repositories::{
    DevPortListeners, DevPortRepository, RepositoryError, TaskRepository, WorkflowHomeLinks,
};
use kangentic_shared_types::Task;
use kangentic_workflows::service::service_app::TaskRemovals;
use kangentic_workflows::{WorkflowError, Workflows};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::app::Failure;
use crate::cleanup::task_cleanup::{CleanupOptions, ProjectOfTask, TaskCleanup};
use crate::detach;

/// `removeTaskArtifacts`. It never fails.
pub trait TaskArtifacts {
    fn remove(&self, project_path: Option<&str>, task_id: &str) -> LocalBoxFuture<'static, ()>;
}

impl TaskArtifacts for LocalArtifacts {
    fn remove(&self, project_path: Option<&str>, task_id: &str) -> LocalBoxFuture<'static, ()> {
        let artifacts = self.clone();
        let (project_path, task_id) = (project_path.map(str::to_owned), task_id.to_owned());
        Box::pin(async move {
            artifacts
                .remove_task_artifacts(project_path.as_deref(), &task_id)
                .await;
        })
    }
}

/// `autoNameAskedTaskIds`: the tasks that the user was asked about naming, which the settings keep.
pub trait AskedTaskIds {
    fn read(&self) -> Vec<String>;

    fn save(&self, task_ids: Vec<String>);
}

impl AskedTaskIds for ConfigManager {
    fn read(&self) -> Vec<String> {
        let config = self.load();
        let task_ids = config
            .get("autoNameAskedTaskIds")
            .and_then(|ids: &Value| ids.as_array());
        let task_ids = task_ids.into_iter().flatten();
        task_ids
            .filter_map(|task_id: &Value| task_id.as_str().map(str::to_owned))
            .collect()
    }

    fn save(&self, task_ids: Vec<String>) {
        let change = [("autoNameAskedTaskIds".to_owned(), json!(task_ids))];
        Self::save(self, &change.into_iter().collect());
    }
}

/// `drainAutoNameAskedIds`: forgets the tasks that are gone.
pub fn drain_auto_name_asked_ids(asked: &dyn AskedTaskIds, task_ids: &[&str]) {
    if task_ids.is_empty() {
        return;
    }
    let current = asked.read();
    let count = current.len();
    let mut left = current;
    left.retain(|task_id| !task_ids.contains(&task_id.as_str()));
    if left.len() < count {
        asked.save(left);
    }
}

/// The linked tasks, as far as a task that goes tells them.
pub trait WorkflowNews {
    /// `wakeWorkflowEngine`
    fn wake(&self);

    /// `notifyWorkflowOfTask`
    fn task_changed(&self, task: Option<&Task>, project_id: Option<&str>);
}

impl WorkflowNews for Workflows {
    fn wake(&self) {
        self.wake_engine(None);
    }

    fn task_changed(&self, task: Option<&Task>, project_id: Option<&str>) {
        self.notify_workflow_of_task(task, project_id);
    }
}

#[derive(Clone)]
pub struct TaskDeletion {
    pub cleanup: TaskCleanup,
    pub artifacts: Rc<dyn TaskArtifacts>,
    pub asked: Rc<dyn AskedTaskIds>,
    pub workflows: Rc<dyn WorkflowNews>,
    pub global: Rc<dyn LentGlobal>,
    pub dev_ports: Arc<DevPortListeners>,
    pub home_links: Arc<WorkflowHomeLinks>,
}

/// Whether a task may still go, once nothing else works on it.
pub type OnlyIf<'a> = &'a dyn Fn(&Task) -> bool;

impl TaskDeletion {
    /// `deleteTaskWithCleanup`: false when `only_if` refuses. A task that is not there is no failure.
    ///
    /// # Errors
    /// When the project's database is not open, or its rows cannot be changed.
    pub async fn delete_task_with_cleanup(
        &self,
        project_id: Option<&str>,
        project_path: Option<&str>,
        task_id: &str,
        only_if: Option<OnlyIf<'_>>,
    ) -> Result<bool, Failure> {
        let repos = &self.cleanup.repos;
        drop(repos.of(project_id)?);
        // The project may be another one by the time the lock is free.
        let meant = repos.meant(project_id).unwrap_or_default();
        let rows = repos.rows(&meant);
        let deleted = {
            let _lock = self.cleanup.locks.lock(task_id).await;
            let task = rows.read(|connection, stamps| {
                TaskRepository::new(connection, stamps).get_by_id(task_id)
            })?;
            if let (Some(task), Some(only_if)) = (&task, only_if)
                && !only_if(task)
            {
                return Ok(false);
            }
            if let Some(task) = &task {
                repos
                    .kept(&meant)?
                    .attachments()
                    .delete_by_task_id(task_id)?;
                let project = ProjectOfTask {
                    id: project_id,
                    path: project_path,
                };
                self.cleanup
                    .cleanup_task_resources(task, &rows, project, &CleanupOptions::default())
                    .await?;
            }
            rows.read(|connection, _| self.delete_task_row(connection, task_id))?;
            task
        };
        if deleted.is_some() {
            let removing = self.artifacts.remove(project_path, task_id);
            detach(&*self.cleanup.background, removing);
        }
        drain_auto_name_asked_ids(&*self.asked, &[task_id]);
        self.workflows.wake();
        self.workflows.task_changed(deleted.as_ref(), project_id);
        Ok(true)
    }

    /// `TaskRepository.delete`
    fn delete_task_row(
        &self,
        connection: &Connection,
        task_id: &str,
    ) -> Result<(), RepositoryError> {
        let repos = &self.cleanup.repos;
        let (stamps, log) = (&*repos.stamps, &*repos.failure_log);
        self.global.lend(&mut |global| {
            let dev_ports = DevPortRepository::new(global, stamps, &self.dev_ports, log);
            TaskRepository::new(connection, stamps).delete(task_id, dev_ports, &self.home_links)
        })
    }
}

impl TaskRemovals for TaskDeletion {
    fn delete<'a>(
        &'a self,
        project_id: &'a str,
        project_path: Option<&'a str>,
        task_id: &'a str,
        only_if: OnlyIf<'a>,
    ) -> LocalBoxFuture<'a, Result<bool, WorkflowError>> {
        Box::pin(async move {
            let deleting = self.delete_task_with_cleanup(
                Some(project_id),
                project_path,
                task_id,
                Some(only_if),
            );
            deleting.await.map_err(|error| match error.downcast() {
                Ok(error) => WorkflowError::Repository(*error),
                Err(error) => WorkflowError::App(error),
            })
        })
    }

    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<(), WorkflowError> {
        self.delete_task_row(database, task_id)
            .map_err(WorkflowError::Repository)
    }
}

impl fmt::Debug for TaskDeletion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskDeletion")
            .finish_non_exhaustive()
    }
}
