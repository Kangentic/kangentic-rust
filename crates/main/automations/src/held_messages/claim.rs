//! Held messages on their way to an agent: `HeldClaim`, and the rides that settle one.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use kangentic_db_repositories::{RepositoryError, SentSessionMessageRepository, SessionRepository};
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutoCommandMode, SessionStatus};

use super::{HeldMessages, OpeningRemainder};
use crate::app::{Failure, InjectionOutcome, InjectionReport};
use crate::turn_app::AgentMessage;
use crate::turn_end::{BackgroundMessage, short};

/// Held messages that one delivery has. Nobody else sends them until it is settled, once.
pub struct HeldClaim {
    held: Rc<HeldMessages>,
    project_id: String,
    task_id: String,
    ids: Vec<String>,
    text: String,
    is_settled: Cell<bool>,
}

impl HeldClaim {
    #[must_use]
    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    #[must_use]
    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    /// The rows it has, oldest first.
    #[must_use]
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub const fn is_settled(&self) -> bool {
        self.is_settled.get()
    }

    /// The session got them.
    pub fn commit(&self, session_id: &str) {
        self.write("Delivered held messages", |messages| {
            messages.mark_delivered_from_hold(&self.ids, session_id)
        });
    }

    /// Part of them may have reached an agent, so they are not sent again.
    pub fn fail(&self, reason: &str) {
        self.write("Held messages failed", |messages| {
            messages.mark_held_failed(&self.ids, reason)
        });
    }

    /// None of it reached an agent, so they wait again. With `flush` a live agent gets them at once.
    pub fn release(&self, flush: bool) {
        if self.is_settled.replace(true) {
            return;
        }
        self.unreserve();
        if flush {
            self.held.flush(&self.project_id, &self.task_id, false);
        }
    }

    /// Rows that could not be written stay taken, so that nobody sends them twice.
    fn write(
        &self,
        label: &str,
        apply: impl FnOnce(&SentSessionMessageRepository<'_>) -> Result<usize, RepositoryError>,
    ) {
        if self.is_settled.replace(true) {
            return;
        }
        let parts = &self.held.parts;
        let write = || -> Result<usize, Failure> {
            let connection = parts.databases.get(&self.project_id)?;
            Ok(apply(&SentSessionMessageRepository::new(
                &connection,
                &*parts.stamps,
            ))?)
        };
        let task = short(&self.task_id);
        match write() {
            Ok(changed) => {
                let count = self.ids.len();
                tracing::info!("[held-messages] {label}: {changed} of {count} for task {task}");
                self.unreserve();
            }
            Err(error) => {
                tracing::error!(
                    "[held-messages] Could not record {label} for task {task}: {error}"
                );
                self.held.report("write", &*error);
            }
        }
    }

    fn unreserve(&self) {
        let mut claimed = self.held.claimed.borrow_mut();
        let Some(rows) = claimed.get_mut(&self.task_id) else {
            return;
        };
        for id in &self.ids {
            rows.remove(id);
        }
        if rows.is_empty() {
            claimed.remove(&self.task_id);
        }
    }

    /// `settleClaimFromReport`
    pub fn settle_from_report(&self, report: &InjectionReport, flush_on_release: bool) {
        if matches!(
            report.outcome,
            InjectionOutcome::Confirmed | InjectionOutcome::Unconfirmed
        ) {
            self.commit(&report.session_id);
        } else if report.may_have_reached_agent {
            let reason = report.reason.as_deref();
            self.fail(reason.unwrap_or("The delivery did not finish."));
        } else {
            self.release(flush_on_release);
        }
    }
}

impl fmt::Debug for HeldClaim {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HeldClaim")
            .field("ids", &self.ids)
            .field("is_settled", &self.is_settled)
            .finish_non_exhaustive()
    }
}

impl HeldMessages {
    /// `claimHeldMessages`: takes what is held for a task and not on its way.
    #[must_use]
    pub fn claim(self: &Rc<Self>, project_id: &str, task_id: &str) -> Option<Rc<HeldClaim>> {
        let read = || -> Result<_, Failure> {
            let connection = self.parts.databases.get(project_id)?;
            let messages = SentSessionMessageRepository::new(&connection, &*self.parts.stamps);
            Ok(messages.list_held_for_task(task_id)?)
        };
        let mut rows = match read() {
            Ok(rows) => rows,
            Err(error) => {
                let task = short(task_id);
                tracing::error!(
                    "[held-messages] Could not read the held messages of task {task}: {error}"
                );
                self.report("read", &*error);
                return None;
            }
        };
        rows.retain(|row| !self.is_row_claimed(task_id, &row.message.id));
        if rows.is_empty() {
            return None;
        }
        let ids: Vec<String> = rows.iter().map(|row| row.message.id.clone()).collect();
        let mut claimed = self.claimed.borrow_mut();
        claimed
            .entry(task_id.to_owned())
            .or_default()
            .extend(ids.iter().cloned());
        drop(claimed);
        Some(Rc::new(HeldClaim {
            held: self.clone(),
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            ids,
            text: self.format(self.texts(project_id, task_id, &rows)),
            is_settled: Cell::new(false),
        }))
    }

