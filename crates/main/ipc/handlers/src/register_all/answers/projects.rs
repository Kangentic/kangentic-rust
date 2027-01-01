//! What the sessions read of a project, which is nothing while its database is closed. A project that was deleted
//! would get its database back if they opened it.

use std::fmt;
use std::rc::Rc;

use kangentic_accounts::report::caught_of;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    CappedColumnTask, RepositoryError, SessionRepository, TaskMoveRepository,
};
use kangentic_pty_sessions::manager::EarlierRuns;
use kangentic_pty_sessions::queue::{GatedInput, QueueGate, is_column_exempt};
use kangentic_shared_types::{Number, Session};
use kangentic_transition_engine::spawn::column_capacity::{
    ColumnCapacityGate, ColumnCapacityReads, ColumnHolder, GatedStart,
};
use kangentic_usage_stats::{ToolCallTotals, merge_tool_breakdowns};
use kangentic_workflows::app::Databases;

use crate::app::Background;
use crate::register_all::detached::detach;
use crate::sessions::session_metrics::SessionMetrics;

/// What the database of a project says, or `None` while it is closed.
pub trait OpenRecords {
    fn is_open(&self, project_id: &str) -> bool;

    /// `getEarlierRunToolTotals`
    ///
    /// # Errors
    /// When the database cannot be read, here and below.
    fn earlier_tool_totals(
        &self,
        session: &Session,
        isolated_swimlane_id: Option<&str>,
    ) -> Result<Option<ToolCallTotals>, RepositoryError>;

    /// `listCappedColumnTasks`
    ///
    /// # Errors
    /// See [`OpenRecords::earlier_tool_totals`].
    fn capped_tasks(
        &self,
        project_id: &str,
    ) -> Result<Option<Vec<CappedColumnTask>>, RepositoryError>;

    /// `fillEarlierRunResultTokens` with `queued`, which begins with this call.
    fn fill_result_tokens(&self, project_id: &str, session_id: &str);
}

/// The real [`OpenRecords`].
pub struct RecordsInApp {
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
    pub metrics: Rc<SessionMetrics>,
    pub background: Rc<dyn Background>,
}

impl OpenRecords for RecordsInApp {
    fn is_open(&self, project_id: &str) -> bool {
        self.databases.open(project_id).is_some()
    }

    fn earlier_tool_totals(
        &self,
        session: &Session,
        isolated_swimlane_id: Option<&str>,
    ) -> Result<Option<ToolCallTotals>, RepositoryError> {
        let Some(database) = self.databases.open(&session.project_id) else {
            return Ok(None);
        };
        let sessions = SessionRepository::new(&database, &*self.stamps);
        let merge = |groups: Vec<_>| merge_tool_breakdowns(&groups);
        let totals = sessions.get_earlier_run_tool_totals(
            &session.task_id,
            isolated_swimlane_id,
            &session.id,
            &merge,
        )?;
        Ok(Some(ToolCallTotals {
            tool_call_count: totals.tool_call_count,
            tool_breakdown: totals.tool_breakdown,
        }))
    }

    fn capped_tasks(
        &self,
        project_id: &str,
    ) -> Result<Option<Vec<CappedColumnTask>>, RepositoryError> {
        let database = self.databases.open(project_id);
        let tasks =
            database.map(|database| TaskMoveRepository::new(&database).list_capped_column_tasks());
        tasks.transpose()
    }

    fn fill_result_tokens(&self, project_id: &str, session_id: &str) {
        let metrics = Rc::clone(&self.metrics);
        let (project_id, session_id) = (project_id.to_owned(), session_id.to_owned());
        detach(&*self.background, async move {
            metrics
                .fill_earlier_run_result_tokens(&project_id, &session_id, true)
                .await;
        });
    }
}

impl fmt::Debug for RecordsInApp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecordsInApp")
            .finish_non_exhaustive()
    }
}

/// The projects for the session manager: `setEarlierRunsSource` and `setQueueGate`.
pub struct ClosedProjects {
    records: Rc<dyn OpenRecords>,
    gate: ColumnCapacityGate<Limits>,
}

/// `listColumnHolders` of the session manager.
type Holders = Box<dyn Fn() -> Vec<ColumnHolder>>;

struct Limits {
    records: Rc<dyn OpenRecords>,
    holders: Holders,
}

impl ColumnCapacityReads for Limits {
    fn list_capped_tasks(
        &self,
        project_id: &str,
    ) -> Result<Option<Vec<CappedColumnTask>>, RepositoryError> {
        self.records.capped_tasks(project_id)
    }

    fn list_holders(&self) -> Vec<ColumnHolder> {
        (self.holders)()
    }
}

impl ClosedProjects {
    #[must_use]
    pub fn new(
        records: Rc<dyn OpenRecords>,
        holders: impl Fn() -> Vec<ColumnHolder> + 'static,
    ) -> Self {
        let limits = Limits {
            records: Rc::clone(&records),
            holders: Box::new(holders),
        };
        Self {
            records,
            gate: ColumnCapacityGate::new(limits),
        }
    }
}

impl EarlierRuns for ClosedProjects {
    fn read_tool_totals(&self, session: &Session) -> Result<ToolCallTotals, Caught> {
        let isolated = session
            .isolated_swimlane_id
            .as_ref()
            .and_then(Option::as_deref);
        let totals = self.records.earlier_tool_totals(session, isolated);
        let totals = totals.map_err(|error| caught_of(&error))?;
        Ok(totals.unwrap_or_else(|| ToolCallTotals {
            tool_call_count: Number::ZERO,
            tool_breakdown: Vec::new(),
        }))
    }

    fn fill_missing_result_tokens(&self, session: &Session) {
        if self.records.is_open(&session.project_id) {
            self.records
                .fill_result_tokens(&session.project_id, &session.id);
        }
    }
}

fn gated<'a>(input: &GatedInput<'a>) -> GatedStart<'a> {
    GatedStart {
        project_id: input.project_id,
        task_id: input.task_id,
        column_exempt: is_column_exempt(input),
    }
}

fn all_gated<'a>(queued: &[GatedInput<'a>]) -> Vec<GatedStart<'a>> {
    queued.iter().map(gated).collect()
}

impl QueueGate for ClosedProjects {
    fn must_wait(&self, input: &GatedInput<'_>, queued: &[GatedInput<'_>]) -> Result<bool, Caught> {
        let waits = self.gate.must_wait(&gated(input), &all_gated(queued));
        waits.map_err(|error| caught_of(&error))
    }

    fn pick(&self, queued: &[GatedInput<'_>]) -> Result<Option<usize>, Caught> {
        let picked = self.gate.pick(&all_gated(queued));
        picked.map_err(|error| caught_of(&error))
    }

    fn count_blocked(&self, queued: &[GatedInput<'_>]) -> Result<usize, Caught> {
        let blocked = self.gate.count_blocked(&all_gated(queued));
        let blocked = blocked.map_err(|error| caught_of(&error))?;
        // It counts entries of `queued`, so it is whole and no more than those.
        Ok(blocked
            .as_i64()
            .and_then(|blocked| usize::try_from(blocked).ok())
            .unwrap_or_default())
    }
}

impl fmt::Debug for ClosedProjects {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClosedProjects")
            .finish_non_exhaustive()
    }
}
