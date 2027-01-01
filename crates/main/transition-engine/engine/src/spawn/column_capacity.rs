//! A column's agent limit, as the session queue asks about it: who has to wait, and who starts next.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_db_repositories::{CappedColumnTask, RepositoryError};
use kangentic_shared_types::Number;

use crate::short;

/// A task that holds, or keeps, an agent slot in whichever column it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnHolder {
    pub project_id: String,
    pub task_id: String,
    /// `None` for a slot a restart is keeping.
    pub session_id: Option<String>,
}

/// What the gate reads about a start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatedStart<'a> {
    pub project_id: &'a str,
    pub task_id: &'a str,
    /// A Command Terminal, a workflow's own agent and a shell pane belong to no column.
    pub column_exempt: bool,
}

/// Where the gate reads from.
pub trait ColumnCapacityReads {
    /// The project's tasks in a column with a limit. `None` while the project's database is closed.
    ///
    /// # Errors
    /// When the database cannot be read. The queue then admits the start.
    fn list_capped_tasks(
        &self,
        project_id: &str,
    ) -> Result<Option<Vec<CappedColumnTask>>, RepositoryError>;

    /// Every task that holds an agent slot now.
    fn list_holders(&self) -> Vec<ColumnHolder>;
}

/// One pass over the queue. It reads the holders once, and each project once.
struct CapacityView<'a, Reads: ?Sized> {
    reads: &'a Reads,
    projects: HashMap<String, HashMap<String, CappedColumnTask>>,
    holders: Vec<ColumnHolder>,
}

impl<'a, Reads: ColumnCapacityReads + ?Sized> CapacityView<'a, Reads> {
    fn new(reads: &'a Reads) -> Self {
        Self {
            reads,
            projects: HashMap::new(),
            holders: reads.list_holders(),
        }
    }

    /// The task's place in its column, when that column has a limit.
    fn capped(
        &mut self,
        start: &GatedStart<'_>,
    ) -> Result<Option<CappedColumnTask>, RepositoryError> {
        if start.column_exempt {
            return Ok(None);
        }
        Ok(self.tasks_of(start.project_id)?.get(start.task_id).cloned())
    }

    /// Whether a restart keeps this task's slot for it.
    fn keeps_slot(&self, start: &GatedStart<'_>) -> bool {
        self.holders.iter().any(|holder| {
            holder.session_id.is_none()
                && holder.project_id == start.project_id
                && holder.task_id == start.task_id
        })
    }

    /// How many other tasks hold a slot in the column `column` is in.
    fn occupants(
        &mut self,
        project_id: &str,
        column: &CappedColumnTask,
    ) -> Result<usize, RepositoryError> {
        self.tasks_of(project_id)?;
        let tasks = self.projects.get(project_id);
        let in_column = |task_id: &str| {
            tasks
                .and_then(|tasks| tasks.get(task_id))
                .is_some_and(|task| task.swimlane_id == column.swimlane_id)
        };
        Ok(self
            .holders
            .iter()
            .filter(|holder| holder.project_id == project_id && holder.task_id != column.task_id)
            .filter(|holder| in_column(&holder.task_id))
            .count())
    }

    /// Whether the column of `column` has a slot left beside the other tasks.
    fn is_full(
        &mut self,
        project_id: &str,
        column: &CappedColumnTask,
    ) -> Result<bool, RepositoryError> {
        Ok(count(self.occupants(project_id, column)?) >= column.max_agents)
    }

    fn tasks_of(
        &mut self,
        project_id: &str,
    ) -> Result<&HashMap<String, CappedColumnTask>, RepositoryError> {
        if !self.projects.contains_key(project_id) {
            let listed = self.reads.list_capped_tasks(project_id)?;
            if listed.is_none() {
                tracing::warn!(
                    "[ColumnCapacity] project {} is not open; admitting its tasks",
                    short(project_id)
                );
            }
            let tasks = listed
                .unwrap_or_default()
                .into_iter()
                .map(|task| (task.task_id.clone(), task))
                .collect();
            self.projects.insert(project_id.to_owned(), tasks);
        }
        Ok(self.projects.entry(project_id.to_owned()).or_default())
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a board has fewer than 2^53 tasks"
)]
fn count(length: usize) -> Number {
    Number::new(length as f64)
}

fn compare(left: Number, right: Number) -> Ordering {
    left.partial_cmp(&right).unwrap_or(Ordering::Equal)
}

/// The starts in the order their columns hold them: the top card of a limited column first, and one that ran
/// before the restart ahead of one that was waiting. A task in a column with no limit comes first.
#[must_use]
pub fn order_by_column_line<Input>(
    mut inputs: Vec<Input>,
    capped_tasks: &[CappedColumnTask],
    task_id: impl Fn(&Input) -> &str,
    was_waiting: impl Fn(&Input) -> bool,
) -> Vec<Input> {
    let positions: HashMap<&str, Number> = capped_tasks
        .iter()
        .map(|task| (task.task_id.as_str(), task.position))
        .collect();
    let place = |input: &Input| {
        let position = positions.get(task_id(input)).copied();
        let waits = position.is_some() && was_waiting(input);
        (waits, position.unwrap_or(Number::new(-1.0)))
    };
    inputs.sort_by(|left, right| {
        let (left_waits, left_position) = place(left);
        let (right_waits, right_position) = place(right);
        left_waits
            .cmp(&right_waits)
            .then_with(|| compare(left_position, right_position))
    });
    inputs
}

