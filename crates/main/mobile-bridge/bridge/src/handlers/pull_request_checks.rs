//! The checks of a task's pull request: a phone reads them, and sends what failed to the agent.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_automations::app::Failure;
use kangentic_protocol::wire::payloads::{
    PULL_REQUEST_CHECKS_SHARED_READ_MS, PullRequestChecksResponse, PullRequestProblemsOutcome,
    SendPullRequestProblemsResponse,
};
use kangentic_shared_types::{PRChecks, PrChecksSendResult, Task};
use serde::Serialize;

use super::known_project::resolve_known_project;
use super::wire_mappers::pull_request_checks_wire;
use crate::app::{ChecksFailure, PhoneApp};
use crate::capability_router::Answer;

type Shareable<T> = Shared<LocalBoxFuture<'static, Result<T, ChecksFailure>>>;

struct SharedRead {
    read: Shareable<Option<PRChecks>>,
    /// `None` while the host is asked, so it is never asked twice at once.
    expires_at: Option<f64>,
}

/// A pull request that moved is another key, so it is read again at once.
#[derive(PartialEq, Eq, Hash, Clone)]
struct ReadKey {
    project_id: String,
    task_id: String,
    pr_number: Option<String>,
    pr_state: Option<String>,
    pr_merge_readiness: Option<String>,
}

/// What two phones on one task share, so the host is asked once.
#[derive(Default)]
pub struct SharedChecks {
    reads: RefCell<HashMap<ReadKey, SharedRead>>,
    /// Sends on their way, by project and task. A phone that taps again joins the first one.
    sends: RefCell<HashMap<(String, String), Shareable<PrChecksSendResult>>>,
}

fn answered<T: Serialize>(answer: Result<T, ChecksFailure>) -> Result<Answer, Failure> {
    match answer {
        Ok(payload) => Answer::done(&payload),
        Err(ChecksFailure::SignInRequired(message)) => Ok(Answer::refused(message)),
        Err(ChecksFailure::HostFailed) => Ok(Answer::refused(
            "The desktop couldn't read this pull request's checks.",
        )),
        Err(ChecksFailure::Other(error)) => Err(error.into()),
    }
}

impl SharedChecks {
    fn read(
        self: &Rc<Self>,
        app: &PhoneApp,
        project_id: &str,
        task: &Task,
    ) -> Shareable<Option<PRChecks>> {
        let now = app.timers.now_ms();
        let key = ReadKey {
            project_id: project_id.to_owned(),
            task_id: task.id.clone(),
            pr_number: task.pr_number.map(|number| number.to_string()),
            pr_state: task
                .pr_state
                .as_ref()
                .map(|state| state.as_str().to_owned()),
            pr_merge_readiness: task
                .pr_merge_readiness
                .as_ref()
                .map(|readiness| readiness.as_str().to_owned()),
        };
        {
            let mut reads = self.reads.borrow_mut();
            reads.retain(|_, shared| shared.expires_at.is_none_or(|expires_at| expires_at > now));
            if let Some(shared) = reads.get(&key) {
                return shared.read.clone();
            }
        }
        let listing = app.pull_requests.list_checks(&task.id, project_id);
        let (this, timers, own_key) = (Rc::downgrade(self), Rc::clone(&app.timers), key.clone());
        let read = async move {
            let listed = listing.await;
            if let Some(this) = this.upgrade() {
                let mut reads = this.reads.borrow_mut();
                if listed.is_err() {
                    reads.remove(&own_key);
                } else if let Some(shared) = reads.get_mut(&own_key) {
                    #[expect(clippy::cast_precision_loss, reason = "ten seconds")]
                    let shared_for = PULL_REQUEST_CHECKS_SHARED_READ_MS as f64;
                    shared.expires_at = Some(timers.now_ms() + shared_for);
                }
            }
            listed
        };
        let read = read.boxed_local().shared();
        let shared = SharedRead {
            read: read.clone(),
            expires_at: None,
        };
        self.reads.borrow_mut().insert(key, shared);
        read
    }

    /// `read-diff` with the action `pull-request-checks`.
    ///
    /// # Errors
    /// When a database cannot be read, or something fails that is not the host.
    pub async fn answer_read(
        self: &Rc<Self>,
        app: &PhoneApp,
        project_id: &str,
        task_id: &str,
    ) -> Result<Answer, Failure> {
        let Some(project) = resolve_known_project(app.boards.projects(), project_id)? else {
            return Ok(Answer::refused(format!("No such project: {project_id}")));
        };
        let Some(task) = app.boards.task(&project.project_id, task_id)? else {
            return Ok(Answer::refused(format!("No such task: {task_id}")));
        };
        let listed = self.read(app, &project.project_id, &task).await;
        answered(listed.map(|listed| PullRequestChecksResponse {
            pull_request_checks: listed.map(pull_request_checks_wire),
        }))
    }

    /// `send-user-message` with the action `pull-request-problems`.
    ///
    /// # Errors
    /// With the sentence the desktop's button shows when there is nothing to send, and as
    /// [`answer_read`](Self::answer_read).
    pub async fn answer_send(
        self: &Rc<Self>,
        app: &PhoneApp,
        project_id: &str,
        task_id: &str,
    ) -> Result<Answer, Failure> {
        let Some(project) = resolve_known_project(app.boards.projects(), project_id)? else {
            return Ok(Answer::refused(format!("No such project: {project_id}")));
        };
        let key = (project.project_id, task_id.to_owned());
        let under_way = self.sends.borrow().get(&key).cloned();
        let send = under_way.unwrap_or_else(|| {
            let sending = app.pull_requests.send_failed_checks(task_id, &key.0);
            let (this, own_key) = (Rc::downgrade(self), key.clone());
            let send = async move {
                let sent = sending.await;
                if let Some(this) = this.upgrade() {
                    this.sends.borrow_mut().remove(&own_key);
                }
                sent
            };
            let send = send.boxed_local().shared();
            self.sends.borrow_mut().insert(key, send.clone());
            send
        });
        let sent = send.await;
        answered(sent.map(|sent| {
            SendPullRequestProblemsResponse {
                // The app knows no other outcome.
                outcome: PullRequestProblemsOutcome::from_wire(sent.outcome.as_str())
                    .unwrap_or(PullRequestProblemsOutcome::Sent),
                count: sent.count.get(),
            }
        }))
    }
}
