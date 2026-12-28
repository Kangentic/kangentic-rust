//! What the engine and the parts that wait call back.

use std::path::PathBuf;
use std::rc::{Rc, Weak};

use kangentic_shared_types::{
    ActivityReason, ActivityState, EventType, IdleReason, Number, SessionEvent,
};

use super::SessionTelemetry;
use crate::background_shell::{BACKGROUND_HOLD_ID, BgShellHost};
use crate::engine::{ActivityEngineHost, EndedTurn, ShellEndSource, TurnStartCause};
use crate::plan_approval_gate::PlanApprovalHost;
use crate::pty_activity_tracker::PtyActivityHost;
use crate::user_interrupt_coordinator::InterruptHost;

/// The telemetry, to the parts it owns.
pub(super) struct Owner(pub(super) Weak<SessionTelemetry>);

impl Owner {
    fn telemetry(&self) -> Option<Rc<SessionTelemetry>> {
        self.0.upgrade()
    }

    /// `ask`, or the empty answer once the telemetry is gone.
    fn ask<Answer: Default>(&self, ask: impl FnOnce(&SessionTelemetry) -> Answer) -> Answer {
        self.telemetry()
            .map_or_else(Answer::default, |telemetry| ask(&telemetry))
    }
}

impl ActivityEngineHost for Owner {
    fn on_activity_change(
        &self,
        session_id: &str,
        activity: ActivityState,
        reason: &ActivityReason,
    ) {
        self.ask(|telemetry| telemetry.activity_changed(session_id, activity, reason));
    }

    fn on_reason_change(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason) {
        self.ask(|telemetry| {
            telemetry
                .host
                .on_reason_change(session_id, activity, reason)
        });
    }

    fn on_synthetic_event(&self, session_id: &str, event: &SessionEvent) {
        self.ask(|telemetry| telemetry.push_event(session_id, event));
    }

    fn on_turn_ended(&self, session_id: &str, turn: EndedTurn, held_reported: bool) {
        self.ask(|telemetry| {
            telemetry
                .host
                .on_turn_ended(session_id, turn, held_reported)
        });
    }

    fn on_turn_ended_held(&self, session_id: &str, turn: EndedTurn) {
        self.ask(|telemetry| telemetry.host.on_turn_ended_held(session_id, turn));
    }

    fn on_turn_started(&self, session_id: &str, started_at: Number, cause: TurnStartCause) {
        self.ask(|telemetry| {
            telemetry
                .host
                .on_turn_started(session_id, started_at, cause)
        });
    }

    fn is_held(&self, session_id: &str) -> bool {
        self.ask(|telemetry| telemetry.host.is_activity_held(session_id))
    }
}

impl PtyActivityHost for Owner {
    fn output_shows_thinking(&self, session_id: &str) {
        self.ask(|telemetry| telemetry.pty_shows_thinking(session_id));
    }

    fn output_shows_idle(&self, session_id: &str, reason: IdleReason) {
        self.ask(|telemetry| telemetry.pty_shows_idle(session_id, reason));
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.ask(|telemetry| telemetry.session_activity(session_id))
    }

    fn is_session_running(&self, session_id: &str) -> bool {
        self.ask(|telemetry| telemetry.host.is_session_running(session_id))
    }
}

impl PlanApprovalHost for Owner {
    fn approves_plans(&self, session_id: &str) -> bool {
        self.ask(|telemetry| telemetry.host.approves_plan_automatically(session_id))
    }

    fn may_approve_tool(&self, session_id: &str, tool: &str) -> bool {
        self.ask(|telemetry| telemetry.host.may_approve_plan_tool(session_id, tool))
    }

    fn release(&self, session_id: &str, event: SessionEvent) {
        self.ask(|telemetry| telemetry.process_admitted_events(session_id, vec![event], true));
    }
}

impl InterruptHost for Owner {
    fn push_event(&self, session_id: &str, event: &SessionEvent) {
        self.ask(|telemetry| telemetry.push_event(session_id, event));
    }
}

