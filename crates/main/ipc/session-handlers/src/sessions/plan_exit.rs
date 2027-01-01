//! An agent whose plan was approved takes its task to the next column.

use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use kangentic_database::is_busy;
use kangentic_ipc_task_lifecycle::agents::plan_exit_target::plan_exit_target_for;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;

use super::AppSessions;
use super::parts::SessionMove;
use crate::app::Failure;
use crate::task_parts::Work;

/// `PLAN_EXIT_BUSY_RETRY_MS`
const BUSY_RETRY_AFTER: Duration = Duration::from_millis(750);

/// `PlanExitMove`
#[derive(Clone)]
struct PlanExitMove {
    session_id: String,
    project_id: String,
    project_path: Option<String>,
    task_id: String,
    task_title: String,
    from_swimlane_id: String,
    target_id: String,
    target_name: String,
}

/// What became of the task before the second try.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Retry,
    /// The first try moved it, and failed after that.
    Landed,
    Superseded,
}

/// `isSqliteBusy`: another connection had the database, somewhere below what failed.
fn is_sqlite_busy(error: &(dyn Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if error.downcast_ref().is_some_and(is_busy) {
            return true;
        }
        cause = error.source();
    }
    false
}

impl AppSessions {
    /// `plan-exit`
    pub(super) fn plan_exited(self: &Rc<Self>, session_id: &str) {
        let Some(project_id) = self.project_of(session_id) else {
            return;
        };
        let planned = match self.plan_exit_move(session_id, &project_id) {
            Ok(Some(planned)) => planned,
            Ok(None) => return,
            Err(error) => {
                self.plan_exit_failed(&*error);
                return;
            }
        };
        let moving = self.move_after_plan(&planned, None);
        let app = self.clone();
        self.spawn(async move {
            match moving.await {
                Ok(()) => {
                    let (title, target) = (&planned.task_title, &planned.target_name);
                    tracing::info!("[plan-exit] Auto-moved \"{title}\" -> \"{target}\"");
                }
                Err(error) if is_sqlite_busy(&*error) => {
                    tracing::warn!("[plan-exit] Auto-move found the database busy, retrying once");
                    app.retry_plan_exit_later(planned, error);
                }
                Err(error) => app.plan_exit_failed(&*error),
            }
        });
    }

    fn plan_exit_failed(&self, error: &(dyn Error + 'static)) {
        tracing::error!("[plan-exit] Auto-move failed: {error}");
        self.report("plan_exit_move", error);
    }

    /// Where the session's task goes. `None` when it stays.
    fn plan_exit_move(
        &self,
        session_id: &str,
        project_id: &str,
    ) -> Result<Option<PlanExitMove>, Failure> {
        let parts = &self.parts;
        if parts.sessions.get(session_id).is_none() {
            return Ok(None);
        }
        let project = parts.repos.projects.get(project_id)?;
        let project_path = project.map(|project| project.path);
        let repos = parts.repos.of(Some(project_id))?;
        let Some(task) = repos.tasks().get_by_session_id(session_id)? else {
            return Ok(None);
        };
        let target = plan_exit_target_for(
            &*parts.profiles,
            &task,
            &task.swimlane_id,
            &repos.swimlanes(),
            project_path.as_deref(),
        )?;
        Ok(target.map(|target| PlanExitMove {
            session_id: session_id.to_owned(),
            project_id: project_id.to_owned(),
            project_path,
            task_id: task.id,
            task_title: task.title,
            from_swimlane_id: task.swimlane_id,
            target_id: target.id,
            target_name: target.name,
        }))
    }

    /// `performPlanExitMove`
    fn move_after_plan(
        &self,
        planned: &PlanExitMove,
        expected_from: Option<&str>,
    ) -> Work<'static, ()> {
        let target = &planned.target_name;
        self.parts.moves.move_task(SessionMove {
            task_id: planned.task_id.clone(),
            target_swimlane_id: planned.target_id.clone(),
            origin: WorkflowMoveOrigin::AutoMove,
            project_id: planned.project_id.clone(),
            project_path: planned.project_path.clone(),
            continuation_prompt: format!(
                "The session restarted to apply the {target} column's settings. Proceed with implementing the approved plan."
            ),
            expected_from_swimlane_id: expected_from.map(str::to_owned),
        })
    }

    /// `schedulePlanExitRetry`
    fn retry_plan_exit_later(self: &Rc<Self>, planned: PlanExitMove, first_error: Failure) {
        let app = self.clone();
        self.parts.timers.after(BUSY_RETRY_AFTER, move || {
            let retrying = app.clone();
            app.spawn(async move { retrying.retry_plan_exit(&planned, &*first_error).await });
        });
    }

    /// `retryPlanExitMove`
    async fn retry_plan_exit(&self, planned: &PlanExitMove, first_error: &(dyn Error + 'static)) {
        if self
            .parts
            .repos
            .databases
            .open(&planned.project_id)
            .is_none()
        {
            return;
        }
        let lock = self.parts.locks.lock(&planned.task_id).await;
        let verdict = self.plan_exit_verdict(planned);
        drop(lock);
        let failure = match verdict {
            Ok(Verdict::Superseded) => return,
            Ok(Verdict::Landed) => {
                let detail = [("plan_exit_retry", "landed")];
                self.report_with("plan_exit_move", first_error, &detail);
                return;
            }
            Ok(Verdict::Retry) => {
                let moving = self.move_after_plan(planned, Some(&planned.from_swimlane_id));
                match moving.await {
                    Ok(()) => {
                        let target = &planned.target_name;
                        tracing::info!("[plan-exit] Auto-moved to \"{target}\" on retry");
                        return;
                    }
                    Err(error) => error,
                }
            }
            Err(error) => error,
        };
        tracing::error!("[plan-exit] Auto-move retry failed: {failure}");
        let detail = [("plan_exit_retry", "failed")];
        self.report_with("plan_exit_move", &*failure, &detail);
    }

    fn plan_exit_verdict(&self, planned: &PlanExitMove) -> Result<Verdict, Failure> {
        let repos = self.parts.repos.of(Some(&planned.project_id))?;
        let Some(task) = repos.tasks().get_by_id(&planned.task_id)? else {
            return Ok(Verdict::Superseded);
        };
        if task.swimlane_id == planned.target_id {
            return Ok(Verdict::Landed);
        }
        let is_where_it_was = task.swimlane_id == planned.from_swimlane_id
            && task.session_id.as_ref() == Some(&planned.session_id)
            && self.parts.sessions.get(&planned.session_id).is_some();
        Ok(if is_where_it_was {
            Verdict::Retry
        } else {
            Verdict::Superseded
        })
    }
}
