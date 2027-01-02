//! Keeps a plan the app approves by itself from ever showing as "needs you".
//!
//! One permission request runs two hooks at once. One reports that the session waits on the user, the other
//! approves the plan and leaves a marker, and either can come first. So the report is held:
//!
//! - A plan's report waits [`PLAN_APPROVAL_HOLD`] for the end of the plan tool, and a marker restarts that
//!   wait. The end drops the report. Without one the report goes on, late, because the agent did not take
//!   the answer.
//! - Another tool's report waits [`TOOL_APPROVAL_WAIT`] for a marker, and then [`TOOL_APPROVAL_HOLD`] for the
//!   end of that tool. Markers, reports and ends pair with the oldest of the same tool.
//! - The end of the turn, and a new prompt, drop every held tool report. After the session's end nothing is
//!   held.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use kangentic_shared_types::{AgentTool, EventType, IdleReason, SessionEvent};

use crate::events::{is_permission_idle, named_tool, new_event};
use crate::timers::{TimerId, Timers};

/// How long a plan's report waits for the end of the plan tool.
pub const PLAN_APPROVAL_HOLD: Duration = Duration::from_secs(2);

/// How long a plan's marker counts.
pub const PLAN_APPROVAL_MARKER_WINDOW: Duration = Duration::from_secs(15);

/// How long another tool's report waits for a marker.
pub const TOOL_APPROVAL_WAIT: Duration = Duration::from_secs(1);

/// How long another tool's report waits for the end of the tool, once a marker came.
pub const TOOL_APPROVAL_HOLD: Duration = Duration::from_secs(30);

/// How long another tool's marker counts when it came before the report.
pub const TOOL_APPROVAL_MARKER_WINDOW: Duration = Duration::from_secs(5);

/// What the gate asks its owner, and tells it. A call may call the gate again.
pub trait PlanApprovalHost {
    /// Whether the app approves this session's plans now.
    fn approves_plans(&self, session_id: &str) -> bool;

    /// Whether the agent's hook may answer a prompt for this tool.
    fn may_approve_tool(&self, session_id: &str, tool: &str) -> bool;

    /// Handle a held event now, late.
    fn release(&self, session_id: &str, event: SessionEvent);
}

struct Marker {
    at_ms: f64,
    detail: Option<String>,
}

