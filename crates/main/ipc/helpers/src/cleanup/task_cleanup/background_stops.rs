//! The background sessions that hold conversations of tasks that end. Each is stopped by its own CLI, because one
//! that is only killed is started again by it.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{Either, LocalBoxFuture, Shared, select};
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::parse_stored_cli_target;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::SessionRecord;
use kangentic_transition_engine::resume::resume_id_reconcile::{
    RecordedConversation, background_session_holding_conversation,
};
use tokio::sync::oneshot;

use super::{TaskCleanup, given, short};
use crate::app::{Failure, ServiceAgent};

/// `BACKGROUND_SESSION_RECORDS_PER_TASK`
const RECORDS_PER_TASK: usize = 3;
/// `BACKGROUND_SESSION_STOP_CONCURRENCY`
const STOPS_AT_ONCE: usize = 2;
/// `BACKGROUND_SESSION_STOPS_DEADLINE_MS`
const STOPS_DEADLINE: Duration = Duration::from_millis(20_000);

/// Where an agent's CLI is, which several records can wait for.
type CliPath = Shared<LocalBoxFuture<'static, Result<Option<String>, Caught>>>;

/// The stops of one reap.
struct Stops {
    cleanup: TaskCleanup,
    project_path: String,
    /// What the user chose, by agent.
    chosen_cli_paths: IndexMap<String, Option<String>>,
    cli_paths: RefCell<HashMap<String, CliPath>>,
    /// The background sessions that somebody stops already.
    claimed: RefCell<HashSet<String>>,
    waiting: RefCell<VecDeque<SessionRecord>>,
    running: Cell<usize>,
}

impl TaskCleanup {
    /// `stopTaskBackgroundSessions`. It never fails, and after 20 seconds the reap goes on without it.
    pub(super) async fn stop_background_sessions(
        &self,
        project_path: Option<&str>,
        task_ids: &[String],
    ) {
        let Some(project_path) = given(project_path).filter(|_| !task_ids.is_empty()) else {
            return;
        };
        match self.stops_of(project_path, task_ids) {
            Ok(Some(stops)) => stops.run().await,
            Ok(None) => {}
            Err(error) => tracing::warn!(
                "[TASK-REAP] could not stop a background session before the reap (non-fatal): {error}"
            ),
        }
    }

    fn stops_of(
        &self,
        project_path: &str,
        task_ids: &[String],
    ) -> Result<Option<Rc<Stops>>, Failure> {
        let Some(project_id) = self.open_project_at(project_path)? else {
            return Ok(None);
        };
        let chosen_cli_paths = self
            .settings
            .effective(project_path)
            .agent
            .cli_paths
            .clone();
        let Some(repos) = self.repos.when_open(&project_id) else {
            return Ok(None);
        };
        let mut waiting = VecDeque::new();
        for task_id in task_ids {
            let records = repos.sessions().list_for_task_newest_first(task_id)?;
            waiting.extend(records.into_iter().take(RECORDS_PER_TASK));
        }
        Ok(Some(Rc::new(Stops {
            cleanup: self.clone(),
            project_path: project_path.to_owned(),
            chosen_cli_paths,
            cli_paths: RefCell::default(),
            claimed: RefCell::default(),
            waiting: RefCell::new(waiting),
            running: Cell::new(0),
        })))
    }
}

impl Stops {
    async fn run(self: Rc<Self>) {
        let mut workers = Vec::new();
        for _ in 0..STOPS_AT_ONCE.min(self.waiting.borrow().len()) {
            let (done, worker) = oneshot::channel::<()>();
            workers.push(worker);
            let stops = self.clone();
            // One that has begun goes on after the deadline, so it is not part of this wait.
            self.cleanup.background.spawn(Box::pin(async move {
                while let Some(record) = stops.next() {
                    stops.stop_for(&record).await;
                    stops.running.set(stops.running.get() - 1);
                }
                // Nobody waits after the deadline.
                let _ = done.send(());
            }));
        }
        let timers = &self.cleanup.timers;
        let (late, deadline) = oneshot::channel::<()>();
        let timer = timers.after(STOPS_DEADLINE, move || {
            // It is cleared once nobody waits.
            let _ = late.send(());
        });
        let all = futures_util::future::join_all(workers);
        if let Either::Right(_) = select(all, deadline).await {
            let not_started = std::mem::take(&mut *self.waiting.borrow_mut()).len();
            tracing::warn!(
                "[TASK-REAP] background session stops passed {} ms; the reap goes ahead ({} still stopping, {not_started} not started)",
                STOPS_DEADLINE.as_millis(),
                self.running.get()
            );
        }
        timers.clear(timer);
    }

    fn next(&self) -> Option<SessionRecord> {
        let record = self.waiting.borrow_mut().pop_front()?;
        self.running.set(self.running.get() + 1);
        Some(record)
    }

    async fn stop_for(&self, record: &SessionRecord) {
        if let Err(error) = self.stop_session_of(record).await {
            tracing::warn!(
                "[TASK-REAP] could not stop a background session for record {} before the reap (non-fatal): {error}",
                short(&record.id)
            );
        }
    }

    async fn stop_session_of(&self, record: &SessionRecord) -> Result<(), Failure> {
        let Some(agent_session_id) = given(record.agent_session_id.as_deref()) else {
            return Ok(());
        };
        let agent = self
            .cleanup
            .agents
            .get_by_session_type(&record.session_type);
        let Some(agent) = agent.filter(|agent| agent.stops_background_sessions()) else {
            return Ok(());
        };
        let cli_target = parse_stored_cli_target(record.cli_target.as_deref());
        let background_id = background_session_holding_conversation(RecordedConversation {
            agent: &*agent,
            disk: &self.cleanup.disk,
            project_path: &self.project_path,
            record_id: &record.id,
            agent_session_id,
            cwd: Some(&record.cwd),
            cli_target: cli_target.as_ref(),
        })
        .await?;
        let Some(background_id) = background_id.filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        if !self.claimed.borrow_mut().insert(background_id.clone()) {
            return Ok(());
        }
        let cli_path = self.cli_path_of(&agent);
        if let Some(cli_path) = cli_path.await? {
            let account_id = record.account_id.as_ref().and_then(Option::as_deref);
            self.cleanup
                .accounts
                .stop(&*agent, &background_id, &cli_path, account_id)
                .await?;
        }
        Ok(())
    }

    /// `cliPathOf`: found once for each agent.
    fn cli_path_of(&self, agent: &Rc<dyn ServiceAgent>) -> CliPath {
        let mut cli_paths = self.cli_paths.borrow_mut();
        let found = cli_paths.entry(agent.name().to_owned()).or_insert_with(|| {
            let chosen = self.chosen_cli_paths.get(agent.name()).cloned().flatten();
            let agent = agent.clone();
            let finding = async move {
                let detection = agent.detect(chosen.as_deref()).await?;
                Ok(detection
                    .path
                    .filter(|path| detection.found && !path.is_empty()))
            };
            finding.boxed_local().shared()
        });
        found.clone()
    }
}
