//! `queue-snapshot.ts`: who waits for an agent slot, and in which line.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_db_repositories::CappedColumnTask;
use kangentic_shared_types::{Number, QueueColumnLine, QueueSnapshot, QueueTask};
use kangentic_transition_engine::spawn::column_capacity::{ColumnHolder, column_key};

use crate::app::{ColumnSlots, Failure, QueuedStart};
use crate::projects::project_repos::ProjectRepos;

/// `EMPTY_QUEUE_SNAPSHOT`
#[must_use]
pub const fn empty_queue_snapshot() -> QueueSnapshot {
    QueueSnapshot {
        columns: Vec::new(),
        global: Vec::new(),
    }
}

/// How a line names a task.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedTask {
    pub title: String,
    pub display_id: Number,
}

/// `QueueProjectReads`: what a line needs of a project.
pub trait QueueProject {
    fn name(&self) -> &str;

    fn capped_tasks(&self) -> &[CappedColumnTask];

    /// # Errors
    /// When the project's database cannot be read.
    fn task(&self, task_id: &str) -> Result<Option<NamedTask>, Failure>;
}

/// The projects of the line. Each project and each task is read once.
struct Projects<'a, Project> {
    read: &'a dyn Fn(&str) -> Result<Option<Project>, Failure>,
    projects: HashMap<String, Option<Project>>,
    tasks: HashMap<(String, String), Option<NamedTask>>,
}

impl<Project: QueueProject> Projects<'_, Project> {
    fn get(&mut self, project_id: &str) -> Result<Option<&Project>, Failure> {
        if !self.projects.contains_key(project_id) {
            let project = (self.read)(project_id)?;
            self.projects.insert(project_id.to_owned(), project);
        }
        Ok(self.projects.get(project_id).and_then(Option::as_ref))
    }

    fn capped(
        &mut self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<CappedColumnTask>, Failure> {
        let project = self.get(project_id)?;
        let capped = project.map(QueueProject::capped_tasks).unwrap_or_default();
        Ok(capped.iter().find(|task| task.task_id == task_id).cloned())
    }

    fn entry(
        &mut self,
        project_id: &str,
        task_id: &str,
        session_id: Option<&str>,
    ) -> Result<QueueTask, Failure> {
        let key = (project_id.to_owned(), task_id.to_owned());
        let known = self.tasks.get(&key).cloned();
        let project = self.get(project_id)?;
        let project_name = project.map(|project| project.name().to_owned());
        let task = match (known, project) {
            (Some(task), _) => task,
            (None, Some(project)) => project.task(task_id)?,
            (None, None) => None,
        };
        self.tasks.insert(key, task.clone());
        let (title, display_id) = task.map(|task| (task.title, task.display_id)).unzip();
        Ok(QueueTask {
            session_id: session_id.map(str::to_owned),
            task_id: task_id.to_owned(),
            project_id: project_id.to_owned(),
            project_name: project_name.unwrap_or_default(),
            title,
            display_id,
        })
    }

    /// Sorts by where the cards are. Two in one place stay as they were.
    fn sort_by_place<Item>(
        &mut self,
        project_id: &str,
        items: Vec<Item>,
        task_id: impl Fn(&Item) -> &str,
    ) -> Result<Vec<Item>, Failure> {
        let mut placed = Vec::with_capacity(items.len());
        for item in items {
            let capped = self.capped(project_id, task_id(&item))?;
            // Adding 0 makes -0 the same as 0, as it is in JavaScript.
            placed.push((capped.map_or(-1.0, |task| task.position.get() + 0.0), item));
        }
        placed.sort_by(|(left, _), (right, _)| left.total_cmp(right));
        Ok(placed.into_iter().map(|(_, item)| item).collect())
    }
}

