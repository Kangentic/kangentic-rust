//! The port's half of `node scripts/port-speed.mjs activity-tracking`. The engine that decides whether an agent
//! works is measured in the part `app-messages-sessions`, so on both sides one that does nothing stands in for it.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::path::PathBuf;
use std::rc::Rc;

use kangentic_activity_tracking::background_shell::RootProcess;
use kangentic_activity_tracking::{
    ActivityEngine, AgentSessionIdReport, BackgroundShellServiceOutcome, CommandReader, EndedTurn,
    EngineState, SessionTelemetry, ShellEndSource, SystemClock, TelemetryHost, TelemetryParts,
    Timers, TurnEngine, TurnStartCause,
};
use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshot, Number, SessionEvent, SessionUsage,
};
use kangentic_speed_kit::{Counted, Speed};
use serde::Deserialize;

#[global_allocator]
static COUNTED: Counted = Counted;

#[derive(Deserialize)]
struct Session {
    id: String,
    held: Vec<SessionEvent>,
    next: Vec<SessionEvent>,
    usage: SessionUsage,
}

/// The engine, the telemetry's owner and the reader of commands, all of which do nothing.
struct Nothing;

impl TurnEngine for Nothing {
    fn state(&self, _: &str) -> Option<EngineState> {
        Some(working())
    }
    fn process_event(&self, _: &str, _: &SessionEvent) {}
    fn discard_interrupted_turn_work(&self, _: &str) {}
}

fn working() -> EngineState {
    EngineState {
        activity: ActivityState::Thinking,
        ..EngineState::default()
    }
}

impl ActivityEngine for Nothing {
    fn session_ids(&self) -> Vec<String> {
        Vec::new()
    }
    fn state_or_new(&self, _: &str) -> EngineState {
        working()
    }
    fn init_session(&self, _: &str, _: bool) {}
    fn carried_state(&self, _: &str) -> Option<serde_json::Value> {
        None
    }
    fn take_over_session(&self, _: &str, _: &serde_json::Value) -> bool {
        false
    }
    fn delete_session(&self, _: &str) {}
    fn dispose(&self) {}
    fn is_internal_agent_event(&self, _: &str, _: &SessionEvent) -> bool {
        false
    }
    fn force_thinking(&self, _: &str, _: bool) {}
    fn force_idle(&self, _: &str, _: bool) {}
    fn mark_thinking_signal(&self, _: &str) {}
    fn mark_idle_authoritative(&self, _: &str) {}
    fn restart_idle_clock(&self, _: &str) -> bool {
        false
    }
    fn set_idle_timestamp(&self, _: &str, _: f64) {}
    fn mark_background_shell_ended(&self, _: &str, _: Option<&str>, _: Option<ShellEndSource>) {}
    fn mark_background_shells_alive(&self, _: &str) {}
    fn mark_background_shells_as_services(
        &self,
        _: &str,
        _: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>> {
        None
    }
    fn mark_permission_rejected(&self, _: &str, _: &str) {}
    fn is_turn_held_by_background_work(&self, _: &str) -> bool {
        false
    }
    fn activity_reason(&self, _: &str) -> Option<ActivityReason> {
        None
    }
    fn stats_snapshot(&self, _: &str) -> Option<ActivityStatsSnapshot> {
        None
    }
    fn mark_pty_output(&self, _: &str) {}
    fn mark_pty_chunk(&self, _: &str) {}
}

impl TelemetryHost for Nothing {
    fn on_usage_change(&self, _: &str, _: &SessionUsage) {}
    fn on_activity_change(&self, _: &str, _: ActivityState, _: &ActivityReason) {}
    fn on_reason_change(&self, _: &str, _: ActivityState, _: &ActivityReason) {}
    fn on_turn_ended(&self, _: &str, _: EndedTurn, _: bool) {}
    fn on_turn_ended_held(&self, _: &str, _: EndedTurn) {}
    fn on_turn_started(&self, _: &str, _: Number, _: TurnStartCause) {}
    fn on_event(&self, _: &str, _: &SessionEvent) {}
    fn on_idle_timeout(&self, _: &str) {}
    fn on_plan_exit(&self, _: &str) {}
    fn on_pull_request_candidate(&self, _: &str) {}
    fn on_branch_pushed(&self, _: &str, _: &str) {}
    fn on_artifact_published(&self, _: &str, _: &[String], _: Option<&str>) {}
    fn on_artifact_published_without_link(&self, _: &str) {}
    fn on_agent_session_id(&self, _: &str, _: &str, _: AgentSessionIdReport) {}
    fn agent_session_id_of(&self, _: &str) -> Option<String> {
        None
    }
    fn on_session_start_transcript_path(&self, _: &str, _: &str, _: &str) {}
    fn confirm_background_move(&self, _: &str, _: &str, _: &str, _: Box<dyn FnOnce(bool)>) {}
    fn request_suspend(&self, _: &str) {}
    fn is_session_running(&self, _: &str) -> bool {
        true
    }
    fn is_idle_timeout_exempt(&self, _: &str) -> bool {
        false
    }
    fn is_task_open(&self, _: &str) -> bool {
        false
    }
    fn is_activity_held(&self, _: &str) -> bool {
        false
    }
    fn session_root_process(&self, _: &str) -> Option<RootProcess> {
        None
    }
    fn background_shell_output_file(&self, _: &str, _: &str) -> Option<PathBuf> {
        None
    }
    fn terminated_background_shells(&self, _: &str, _: &[String]) -> Vec<String> {
        Vec::new()
    }
    fn reports_background_shell_ends(&self, _: &str) -> bool {
        true
    }

