//! What one session's telemetry holds, as data: an app that is replaced while the agent works hands it to the next one.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use kangentic_shared_types::SessionEvent;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{SessionParser, SessionTelemetry};
use crate::command_detectors::PendingPush;
use crate::conversation_switch_gate::GateState;
use crate::open_work_ledger::SessionLedger;
use crate::plan_mode_trail::PlanModeChange;
use crate::usage_accumulator::CarriedUsage;

/// See [`SessionTelemetry::carried`]. What only counts for some seconds, such as a key the user has just pressed to
/// interrupt the agent, is not in it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CarriedTelemetry {
    engine: Value,
    usage: CarriedUsage,
    open_work: Option<SessionLedger>,
    shell_outputs: HashMap<String, String>,
    plan_modes: VecDeque<PlanModeChange>,
    opens_pull_request: bool,
    push: Option<PendingPush>,
    conversation_switches: Option<GateState>,
    /// The hooks work, so the terminal's output says nothing of the activity.
    reads_hooks_alone: bool,
    is_agent_id_checked: bool,
    reported_agent_id: Option<String>,
    has_status: bool,
    last_seen_open_at_ms: Option<f64>,
    events: Vec<SessionEvent>,
}

impl SessionTelemetry {
    /// All that is known of the session, for the app that goes on with it. `None` when nothing follows it.
    ///
    /// What is held back for some seconds is passed on first, so call it once all events are read.
    #[must_use]
    pub fn carried(&self, session_id: &str) -> Option<CarriedTelemetry> {
        self.plan_approvals.release_held(session_id);
        let events = self.events.borrow().get(session_id).cloned();
        let shell_outputs = self.reported_shell_outputs.borrow();
        Some(CarriedTelemetry {
            engine: self.engine.carried_state(session_id)?,
            usage: self.usage.borrow().carried(session_id),
            open_work: self.open_work.borrow().carried(session_id),
            shell_outputs: shell_outputs.get(session_id).cloned().unwrap_or_default(),
            plan_modes: self.plan_modes.borrow().carried(session_id),
            opens_pull_request: self.pull_requests.borrow().has_pending(session_id),
            push: self.pushes.borrow().carried(session_id),
            conversation_switches: self.conversation_switches.borrow().carried(session_id),
            reads_hooks_alone: self.pty_tracker.is_suppressed(session_id),
            is_agent_id_checked: self.agent_id_checked.borrow().contains(session_id),
            reported_agent_id: self.reported_agent_ids.borrow().get(session_id).cloned(),
            has_status: self.status_seen.borrow().contains(session_id),
            last_seen_open_at_ms: self.last_seen_open_at_ms.borrow().get(session_id).copied(),
            events: events.map_or_else(Vec::new, |log| {
                log.borrow()
                    .iter()
                    .map(|event| SessionEvent::clone(event))
                    .collect()
            }),
        })
    }

    /// Follows a session from where another app stopped, in place of [`Self::init_session`]. Its terminal runs. `false`
    /// when what was carried cannot be read, and then the session is unknown here.
    pub fn take_over_session(
        &self,
        session_id: &str,
        parser: Option<Rc<dyn SessionParser>>,
        carried: CarriedTelemetry,
    ) -> bool {
        let id = || session_id.to_owned();
        self.parsers
            .borrow_mut()
            .extend(parser.map(|parser| (id(), parser)));
        self.usage.borrow_mut().take_over(session_id, carried.usage);
        if let Some(open_work) = carried.open_work {
            let mut ledger = self.open_work.borrow_mut();
            ledger.take_over(session_id, open_work);
            // Nobody could hear of an end meanwhile.
            ledger.defer_expiry(session_id, self.timers.now_ms());
        }
        self.reported_shell_outputs
            .borrow_mut()
            .insert(id(), carried.shell_outputs);
        self.plan_modes
            .borrow_mut()
            .take_over(session_id, carried.plan_modes);
        if carried.opens_pull_request {
            self.pull_requests.borrow_mut().take_over(session_id);
        }
        if let Some(push) = carried.push {
            self.pushes.borrow_mut().take_over(session_id, push);
        }
        if let Some(switches) = carried.conversation_switches {
            self.conversation_switches
                .borrow_mut()
                .take_over(session_id, switches);
        }
        if carried.is_agent_id_checked {
            self.agent_id_checked.borrow_mut().insert(id());
        }
        self.reported_agent_ids
            .borrow_mut()
            .extend(carried.reported_agent_id.map(|agent_id| (id(), agent_id)));
        if carried.has_status {
            self.status_seen.borrow_mut().insert(id());
        }
        self.last_seen_open_at_ms
            .borrow_mut()
            .extend(carried.last_seen_open_at_ms.map(|seen_at| (id(), seen_at)));
        let events = carried.events.into_iter().map(Rc::new).collect();
        let log = Rc::new(RefCell::new(events));
        self.events.borrow_mut().insert(id(), log);

        if !self.engine.take_over_session(session_id, &carried.engine) {
            self.remove_session(session_id);
            return false;
        }
        if carried.reads_hooks_alone {
            self.pty_tracker.suppress(session_id);
        }
        if let Some(watcher) = &self.shell_watcher {
            watcher.register_session(session_id);
        }
        self.report_usage(session_id);
        true
    }
}