impl BgShellHost for Owner {
    fn root_pid(&self, session_id: &str) -> Option<u32> {
        self.ask(|telemetry| telemetry.host.session_root_pid(session_id))
    }

    fn active_shell_count(&self, session_id: &str) -> u32 {
        self.ask(|telemetry| {
            let state = telemetry.engine.state(session_id);
            state.map_or(0, |state| state.shell_count())
        })
    }

    fn named_shell_ids(&self, session_id: &str) -> Vec<String> {
        self.ask(|telemetry| {
            let state = telemetry.engine.state(session_id).unwrap_or_default();
            [
                state.background_shell_ids,
                state.exempt_background_shell_ids,
            ]
            .concat()
        })
    }

    fn pending_tool_count(&self, session_id: &str) -> u32 {
        self.ask(|telemetry| {
            let state = telemetry.engine.state(session_id);
            state.map_or(0, |state| state.pending_tool_count)
        })
    }

    fn shell_output_file(&self, session_id: &str, shell_id: &str) -> Option<PathBuf> {
        self.ask(|telemetry| {
            telemetry
                .host
                .background_shell_output_file(session_id, shell_id)
        })
    }

    fn terminated_shells_in_transcript(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Vec<String> {
        self.ask(|telemetry| {
            telemetry
                .host
                .terminated_background_shells(session_id, shell_ids)
        })
    }

    fn ledger_only_shell_ids(&self, session_id: &str) -> Vec<String> {
        self.ask(|telemetry| {
            let state = telemetry.engine.state(session_id).unwrap_or_default();
            let open = telemetry
                .open_work
                .borrow()
                .get(session_id)
                .background_shells;
            open.into_iter()
                .map(|shell| shell.id)
                .filter(|shell_id| !state.tracks_shell(shell_id))
                .collect()
        })
    }

    fn is_agent_absence_candidate(&self, session_id: &str) -> bool {
        self.ask(|telemetry| telemetry.host.is_agent_absence_candidate(session_id))
    }

    fn end_expired_holders(&self, session_id: &str) {
        self.ask(|telemetry| telemetry.end_expired_holders(session_id));
    }

    fn on_natural_exit(&self, session_id: &str, exited_count: u32) {
        self.ask(|telemetry| {
            for _ in 0..exited_count {
                let detail = IdleReason::NaturalExit.as_str();
                telemetry.push_new_event(session_id, EventType::BackgroundShellEnd, detail);
                telemetry
                    .engine
                    .mark_background_shell_ended(session_id, None, None);
            }
        });
    }

    fn on_shell_pid_exited(&self, session_id: &str, shell_id: &str) {
        // The hold is no process, so no process of that id says that it ended.
        if shell_id == BACKGROUND_HOLD_ID {
            return;
        }
        self.ask(|telemetry| {
            telemetry.end_shell(session_id, shell_id, None);
            telemetry.close_shell(session_id, shell_id);
        });
    }

    fn on_named_shell_likely_exited(&self, session_id: &str, shell_id: &str) {
        // The ledger keeps it, because nothing said that it ended.
        self.ask(|telemetry| telemetry.end_shell(session_id, shell_id, None));
    }

    fn on_named_shell_terminated(&self, session_id: &str, shell_id: &str) {
        self.ask(|telemetry| {
            telemetry.end_shell(session_id, shell_id, Some(ShellEndSource::Transcript));
            telemetry.close_shell(session_id, shell_id);
        });
    }

    fn on_ledger_shell_terminated(&self, session_id: &str, shell_id: &str) {
        self.ask(|telemetry| telemetry.close_shell(session_id, shell_id));
    }

    fn on_root_process_died(&self, session_id: &str) {
        self.ask(|telemetry| telemetry.engine.force_idle(session_id, false));
    }

    fn on_agent_process_absent(&self, session_id: &str) {
        self.ask(|telemetry| telemetry.host.retire_agentless_session(session_id));
    }

    fn on_shells_observed_alive(&self, session_id: &str) {
        self.ask(|telemetry| telemetry.engine.mark_background_shells_alive(session_id));
    }
}