struct Held {
    event: SessionEvent,
    timer: TimerId,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolHoldPhase {
    AwaitingMarker,
    AwaitingToolEnd,
}

struct HeldTool {
    tool: String,
    event: SessionEvent,
    phase: ToolHoldPhase,
    timer: TimerId,
}

struct ToolMarker {
    tool: String,
    at_ms: f64,
}

#[derive(Default)]
struct GateState {
    markers: HashMap<String, Marker>,
    held: HashMap<String, Held>,
    held_tools: HashMap<String, Vec<HeldTool>>,
    tool_markers: HashMap<String, Vec<ToolMarker>>,
    ended: HashSet<String>,
}

/// One gate for all sessions.
pub struct PlanApprovalGate {
    this: Weak<Self>,
    timers: Rc<Timers>,
    host: Rc<dyn PlanApprovalHost>,
    state: RefCell<GateState>,
}

impl PlanApprovalGate {
    #[must_use]
    pub fn new(timers: Rc<Timers>, host: Rc<dyn PlanApprovalHost>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            timers,
            host,
            state: RefCell::default(),
        })
    }

    /// The events to handle now, in order, for one that came in.
    pub fn admit(&self, session_id: &str, event: SessionEvent) -> Vec<SessionEvent> {
        let tool = named_tool(&event);
        match event.r#type.known() {
            Some(EventType::PlanApprovalSent) => {
                self.note_plan_marker(session_id, event.detail.clone());
                vec![event]
            }
            Some(EventType::ToolApprovalSent) => {
                if let Some(tool) = tool {
                    self.note_tool_marker(session_id, tool);
                }
                vec![event]
            }
            Some(EventType::Idle) if is_permission_idle(&event) && tool.is_some() => {
                self.admit_permission_idle(session_id, event)
            }
            Some(EventType::ToolEnd) if tool == Some(AgentTool::ExitPlanMode.as_str()) => {
                self.admit_plan_end(session_id, event)
            }
            Some(EventType::ToolEnd | EventType::Interrupted) if tool.is_some() => {
                if let Some(tool) = tool {
                    self.drop_held_tool(session_id, tool);
                }
                vec![event]
            }
            _ => {
                if ends_or_starts_a_turn(&event) {
                    self.forget_tool_waits(session_id);
                }
                vec![event]
            }
        }
    }

    /// The session's agent has ended, so nothing of it is held from here on.
    pub fn end(&self, session_id: &str) {
        self.drop_held(session_id);
        self.forget_tool_waits(session_id);
        self.state.borrow_mut().ended.insert(session_id.to_owned());
    }

    /// Passes on what is held of this session now, for an app that is about to hand it over. Nobody would time it after.
    pub fn release_held(&self, session_id: &str) {
        let held = self.state.borrow_mut().held.remove(session_id);
        let held_tools = self.state.borrow_mut().held_tools.remove(session_id);
        let held = held.map(|held| (held.timer, held.event)).into_iter();
        let held_tools = held_tools.into_iter().flatten();
        for (timer, event) in held.chain(held_tools.map(|held| (held.timer, held.event))) {
            self.timers.clear(timer);
            self.host.release(session_id, event);
        }
    }

    /// Forgets a session.
    pub fn clear(&self, session_id: &str) {
        {
            let mut state = self.state.borrow_mut();
            state.markers.remove(session_id);
            state.ended.remove(session_id);
        }
        self.drop_held(session_id);
        self.forget_tool_waits(session_id);
    }

    /// Forgets every session.
    pub fn dispose(&self) {
        let state = self.state.take();
        let held = state.held.into_values().map(|held| held.timer);
        let held_tools = state
            .held_tools
            .into_values()
            .flatten()
            .map(|held| held.timer);
        for timer in held.chain(held_tools) {
            self.timers.clear(timer);
        }
    }

    fn is_fresh(&self, at_ms: f64, window: Duration) -> bool {
        self.timers.now_ms() - at_ms <= window.as_secs_f64() * 1000.0
    }

    /// The answer is sent, and a held report now waits for the agent to act on it.
    fn note_plan_marker(&self, session_id: &str, detail: Option<String>) {
        let at_ms = self.timers.now_ms();
        let held = {
            let mut state = self.state.borrow_mut();
            state
                .markers
                .insert(session_id.to_owned(), Marker { at_ms, detail });
            state.held.get(session_id).map(|held| held.event.clone())
        };
        if let Some(event) = held {
            self.hold(session_id, event);
        }
    }

    fn admit_permission_idle(&self, session_id: &str, event: SessionEvent) -> Vec<SessionEvent> {
        if self.state.borrow().ended.contains(session_id) {
            return vec![event];
        }
        let tool = event.tool.clone().unwrap_or_default();
        if tool == AgentTool::ExitPlanMode.as_str() {
            if !self.has_fresh_marker(session_id) && !self.host.approves_plans(session_id) {
                return vec![event];
            }
            self.hold(session_id, event);
        } else if self.take_fresh_tool_marker(session_id, &tool) {
            self.hold_tool(session_id, tool, event, ToolHoldPhase::AwaitingToolEnd);
        } else if self.host.approves_plans(session_id)
            && self.host.may_approve_tool(session_id, &tool)
        {
            self.hold_tool(session_id, tool, event, ToolHoldPhase::AwaitingMarker);
        } else {
            return vec![event];
        }
        Vec::new()
    }

    /// The plan was approved, by the app when its marker is there.
    fn admit_plan_end(&self, session_id: &str, event: SessionEvent) -> Vec<SessionEvent> {
        self.drop_held(session_id);
        if !self.has_fresh_marker(session_id) {
            return vec![event];
        }
        let marker = self.state.borrow_mut().markers.remove(session_id);
        let mut approved = new_event(self.timers.now_ms(), EventType::PlanAutoApproved);
        approved.detail = marker.and_then(|marker| marker.detail);
        vec![event, approved]
    }

    fn hold(&self, session_id: &str, event: SessionEvent) {
        self.drop_held(session_id);
        let (this, id) = (self.this.clone(), session_id.to_owned());
        let timer = self.timers.after(PLAN_APPROVAL_HOLD, move || {
            if let Some(gate) = this.upgrade() {
                gate.release_plan(&id);
            }
        });
        let held = Held { event, timer };
        self.state
            .borrow_mut()
            .held
            .insert(session_id.to_owned(), held);
    }

    /// The plan tool did not end in time. The marker is spent too, because the agent never acted on it.
    fn release_plan(&self, session_id: &str) {
        let held = {
            let mut state = self.state.borrow_mut();
            state.markers.remove(session_id);
            state.held.remove(session_id)
        };
        if let Some(held) = held {
            self.host.release(session_id, held.event);
        }
    }

    fn has_fresh_marker(&self, session_id: &str) -> bool {
        let mut state = self.state.borrow_mut();
        let Some(marker) = state.markers.get(session_id) else {
            return false;
        };
        let fresh = self.is_fresh(marker.at_ms, PLAN_APPROVAL_MARKER_WINDOW);
        if !fresh {
            state.markers.remove(session_id);
        }
        fresh
    }

    fn drop_held(&self, session_id: &str) {
        let held = self.state.borrow_mut().held.remove(session_id);
        if let Some(held) = held {
            self.timers.clear(held.timer);
        }
    }

    fn hold_tool(&self, session_id: &str, tool: String, event: SessionEvent, phase: ToolHoldPhase) {
        let held = HeldTool {
            tool,
            event,
            phase,
            timer: self.tool_timer(session_id, phase),
        };
        let mut state = self.state.borrow_mut();
        state
            .held_tools
            .entry(session_id.to_owned())
            .or_default()
            .push(held);
    }

    fn tool_timer(&self, session_id: &str, phase: ToolHoldPhase) -> TimerId {
        let wait = match phase {
            ToolHoldPhase::AwaitingMarker => TOOL_APPROVAL_WAIT,
            ToolHoldPhase::AwaitingToolEnd => TOOL_APPROVAL_HOLD,
        };
        let (this, id) = (self.this.clone(), session_id.to_owned());
        self.timers.after_with_id(wait, move |timer| {
            if let Some(gate) = this.upgrade() {
                gate.release_tool(&id, timer);
            }
        })
    }

    fn release_tool(&self, session_id: &str, timer: TimerId) {
        let held = self.take_held_tool(session_id, |held| held.timer == timer);
        if let Some(held) = held {
            self.host.release(session_id, held.event);
        }
    }

    /// Answers the oldest report of the tool that has no answer yet, or waits for one.
    fn note_tool_marker(&self, session_id: &str, tool: &str) {
        let is_waiting =
            |held: &&mut HeldTool| held.tool == tool && held.phase == ToolHoldPhase::AwaitingMarker;
        let mut state = self.state.borrow_mut();
        let waiting = state
            .held_tools
            .get_mut(session_id)
            .and_then(|held| held.iter_mut().find(is_waiting));
        if let Some(waiting) = waiting {
            self.timers.clear(waiting.timer);
            waiting.phase = ToolHoldPhase::AwaitingToolEnd;
            waiting.timer = self.tool_timer(session_id, waiting.phase);
            return;
        }
        let markers = state.tool_markers.entry(session_id.to_owned()).or_default();
        markers.retain(|marker| self.is_fresh(marker.at_ms, TOOL_APPROVAL_MARKER_WINDOW));
        markers.push(ToolMarker {
            tool: tool.to_owned(),
            at_ms: self.timers.now_ms(),
        });
    }

    fn take_fresh_tool_marker(&self, session_id: &str, tool: &str) -> bool {
        let mut state = self.state.borrow_mut();
        let Some(markers) = state.tool_markers.get_mut(session_id) else {
            return false;
        };
        markers.retain(|marker| self.is_fresh(marker.at_ms, TOOL_APPROVAL_MARKER_WINDOW));
        let index = markers.iter().position(|marker| marker.tool == tool);
        if let Some(index) = index {
            markers.remove(index);
        }
        if markers.is_empty() {
            state.tool_markers.remove(session_id);
        }
        index.is_some()
    }

    /// The tool ended. Its oldest answered report waits on nobody, or else its oldest one.
    fn drop_held_tool(&self, session_id: &str, tool: &str) {
        let answered =
            |held: &HeldTool| held.tool == tool && held.phase == ToolHoldPhase::AwaitingToolEnd;
        let held = self
            .take_held_tool(session_id, answered)
            .or_else(|| self.take_held_tool(session_id, |held| held.tool == tool));
        if let Some(held) = held {
            self.timers.clear(held.timer);
        }
    }

    fn take_held_tool(
        &self,
        session_id: &str,
        wanted: impl Fn(&HeldTool) -> bool,
    ) -> Option<HeldTool> {
        let mut state = self.state.borrow_mut();
        let held_tools = state.held_tools.get_mut(session_id)?;
        let index = held_tools.iter().position(wanted)?;
        let held = held_tools.remove(index);
        if held_tools.is_empty() {
            state.held_tools.remove(session_id);
        }
        Some(held)
    }

    fn forget_tool_waits(&self, session_id: &str) {
        let held_tools = {
            let mut state = self.state.borrow_mut();
            state.tool_markers.remove(session_id);
            state.held_tools.remove(session_id)
        };
        for held in held_tools.into_iter().flatten() {
            self.timers.clear(held.timer);
        }
    }
}

/// A new prompt, a failed turn, an interrupt that names no tool, or an idle that is no permission request.
fn ends_or_starts_a_turn(event: &SessionEvent) -> bool {
    match event.r#type.known() {
        Some(EventType::Prompt | EventType::TurnFailed) => true,
        Some(EventType::Interrupted) => named_tool(event).is_none(),
        Some(EventType::Idle) => event.detail.as_deref() != Some(IdleReason::Permission.as_str()),
        _ => false,
    }
}
