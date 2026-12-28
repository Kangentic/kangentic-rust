//! What each event of an agent changes in its session's state (`event-handlers.ts`).

use indexmap::IndexSet;

use kangentic_shared_domain::activity_engine::NO_ACTIVITY_HOLD_FLAG;
use kangentic_shared_domain::agent::is_shell_id;
use kangentic_shared_types::{EventType, IdleReason, SessionEvent};

use super::state::{PendingTool, SessionState, SubagentLifecycle, count};

const MAX_PENDING_EXEMPT_SHELL_TOOL_IDS: usize = 16;
const MAX_TRACKED_SUBAGENTS: usize = 64;
const MAX_STARTED_SUBAGENTS: usize = 1024;

/// `LOG_ONLY_EVENTS`: they are no sign that the agent works.
pub(super) const fn is_log_only(kind: EventType) -> bool {
    matches!(
        kind,
        EventType::SessionStart
            | EventType::SessionEnd
            | EventType::Notification
            | EventType::IdleHint
            | EventType::TeammateIdle
            | EventType::TaskCompleted
            | EventType::ConfigChange
            | EventType::WorktreeRemove
            | EventType::ModelStart
            | EventType::ModelEnd
            | EventType::ToolSelectionStart
            | EventType::PlanApprovalSent
            | EventType::PlanAutoApproved
            | EventType::ToolApprovalSent
            | EventType::SubagentStop
            | EventType::BackgroundShellEnd
    )
}

/// `TURN_INITIATING_EVENTS`: the agent began to do something.
#[must_use]
pub const fn is_turn_initiating_event(kind: EventType) -> bool {
    matches!(
        kind,
        EventType::ToolStart
            | EventType::Prompt
            | EventType::SubagentStart
            | EventType::Compact
            | EventType::WorktreeCreate
            | EventType::BackgroundShellStart
    )
}

/// `TURN_ENDING_EVENTS`
pub(super) const fn ends_turn(kind: EventType) -> bool {
    matches!(
        kind,
        EventType::Idle | EventType::Interrupted | EventType::TurnFailed
    )
}

/// The agent waits for a permission.
pub(super) fn asks_permission(event: &SessionEvent) -> bool {
    event.r#type == EventType::Idle && has_reason(event, IdleReason::Permission)
}

pub(super) fn has_reason(event: &SessionEvent, reason: IdleReason) -> bool {
    event.detail.as_deref() == Some(reason.as_str())
}

/// A text, when there is one. The original reads an empty text as none.
fn set_text(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.is_empty())
}

fn declares_no_hold(event: &SessionEvent) -> bool {
    let detail = event.detail.as_ref();
    detail.is_some_and(|detail| detail.contains(NO_ACTIVITY_HOLD_FLAG))
}

/// Remembers a value, and forgets the oldest when there are too many. One that is known keeps its place.
fn remember(memo: &mut IndexSet<String>, value: &str) {
    if memo.contains(value) {
        return;
    }
    if memo.len() >= MAX_PENDING_EXEMPT_SHELL_TOOL_IDS {
        memo.shift_remove_index(0);
    }
    memo.insert(value.to_owned());
}

impl SessionState {
    /// `rememberPendingServiceShellId`
    pub(super) fn remember_service_shell(&mut self, shell_id: &str) {
        remember(&mut self.pending_service_shells, shell_id);
    }

    /// Moves the subagent to the end. A stopped one makes room first, and the oldest when all are live.
    fn record_subagent(&mut self, subagent_id: &str, lifecycle: SubagentLifecycle) {
        let known = &mut self.subagent_lifecycles;
        known.shift_remove(subagent_id);
        if known.len() >= MAX_TRACKED_SUBAGENTS {
            let stopped = known
                .values()
                .position(|lifecycle| *lifecycle == SubagentLifecycle::Stopped);
            known.shift_remove_index(stopped.unwrap_or(0));
        }
        known.insert(subagent_id.to_owned(), lifecycle);
    }

    fn remember_started_subagent(&mut self, subagent_id: &str) {
        let started = &mut self.started_subagents;
        started.shift_remove(subagent_id);
        if started.len() >= MAX_STARTED_SUBAGENTS {
            started.shift_remove_index(0);
        }
        started.insert(subagent_id.to_owned());
    }