    fn rejected_permission_tools(&self, _: &str, _: &[&str], _: Number) -> Vec<String> {
        Vec::new()
    }
    fn approves_plan_automatically(&self, _: &str) -> bool {
        false
    }
    fn may_approve_plan_tool(&self, _: &str, _: &str) -> bool {
        false
    }
    fn is_agent_absence_candidate(&self, _: &str) -> bool {
        false
    }
    fn retire_agentless_session(&self, _: &str) {}
}

/// None of the events is a shell command, so nobody is asked.
impl CommandReader for Nothing {
    fn opens_pull_request(&self, _: &str) -> bool {
        false
    }
    fn pushed_branch(&self, _: &str, _: bool) -> Option<String> {
        None
    }
    fn hook_detail_cap(&self) -> usize {
        2000
    }
}

fn main() {
    let speed = Speed::start();
    let sessions: Vec<Session> = serde_json::from_str(&speed.read("sessions.json")).unwrap();
    let nothing = Rc::new(Nothing);
    let telemetry = SessionTelemetry::new(
        TelemetryParts {
            timers: Rc::new(Timers::new(Rc::new(SystemClock::default()))),
            host: nothing.clone(),
            commands: nothing.clone(),
            shells: None,
            debug_snapshots: None,
        },
        |_| nothing,
    );
    for session in &sessions {
        telemetry.init_session(&session.id, None, false);
        telemetry.ingest_events(&session.id, session.held.clone(), true);
    }

    let batches = || -> Vec<(&str, Vec<SessionEvent>)> {
        let next = |session: &'_ Session| session.next.clone();
        sessions
            .iter()
            .map(|session| (session.id.as_str(), next(session)))
            .collect()
    };
    let singles = || -> Vec<(&str, Vec<SessionEvent>)> {
        let turns = 0..sessions[0].next.len();
        let of_turn = |turn: usize| {
            let one = move |session: &Session| vec![session.next[turn].clone()];
            sessions
                .iter()
                .map(move |session| (session.id.as_str(), one(session)))
        };
        turns.flat_map(of_turn).collect()
    };
    let ingest = |given: Vec<(&str, Vec<SessionEvent>)>| {
        for (id, events) in given {
            telemetry.ingest_events(id, events, true);
        }
    };
    let last_held = |(): &()| {
        let held = telemetry.events_for_session(&sessions[3].id);
        format!("{} {}", held.len(), held[499].tool_id.as_deref().unwrap())
    };
    speed.case_from(
        "take 400 events of 20 agents, one at a time",
        singles,
        ingest,
        last_held,
    );
    speed.case_from(
        "take 400 events of 20 agents, 20 at a time",
        batches,
        ingest,
        last_held,
    );

    let mut output_tokens = 1200;
    speed.case_from(
        "take a status report of each of 20 agents",
        || -> Vec<(&str, SessionUsage)> {
            output_tokens += 50;
            let report = |session: &Session| {
                let mut usage = session.usage.clone();
                usage.context_window.total_output_tokens = Number::from(f64::from(output_tokens));
                usage
            };
            sessions
                .iter()
                .map(|session| (session.id.as_str(), report(session)))
                .collect()
        },
        |given| {
            for (id, usage) in given {
                telemetry.process_status_update(id, usage);
            }
        },
        |()| {
            let cache = telemetry.usage_cache();
            let usage = &cache[&sessions[3].id];
            format!(
                "{} {} {}",
                usage.context_window.total_output_tokens.get(),
                usage.model.id,
                usage.rate_limits.as_ref().unwrap().len(),
            )
        },
    );
    telemetry.dispose();
}
