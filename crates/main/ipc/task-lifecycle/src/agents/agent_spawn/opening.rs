//! `deliverTypedOpening`: the first prompt of an agent that takes none on its command line.

use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_automations::turn_end::{
    OPENING_BOOT_SCREEN_WAIT_MS, OPENING_INPUT_WAIT_MS, OpeningFailure, OpeningPrompt,
};
use kangentic_automations::{AbortController, AbortSignal};
use kangentic_shared_types::{AutoCommandMode, SessionStatus};
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome,
};

use super::run::SpawnRun;
use crate::app::Failure;

/// What a card calls the opening.
const OPENING_PROMPT_LABEL: &str = "its first prompt";

impl SpawnRun {
    /// `false` when it did not land. One that waits for its agent goes on by itself, and later messages wait for it.
    pub(super) async fn type_opening(self: &Rc<Self>, text: String) -> Result<bool, Failure> {
        let Some(session_id) = self.session_now()? else {
            return Ok(false);
        };
        let opening = TypedOpening {
            run: self.clone(),
            session_id,
            text,
        };
        let signal = self.request.signal.clone();
        if self.status_of(&opening.session_id) == Some(SessionStatus::Queued) {
            self.defer(Box::pin(opening.type_when_started()));
            return Ok(true);
        }
        if !opening.is_on_boot_screen().await {
            return opening.type_now(signal).await;
        }
        self.defer(Box::pin(opening.wait_out_boot_screen()));
        Ok(true)
    }

    /// `inBackground`
    fn defer(self: &Rc<Self>, landing: LocalBoxFuture<'static, Result<bool, Failure>>) {
        let run = self.clone();
        let landing = async move {
            landing.await.unwrap_or_else(|error| {
                run.app.report_step(&error, "spawn", "opening_prompt");
                tracing::error!(
                    "[spawnAgent] Task {}: the deferred opening prompt failed: {error}",
                    run.request.short_id()
                );
                false
            })
        };
        let landing = landing.boxed_local().shared();
        self.deferred_opening.replace(Some(landing.clone()));
        self.recap_turn.replace(Some(landing.clone()));
        self.detach(landing.map(drop));
    }
}

struct TypedOpening {
    run: Rc<SpawnRun>,
    session_id: String,
    text: String,
}

impl TypedOpening {
    /// `typeOpening`
    async fn type_now(&self, signal: AbortSignal) -> Result<bool, Failure> {
        let run = &self.run;
        let message = run.message_to(
            &self.session_id,
            self.text.clone(),
            AutoCommandMode::Immediate,
            true,
        )?;
        let failure = run
            .app
            .typing
            .deliver_opening_prompt(OpeningPrompt {
                message,
                signal,
                is_single_submit: false,
            })
            .await;
        let Some(OpeningFailure {
            is_cancelled,
            reason,
        }) = failure
        else {
            return Ok(true);
        };
        let label = || vec![OPENING_PROMPT_LABEL.to_owned()];
        run.reports_to_card(&run.request.task.title)(InjectionReport {
            task_id: run.request.task.id.clone(),
            session_id: self.session_id.clone(),
            commands: label(),
            outcome: if is_cancelled {
                ReportOutcome::Cancelled
            } else {
                ReportOutcome::Failed
            },
            unconfirmed_commands: label(),
            discarded_draft: None,
            interrupted_turn: false,
            escalated: false,
            reason: Some(reason),
            text_reached_agent: true,
            reached_permission_prompt: false,
        })?;
        Ok(false)
    }

    /// `onBootScreen`: the agent runs, and shows something else than its input box.
    async fn is_on_boot_screen(&self) -> bool {
        let signal = &self.run.request.signal;
        let sessions = &self.run.app.sessions;
        let is_at_input = sessions
            .input_ready(&self.session_id, OPENING_INPUT_WAIT_MS, signal)
            .await;
        !is_at_input
            && !signal.is_aborted()
            && self.run.status_of(&self.session_id) == Some(SessionStatus::Running)
    }

    /// `sessionStoodDown`: it was paused, or the task has another one.
    fn has_stood_down(&self) -> Result<bool, Failure> {
        let current = self.run.session_now()?;
        let is_suspended = self.run.status_of(&self.session_id) == Some(SessionStatus::Suspended);
        Ok(is_suspended || current.is_some_and(|current| current != self.session_id))
    }

    /// `waitOutBootScreen`
    async fn wait_out_boot_screen(self) -> Result<bool, Failure> {
        let run = &self.run;
        let superseded = AbortController::new();
        let _tracked = run
            .app
            .passes
            .track_delivery(&run.request.task.id, &superseded);
        let forwarded = superseded.clone();
        let _forwarding = run.request.signal.on_abort(move || forwarded.abort());
        let signal = superseded.signal();
        let is_at_input = run
            .app
            .sessions
            .input_ready(&self.session_id, OPENING_BOOT_SCREEN_WAIT_MS, signal)
            .await;
        if !is_at_input && self.has_stood_down()? {
            return Ok(false);
        }
        self.type_now(signal.clone()).await
    }

    async fn type_when_started(self) -> Result<bool, Failure> {
        let signal = self.run.request.signal.clone();
        let typing = &self.run.app.typing;
        if !typing
            .queued_session_started(&self.session_id, Some(signal.clone()))
            .await
        {
            return Ok(false);
        }
        if self.is_on_boot_screen().await {
            return self.wait_out_boot_screen().await;
        }
        if self.has_stood_down()? {
            return Ok(false);
        }
        self.type_now(signal).await
    }
}