/// How many more agents a column takes beside the tasks that claim it. Infinite with no limit.
#[must_use]
pub fn column_room(
    column_id: &str,
    max_agents: Option<Number>,
    capped_tasks: &[CappedColumnTask],
    claimed_task_ids: &HashSet<String>,
) -> f64 {
    let Some(limit) = max_agents else {
        return f64::INFINITY;
    };
    let claims = capped_tasks
        .iter()
        .filter(|task| task.swimlane_id == column_id && claimed_task_ids.contains(&task.task_id))
        .count();
    (limit.get() - count(claims).get()).max(0.0)
}

/// Names a column across every project.
#[must_use]
pub fn column_key(project_id: &str, swimlane_id: &str) -> String {
    format!("{project_id}:{swimlane_id}")
}

/// Whether a card is above another in their column. Two in one place go by the queue.
fn is_ahead(
    candidate: &CappedColumnTask,
    candidate_index: usize,
    other: &CappedColumnTask,
    other_index: usize,
) -> bool {
    match candidate.position.partial_cmp(&other.position) {
        Some(Ordering::Equal) => candidate_index < other_index,
        order => order == Some(Ordering::Less),
    }
}

/// The queue's answer on each column's agent limit.
///
/// An error means the limit could not be read. The queue admits the start then, because a limit nobody can read
/// must not strand a task.
pub struct ColumnCapacityGate<Reads> {
    reads: Reads,
}

impl<Reads: ColumnCapacityReads> ColumnCapacityGate<Reads> {
    #[must_use]
    pub const fn new(reads: Reads) -> Self {
        Self { reads }
    }

    /// Whether a start has to wait even with an agent slot free: its column is full, or a card above it in the
    /// same column waits too.
    ///
    /// # Errors
    /// When the limits cannot be read.
    pub fn must_wait(
        &self,
        start: &GatedStart<'_>,
        queued: &[GatedStart<'_>],
    ) -> Result<bool, RepositoryError> {
        let mut view = CapacityView::new(&self.reads);
        let Some(task) = view.capped(start)? else {
            return Ok(false);
        };
        if view.keeps_slot(start) {
            return Ok(false);
        }
        if view.is_full(start.project_id, &task)? {
            return Ok(true);
        }
        for (index, entry) in queued.iter().enumerate() {
            if entry.task_id == start.task_id {
                continue;
            }
            if let Some(other) = view.capped(entry)?
                && other.swimlane_id == task.swimlane_id
                && entry.project_id == start.project_id
                && is_ahead(&other, index, &task, queued.len())
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The next entry to start: the first that is in no limited column, or is the top card of one with room.
    ///
    /// # Errors
    /// When the limits cannot be read.
    pub fn pick(&self, queued: &[GatedStart<'_>]) -> Result<Option<usize>, RepositoryError> {
        let mut view = CapacityView::new(&self.reads);
        let first = first_in_line(&mut view, queued)?;
        for (index, entry) in queued.iter().enumerate() {
            let Some(task) = view.capped(entry)? else {
                return Ok(Some(index));
            };
            let is_first =
                first.get(&column_key(entry.project_id, &task.swimlane_id)) == Some(&index);
            if is_first && !view.is_full(entry.project_id, &task)? {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }

    /// How many entries wait for their column rather than for an agent slot.
    ///
    /// # Errors
    /// When the limits cannot be read.
    pub fn count_blocked(&self, queued: &[GatedStart<'_>]) -> Result<Number, RepositoryError> {
        let mut view = CapacityView::new(&self.reads);
        let mut waiting: IndexMap<String, (CappedColumnTask, &str, usize)> = IndexMap::new();
        for entry in queued {
            let Some(task) = view.capped(entry)? else {
                continue;
            };
            let key = column_key(entry.project_id, &task.swimlane_id);
            waiting.entry(key).or_insert((task, entry.project_id, 0)).2 += 1;
        }
        let mut blocked = 0.0;
        for (task, project_id, entries) in waiting.values() {
            let taken = count(view.occupants(project_id, task)?).get();
            let free = (task.max_agents.get() - taken).max(0.0);
            blocked += (count(*entries).get() - free).max(0.0);
        }
        Ok(Number::new(blocked))
    }
}

/// The index of the top waiting card of each limited column.
fn first_in_line<Reads: ColumnCapacityReads>(
    view: &mut CapacityView<'_, Reads>,
    queued: &[GatedStart<'_>],
) -> Result<HashMap<String, usize>, RepositoryError> {
    let mut first: HashMap<String, (usize, CappedColumnTask)> = HashMap::new();
    for (index, entry) in queued.iter().enumerate() {
        let Some(task) = view.capped(entry)? else {
            continue;
        };
        let key = column_key(entry.project_id, &task.swimlane_id);
        let leads = first
            .get(&key)
            .is_none_or(|(current_index, current)| is_ahead(&task, index, current, *current_index));
        if leads {
            first.insert(key, (index, task));
        }
    }
    Ok(first
        .into_iter()
        .map(|(key, (index, _))| (key, index))
        .collect())
}