    /// `isInternalAgentToolEvent`: a tool of an agent that was never reported to start, while every running
    /// subagent is known by its id. The CLI runs such agents for itself.
    pub(super) fn is_internal_agent_event(&self, event: &SessionEvent) -> bool {
        let is_tool_event = matches!(
            event.r#type.known(),
            Some(
                EventType::ToolStart
                    | EventType::ToolEnd
                    | EventType::Interrupted
                    | EventType::BackgroundShellStart
                    | EventType::BackgroundShellEnd
            )
        );
        let Some(subagent_id) = set_text(event.subagent_id.as_ref()).filter(|_| is_tool_event)
        else {
            return false;
        };
        if self.started_subagents.contains(subagent_id) {
            return false;
        }
        let live = self
            .subagent_lifecycles
            .values()
            .filter(|lifecycle| **lifecycle == SubagentLifecycle::Live)
            .count();
        usize::try_from(self.subagent_depth).unwrap_or(usize::MAX) <= live
    }

    /// `updateCounters`
    pub(super) fn update_counters(&mut self, event: &SessionEvent) {
        match event.r#type.known() {
            Some(EventType::ToolStart) => self.start_tool(event),
            Some(EventType::ToolEnd | EventType::Interrupted) => self.end_tool(event),
            Some(EventType::Idle) if !asks_permission(event) => self.drop_pending_tools(),
            Some(EventType::SubagentStart) => self.start_subagent(event),
            Some(EventType::SubagentStop) => self.stop_subagent(event),
            Some(EventType::BackgroundShellStart) => self.start_shell(event),
            Some(EventType::BackgroundShellEnd) => self.end_shell(event),
            _ => {}
        }
    }

    fn start_tool(&mut self, event: &SessionEvent) {
        self.pending_tool_count += 1;
        if let Some(tool) = set_text(event.tool.as_ref()) {
            self.pending_tools.push(PendingTool {
                id: event.tool_id.clone(),
                name: tool.clone(),
                launches_subagent: event.launches_subagent == Some(true),
            });
            self.current_tool = Some(tool.clone());
        }
        if let Some(tool_id) = event.tool_id.as_ref().filter(|_| declares_no_hold(event)) {
            remember(&mut self.exempt_shell_tool_ids, tool_id);
        }
    }

    fn end_tool(&mut self, event: &SessionEvent) {
        if let Some(tool_id) = &event.tool_id {
            self.exempt_shell_tool_ids.shift_remove(tool_id);
        }
        self.pending_tool_count = self.pending_tool_count.saturating_sub(1);
        let tool_id = set_text(event.tool_id.as_ref());
        let tool = set_text(event.tool.as_ref());
        let by_id = tool_id.and_then(|_| self.pending_tool_index(event.tool_id.as_deref()));
        let by_name = || {
            let tool = tool?;
            self.pending_tools
                .iter()
                .rposition(|pending| pending.name == *tool)
        };
        match by_id.or_else(by_name) {
            Some(index) => {
                self.pending_tools.remove(index);
            }
            None if tool_id.is_none() && tool.is_none() => {
                self.pending_tools.pop();
            }
            None => {}
        }
        self.settle_pending_tools();
    }

    fn pending_tool_index(&self, tool_id: Option<&str>) -> Option<usize> {
        let mut pending = self.pending_tools.iter();
        pending.position(|pending| pending.id.as_deref() == tool_id)
    }

    /// Forgets one tool call that did not end the usual way.
    pub(super) fn drop_pending_tool(&mut self, tool_id: &str) {
        if let Some(index) = self.pending_tool_index(Some(tool_id)) {
            self.pending_tools.remove(index);
            self.pending_tool_count = self.pending_tool_count.saturating_sub(1);
            self.settle_pending_tools();
        }
    }

    fn start_subagent(&mut self, event: &SessionEvent) {
        let subagent_id = set_text(event.subagent_id.as_ref());
        let known = subagent_id.and_then(|id| self.subagent_lifecycles.get(id));
        if known == Some(&SubagentLifecycle::Live) {
            count(&mut self.compensation.duplicate_subagent_start);
        } else {
            self.subagent_depth += 1;
        }
        if let Some(subagent_id) = subagent_id {
            self.record_subagent(subagent_id, SubagentLifecycle::Live);
            self.remember_started_subagent(subagent_id);
        }
    }

    fn stop_subagent(&mut self, event: &SessionEvent) {
        if event.detail.as_deref() == Some("") {
            count(&mut self.compensation.ignored_inner_subagent_stop);
            return;
        }
        let subagent_id = set_text(event.subagent_id.as_ref());
        let known = subagent_id.and_then(|id| self.subagent_lifecycles.get(id));
        if known == Some(&SubagentLifecycle::Stopped) {
            count(&mut self.compensation.duplicate_subagent_stop);
            return;
        }
        self.subagent_depth = self.subagent_depth.saturating_sub(1);
        if let Some(subagent_id) = subagent_id {
            self.record_subagent(subagent_id, SubagentLifecycle::Stopped);
        }
    }

    fn start_shell(&mut self, event: &SessionEvent) {
        // Its tool call is over, though no end of it is reported.
        if let Some(tool_id) = set_text(event.tool_id.as_ref()) {
            self.drop_pending_tool(tool_id);
        }
        let Some(shell_id) = event.detail.as_ref().filter(|detail| is_shell_id(detail)) else {
            self.anonymous_shell_count += 1;
            if let Some(tool_id) = event.tool_id.as_ref().filter(|_| declares_no_hold(event)) {
                remember(&mut self.exempt_shell_tool_ids, tool_id);
            }
            return;
        };
        if self.shells.contains(shell_id) || self.exempt_shells.contains(shell_id) {
            return;
        }
        let tool_id = event.tool_id.as_ref();
        let flagged_at_launch = event.no_activity_hold == Some(true)
            || tool_id.is_some_and(|tool_id| self.exempt_shell_tool_ids.contains(tool_id));
        let is_exempt = flagged_at_launch || self.pending_service_shells.contains(shell_id);
        // It may have been counted before its id was known.
        self.anonymous_shell_count = self.anonymous_shell_count.saturating_sub(1);
        if is_exempt {
            if let Some(tool_id) = tool_id {
                self.exempt_shell_tool_ids.shift_remove(tool_id);
            }
            self.pending_service_shells.shift_remove(shell_id);
            self.exempt_shells.insert(shell_id.clone());
        } else {
            self.shells.insert(shell_id.clone());
        }
    }

    fn end_shell(&mut self, event: &SessionEvent) {
        if !self.remove_shell(event.detail.as_deref()) {
            count(&mut self.compensation.unmatched_bg_shell_end);
        }
    }

    /// Forgets a background shell, or one of those without an id. Gives back whether there was one.
    pub(super) fn remove_shell(&mut self, shell_id: Option<&str>) -> bool {
        match shell_id {
            Some(shell_id) => {
                self.shells.shift_remove(shell_id) || self.exempt_shells.shift_remove(shell_id)
            }
            None if self.anonymous_shell_count > 0 => {
                self.anonymous_shell_count -= 1;
                true
            }
            None => false,
        }
    }

    /// `updatePermissionFlag`
    pub(super) fn update_permission(&mut self, event: &SessionEvent) {
        if asks_permission(event) {
            self.await_permission(event);
            return;
        }
        let kind = event.r#type.known();
        let awaited = self.permission_awaited_tool_id.as_ref();
        let tool_id = event.tool_id.as_ref();
        if let Some(tool_id) = tool_id
            && kind == Some(EventType::ToolEnd)
            && awaited != Some(tool_id)
            && self.permission_sibling_tool_ids.shift_remove(tool_id)
        {
            return;
        }
        let is_tool_event = matches!(kind, Some(EventType::ToolStart | EventType::ToolEnd));
        let awaited_tool_resolved = is_tool_event && tool_id.is_some() && tool_id == awaited;
        let awaited_launches_subagent = || {
            awaited.is_some()
                && self
                    .pending_tools
                    .iter()
                    .any(|pending| pending.id.as_ref() == awaited && pending.launches_subagent)
        };
        let unattributed_main_agent_tool =
            is_tool_event && self.subagent_depth == 0 && (tool_id.is_none() || awaited.is_none());
        let clears = awaited_tool_resolved
            || unattributed_main_agent_tool
            || match kind {
                Some(
                    EventType::Prompt
                    | EventType::Interrupted
                    | EventType::TurnFailed
                    | EventType::Idle,
                ) => true,
                Some(EventType::SubagentStart) => awaited_launches_subagent(),
                _ => false,
            };
        if clears {
            self.clear_permission_wait();
        }
    }

    fn await_permission(&mut self, event: &SessionEvent) {
        // The newest call of the tool that asks, or else the newest call.
        let named = set_text(event.tool.as_ref()).and_then(|tool| {
            let mut pending = self.pending_tools.iter();
            pending.rposition(|pending| pending.name == *tool)
        });
        let awaited = named.or_else(|| self.pending_tools.len().checked_sub(1));
        self.permission_pending = true;
        self.permission_awaited_tool_id = awaited
            .and_then(|index| self.pending_tools.get(index))
            .and_then(|pending| pending.id.clone());
        self.permission_sibling_tool_ids = self
            .pending_tools
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != awaited)
            .filter_map(|(_, pending)| pending.id.clone())
            .collect();
        self.permission_wait_kind.clone_from(&event.wait_kind);
    }
}