    /// `commitWhenSessionRuns`: for messages in the prompt of a session that starts.
    pub fn commit_when_session_runs(&self, claim: &Rc<HeldClaim>, session_id: &str) {
        let session = self.sessions().get(session_id);
        match session.map(|session| session.status) {
            Some(SessionStatus::Running) => self.commit_once_agent_starts(claim, session_id),
            Some(SessionStatus::Queued) => {
                let mut rides = self.pending_rides.borrow_mut();
                let replaced = rides.insert(session_id.to_owned(), claim.clone());
                drop(rides);
                if let Some(replaced) = replaced {
                    replaced.release(false);
                }
            }
            _ => claim.release(true),
        }
    }

    pub(super) fn commit_once_agent_starts(&self, claim: &Rc<HeldClaim>, session_id: &str) {
        if !self.sessions().is_agent_starting(session_id) {
            claim.commit(session_id);
            return;
        }
        let mut rides = self.launch_rides.borrow_mut();
        let replaced = rides.insert(session_id.to_owned(), claim.clone());
        drop(rides);
        if let Some(replaced) = replaced {
            replaced.release(false);
        }
    }

    /// The session ended. An agent that never started got nothing, unless its next launch says the prompt again.
    pub(super) fn settle_launch_ride(&self, session_id: &str) {
        let ride = self.launch_rides.borrow_mut().remove(session_id);
        let Some(ride) = ride else {
            return;
        };
        if !self.sessions().is_agent_starting(session_id) || self.replays_failed_launch(&ride) {
            ride.commit(session_id);
        } else {
            ride.release(true);
        }
    }

    fn replays_failed_launch(&self, ride: &HeldClaim) -> bool {
        let read = || -> Result<bool, Failure> {
            let connection = self.parts.databases.get(&ride.project_id)?;
            let sessions = SessionRepository::new(&connection, &*self.parts.stamps);
            let latest = sessions.get_latest_for_task(&ride.task_id)?;
            let failed_at = latest.and_then(|latest| latest.launch_failed_at);
            Ok(failed_at.is_some_and(|failed_at| !failed_at.is_empty()))
        };
        read().unwrap_or_else(|error| {
            let task = short(&ride.task_id);
            tracing::error!("[held-messages] Could not read the launch of task {task}: {error}");
            false
        })
    }

    /// `rideHeldCarriedByReplay`: a start says an earlier prompt again, which may hold these messages.
    pub fn ride_replay(
        self: &Rc<Self>,
        project_id: &str,
        task_id: &str,
        session_id: &str,
        prompt: &str,
    ) {
        let Some(claim) = self.claim(project_id, task_id) else {
            return;
        };
        if prompt.contains(&claim.text) {
            tracing::info!(
                "[held-messages] {} held message(s) of task {} ride its owed column message",
                claim.ids.len(),
                short(task_id)
            );
            self.commit_when_session_runs(&claim, session_id);
        } else {
            claim.release(false);
        }
    }

    /// `deliverOpeningRemainder`
    pub fn deliver_opening_remainder(self: &Rc<Self>, opening: OpeningRemainder) {
        let OpeningRemainder {
            session_id, held, ..
        } = opening;
        let in_prompt = held.clone().filter(|_| opening.is_held_in_prompt);
        let unsent = opening
            .unsent_prompt
            .filter(|prompt| !js::trim(prompt).is_empty());
        if let Some(message) = unsent {
            let on_report = opening.on_report;
            let message = AgentMessage {
                task_id: opening.task_id,
                session_id: session_id.clone(),
                message,
                mode: AutoCommandMode::Immediate,
                verifier: opening.verifier,
                freshly_spawned: true,
            };
            self.parts
                .messages
                .deliver_in_background(BackgroundMessage {
                    message,
                    on_outcome: Box::new(move |report| {
                        if let Some(on_report) = on_report {
                            on_report(report);
                        }
                        if let Some(carried) = in_prompt {
                            carried.settle_from_report(report, true);
                        }
                    }),
                });
        } else if let Some(claim) = in_prompt {
            self.commit_when_session_runs(&claim, &session_id);
        }
        let Some(held) = held else {
            return;
        };
        if opening.is_held_after_turn {
            self.paste_after_turn(&held, &session_id);
        } else if !opening.is_held_in_prompt {
            held.release(true);
        }
    }
}