/// `buildQueueSnapshot`. `read` answers `None` for a project that is not open.
///
/// # Errors
/// When a project cannot be read.
pub fn build_queue_snapshot<Project: QueueProject>(
    queued: &[QueuedStart],
    holders: &[ColumnHolder],
    read: &dyn Fn(&str) -> Result<Option<Project>, Failure>,
) -> Result<QueueSnapshot, Failure> {
    let mut projects = Projects {
        read,
        projects: HashMap::new(),
        tasks: HashMap::new(),
    };
    let mut lines: IndexMap<String, QueueColumnLine> = IndexMap::new();
    for start in queued.iter().filter(|start| !start.column_exempt) {
        let Some(capped) = projects.capped(&start.project_id, &start.task_id)? else {
            continue;
        };
        let task = projects.entry(&start.project_id, &start.task_id, Some(&start.id))?;
        let key = column_key(&start.project_id, &capped.swimlane_id);
        let line = lines.entry(key).or_insert_with(|| QueueColumnLine {
            project_id: start.project_id.clone(),
            swimlane_id: capped.swimlane_id,
            column_name: capped.swimlane_name,
            max_agents: capped.max_agents,
            holders: Vec::new(),
            waiting: Vec::new(),
        });
        line.waiting.push(task);
    }
    for line in lines.values_mut() {
        let project_id = line.project_id.as_str();
        let waiting = std::mem::take(&mut line.waiting);
        let waiting_ids: HashSet<String> =
            waiting.iter().map(|task| task.task_id.clone()).collect();
        line.waiting = projects.sort_by_place(project_id, waiting, |task| &task.task_id)?;
        let mut in_column = Vec::new();
        for holder in holders
            .iter()
            .filter(|holder| holder.project_id == project_id)
        {
            let capped = projects.capped(project_id, &holder.task_id)?;
            if capped.is_some_and(|task| task.swimlane_id == line.swimlane_id)
                && !waiting_ids.contains(&holder.task_id)
            {
                in_column.push(holder);
            }
        }
        for holder in projects.sort_by_place(project_id, in_column, |holder| &holder.task_id)? {
            let holder =
                projects.entry(project_id, &holder.task_id, holder.session_id.as_deref())?;
            line.holders.push(holder);
        }
    }
    let global = queued
        .iter()
        .map(|start| projects.entry(&start.project_id, &start.task_id, Some(&start.id)));
    Ok(QueueSnapshot {
        global: global.collect::<Result<_, _>>()?,
        columns: lines.into_values().collect(),
    })
}

/// A project whose database is open.
struct OpenedProject<'a> {
    repos: &'a ProjectRepos,
    id: String,
    name: String,
    capped_tasks: Vec<CappedColumnTask>,
}

impl QueueProject for OpenedProject<'_> {
    fn name(&self) -> &str {
        &self.name
    }

    fn capped_tasks(&self) -> &[CappedColumnTask] {
        &self.capped_tasks
    }

    fn task(&self, task_id: &str) -> Result<Option<NamedTask>, Failure> {
        let Some(repos) = self.repos.when_open(&self.id) else {
            return Ok(None);
        };
        let task = repos.tasks().get_by_id(task_id)?;
        Ok(task.map(|task| NamedTask {
            title: task.title,
            display_id: task.display_id,
        }))
    }
}

/// `readQueueSnapshot`
///
/// # Errors
/// When a project that is open cannot be read.
pub fn read_queue_snapshot(
    repos: &ProjectRepos,
    slots: &dyn ColumnSlots,
) -> Result<QueueSnapshot, Failure> {
    let queued = slots.queued();
    if queued.is_empty() {
        return Ok(empty_queue_snapshot());
    }
    build_queue_snapshot(&queued, &slots.holders(), &|project_id| {
        let Some(database) = repos.when_open(project_id) else {
            return Ok(None);
        };
        let project = repos.projects.get(project_id)?;
        Ok(Some(OpenedProject {
            repos,
            id: project_id.to_owned(),
            name: project.map(|project| project.name).unwrap_or_default(),
            capped_tasks: database.task_moves().list_capped_column_tasks()?,
        }))
    })
}
