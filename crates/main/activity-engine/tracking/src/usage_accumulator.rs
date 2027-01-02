//! Each session's tokens, cost and tool calls, added up from what its agent reports.
//!
//! Every report's usage windows are stamped by a [`RateLimitLedger`] before they are kept. When a report
//! opens a new generation of a window, every other session that is behind it gets the new number too,
//! because none of them has reported since the reset.

use std::collections::HashMap;

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::compare_text;
use kangentic_shared_types::{
    EventType, Number, PerToolStat, RateLimitWindow, SessionEvent, SessionUsage,
    SessionUsageContextWindow, SessionUsageCost, SessionUsageModel, SessionUsagePatch,
};
use serde::{Deserialize, Serialize};

use crate::events::{is_permission_idle, named_tool};
use crate::rate_limit_ledger::{RateLimitLedger, is_same_rate_limit_window, window_key};

/// How many started calls with an id are kept for one session. Only calls that never end reach this.
const MAX_PENDING_BY_ID: usize = 512;

const UNNAMED_TOOL: &str = "unknown";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PendingCall {
    started: Number,
    tool: String,
    /// It asked the user for something, so its time is not the tool's own.
    waited: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ToolTotals {
    call_count: Number,
    interrupted_count: Number,
    /// Of the calls that did not wait for the user.
    total_duration_ms: Number,
    waited_count: Number,
    cost_usd: Option<Number>,
    input_tokens: Option<Number>,
    output_tokens: Option<Number>,
    /// Started calls that came without an id, oldest first.
    pending: Vec<PendingCall>,
}

fn add(sum: &mut Option<Number>, value: Option<Number>) {
    if let Some(value) = value {
        *sum = Some(sum.unwrap_or(Number::ZERO) + value);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SessionTools {
    by_tool: IndexMap<String, ToolTotals>,
    /// Started calls by their id. One whose end never comes pairs with nothing.
    pending_by_id: IndexMap<String, PendingCall>,
    /// When the last turn ended. A question belongs to a call that started since.
    #[serde(
        default = "before_any_turn",
        skip_serializing_if = "is_before_any_turn"
    )]
    turn_start: Number,
}

const fn before_any_turn() -> Number {
    Number::new(f64::NEG_INFINITY)
}

/// JSON has no infinity.
fn is_before_any_turn(turn_start: &Number) -> bool {
    *turn_start == before_any_turn()
}

impl Default for SessionTools {
    fn default() -> Self {
        Self {
            by_tool: IndexMap::new(),
            pending_by_id: IndexMap::new(),
            turn_start: before_any_turn(),
        }
    }
}

impl SessionTools {
    fn totals(&mut self, tool: &str) -> &mut ToolTotals {
        self.by_tool.entry(tool.to_owned()).or_default()
    }

    /// The agent asks the user for something on behalf of the newest call of this turn, or the newest one of
    /// `tool` when there is one.
    fn mark_waiting_call(&mut self, tool: Option<&str>) {
        let turn_start = self.turn_start;
        let started_this_turn = |call: &PendingCall| call.started >= turn_start;
        if let Some(tool) = tool
            && let Some(call) = self
                .newest_pending(|call| call.tool == tool)
                .filter(|call| started_this_turn(call))
        {
            call.waited = true;
            return;
        }
        if let Some(call) = self
            .newest_pending(|_| true)
            .filter(|call| started_this_turn(call))
        {
            call.waited = true;
        }
    }

    /// The last call with an id, or a last call without one that began later.
    fn newest_pending(
        &mut self,
        matches: impl Fn(&PendingCall) -> bool,
    ) -> Option<&mut PendingCall> {
        let mut newest = self
            .pending_by_id
            .values_mut()
            .rev()
            .find(|call| matches(call));
        for totals in self.by_tool.values_mut() {
            let last = totals.pending.last_mut().filter(|call| matches(call));
            if let Some(last) = last
                && newest
                    .as_ref()
                    .is_none_or(|call| last.started > call.started)
            {
                newest = Some(last);
            }
        }
        newest
    }

    fn start(&mut self, event: &SessionEvent) {
        let tool = event.tool.as_deref().unwrap_or(UNNAMED_TOOL);
        let call = PendingCall {
            started: event.ts,
            tool: tool.to_owned(),
            waited: false,
        };
        match call_id(event) {
            Some(id) => {
                self.pending_by_id.insert(id.to_owned(), call);
                if self.pending_by_id.len() > MAX_PENDING_BY_ID {
                    self.pending_by_id.shift_remove_index(0);
                }
            }
            None => self.totals(tool).pending.push(call),
        }
    }

    /// An end with an id takes only its own start. One without takes the oldest start of its tool that had
    /// none either.
    fn end(&mut self, event: &SessionEvent, interrupted: bool) {
        let id = call_id(event);
        let by_id = id.and_then(|id| self.pending_by_id.shift_remove(id));
        let started_as = by_id.as_ref().map(|call| call.tool.clone());
        let tool = event.tool.clone().or(started_as);
        let totals = self.totals(tool.as_deref().unwrap_or(UNNAMED_TOOL));
        let call = if id.is_none() && !totals.pending.is_empty() {
            Some(totals.pending.remove(0))
        } else {
            by_id
        };
        let one = Number::new(1.0);
        match call {
            Some(call) if call.waited => totals.waited_count += one,
            Some(call) => {
                totals.total_duration_ms += Number::new((event.ts - call.started).get().max(0.0));
            }
            None => {}
        }
        if interrupted {
            totals.interrupted_count += one;
        } else {
            totals.call_count += one;
        }
        add(&mut totals.cost_usd, event.cost_usd);
        add(&mut totals.input_tokens, event.input_tokens);
        add(&mut totals.output_tokens, event.output_tokens);
    }
}

fn call_id(event: &SessionEvent) -> Option<&str> {
    event.tool_id.as_deref().filter(|id| !id.is_empty())
}

const fn empty_usage() -> SessionUsage {
    let zero = Number::ZERO;
    SessionUsage {
        context_window: SessionUsageContextWindow {
            used_percentage: zero,
            used_tokens: zero,
            cache_tokens: zero,
            total_input_tokens: zero,
            total_output_tokens: zero,
            context_window_size: zero,
        },
        cost: SessionUsageCost {
            total_cost_usd: zero,
            total_duration_ms: zero,
        },
        model: SessionUsageModel {
            id: String::new(),
            display_name: String::new(),
            effort: None,
            reported_by_agent: None,
        },
        session_id: None,
        transcript_path: None,
        rate_limits: None,
        tool_call_count: None,
        first_capture_session_id: None,
    }
}

/// Puts what `patch` has over `usage`, except its usage windows.
fn merge(usage: &mut SessionUsage, patch: SessionUsagePatch) {
    let window = &mut usage.context_window;
    if let Some(patch) = patch.context_window {
        for (value, patched) in [
            (&mut window.used_percentage, patch.used_percentage),
            (&mut window.used_tokens, patch.used_tokens),
            (&mut window.cache_tokens, patch.cache_tokens),
            (&mut window.total_input_tokens, patch.total_input_tokens),
            (&mut window.total_output_tokens, patch.total_output_tokens),
            (&mut window.context_window_size, patch.context_window_size),
        ] {
            *value = patched.unwrap_or(*value);
        }
    }
    if let Some(cost) = patch.cost {
        usage.cost = cost;
    }
    if let Some(model) = patch.model {
        merge_model(&mut usage.model, model);
    }
    if patch.session_id.is_some() {
        usage.session_id = patch.session_id;
    }
    if patch.transcript_path.is_some() {
        usage.transcript_path = patch.transcript_path;
    }
    if patch.tool_call_count.is_some() {
        usage.tool_call_count = patch.tool_call_count;
    }
    if patch.first_capture_session_id.is_some() {
        usage.first_capture_session_id = patch.first_capture_session_id;
    }
}

/// The model a start command names does not replace one the agent reported itself.
fn merge_model(model: &mut SessionUsageModel, patch: SessionUsageModel) {
    if model.reported_by_agent == Some(true) && patch.reported_by_agent != Some(true) {
        return;
    }
    model.id = patch.id;
    model.display_name = patch.display_name;
    if patch.effort.is_some() {
        model.effort = patch.effort;
    }
    if patch.reported_by_agent.is_some() {
        model.reported_by_agent = patch.reported_by_agent;
    }
}

fn percentage(used_tokens: Number, context_window_size: Number) -> Number {
    used_tokens / context_window_size * Number::new(100.0)
}

/// The id without a tag such as `[1m]` at its end, in lower case. Both forms of a model have one window on
/// one account.
fn base_model_id(model_id: &str) -> String {
    let id = model_id.to_lowercase();
    let without_tag = || {
        let body = id.strip_suffix(']')?;
        let after_last_tag = body.rfind(']').map_or(0, |index| index + 1);
        let start = after_last_tag + body[after_last_tag..].find('[')?;
        (start + 1 < body.len()).then(|| body[..start].to_owned())
    };
    without_tag().unwrap_or(id)
}

/// The report's windows over the last ones. A window the report leaves out stays, in its old place.
fn keep_unreported_windows(
    reported: Option<Vec<RateLimitWindow>>,
    previous: Option<Vec<RateLimitWindow>>,
) -> Option<Vec<RateLimitWindow>> {
    let Some(previous) = previous.filter(|windows| !windows.is_empty()) else {
        return reported;
    };
    let Some(reported) = reported.filter(|windows| !windows.is_empty()) else {
        return Some(previous);
    };
    let mut by_id: IndexMap<String, RateLimitWindow> = reported
        .into_iter()
        .map(|window| (window.id.clone(), window))
        .collect();
    let mut windows: Vec<RateLimitWindow> = previous
        .into_iter()
        .map(|window| by_id.shift_remove(&window.id).unwrap_or(window))
        .collect();
    windows.extend(by_id.into_values());
    Some(windows)
}

/// What one session has added up to, for the app that goes on with it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct CarriedUsage {
    usage: Option<SessionUsage>,
    tools: Option<SessionTools>,
    compactions: Option<Number>,
    first_effort: Option<String>,
}

/// One accumulator for all sessions.
#[derive(Debug, Default)]
pub struct UsageAccumulator {
    usage: IndexMap<String, SessionUsage>,
    tools: HashMap<String, SessionTools>,
    compactions: HashMap<String, Number>,
    /// The size of each model's context window, as an agent reported it.
    known_windows: HashMap<String, Number>,
    /// The first effort each session's agent reported. A later one can be the user's own change.
    first_efforts: HashMap<String, String>,
    rate_limits: RateLimitLedger,
    caught_up: IndexSet<String>,
}

impl UsageAccumulator {
    #[must_use]
    pub fn session_usage(&self, session_id: &str) -> Option<&SessionUsage> {
        self.usage.get(session_id)
    }

    /// All sessions' usage, in the order the sessions first reported.
    #[must_use]
    pub const fn usage_cache(&self) -> &IndexMap<String, SessionUsage> {
        &self.usage
    }

    /// Remembers the size of a model's context window. Every session of that model that has tokens and no
    /// window gets it at once. Gives those sessions back, because they did not report themselves.
    pub fn record_known_window(
        &mut self,
        model_id: Option<&str>,
        context_window_size: Number,
    ) -> Vec<String> {
        let Some(model_id) = model_id.filter(|id| !id.is_empty()) else {
            return Vec::new();
        };
        if context_window_size <= 0.0 {
            return Vec::new();
        }
        let base = base_model_id(model_id);
        self.known_windows.insert(base.clone(), context_window_size);
        let mut refilled = Vec::new();
        for (session_id, usage) in &mut self.usage {
            let window = &mut usage.context_window;
            if window.context_window_size <= 0.0
                && window.used_tokens > 0.0
                && window.used_tokens <= context_window_size
                && !usage.model.id.is_empty()
                && base_model_id(&usage.model.id) == base
            {
                window.context_window_size = context_window_size;
                window.used_percentage = percentage(window.used_tokens, context_window_size);
                refilled.push(session_id.clone());
            }
        }
        refilled
    }

    #[must_use]
    pub fn known_window(&self, model_id: Option<&str>) -> Option<Number> {
        let model_id = model_id.filter(|id| !id.is_empty())?;
        self.known_windows.get(&base_model_id(model_id)).copied()
    }

    /// [`Self::record_known_window`] for each model and its window. A session is given back once for each
    /// that filled it.
    pub fn hydrate_known_windows<'model>(
        &mut self,
        entries: impl IntoIterator<Item = (&'model str, Number)>,
    ) -> Vec<String> {
        entries
            .into_iter()
            .flat_map(|(model_id, size)| self.record_known_window(Some(model_id), size))
            .collect()
    }

    /// Merges a part of a report into the session's usage, for an agent whose log gives it in parts.
    pub fn set_session_usage(
        &mut self,
        session_id: &str,
        mut patch: SessionUsagePatch,
    ) -> &SessionUsage {
        let reported = patch.rate_limits.take();
        let mut next = self
            .usage
            .get(session_id)
            .cloned()
            .unwrap_or(const { empty_usage() });
        merge(&mut next, patch);
        if let Some(reported) = reported {
            next.rate_limits =
                Some(self.stamp_rate_limits(session_id, reported, next.rate_limits.as_deref()));
        }
        let window = &mut next.context_window;
        if window.context_window_size <= 0.0
            && window.used_tokens > 0.0
            && let Some(known) = self.known_window(Some(&next.model.id))
        {
            window.context_window_size = known;
        }
        if window.context_window_size > 0.0 {
            if window.used_tokens > window.context_window_size {
                // No session holds more than its window, so the window is wrong. 0 says it is not known.
                window.context_window_size = Number::ZERO;
                window.used_percentage = Number::ZERO;
            } else if window.used_tokens > 0.0 {
                window.used_percentage = percentage(window.used_tokens, window.context_window_size);
            }
        }
        self.keep(session_id, next)
    }

    /// Takes a whole report in place of the session's usage. A usage window it leaves out stays.
    pub fn replace_session_usage(
        &mut self,
        session_id: &str,
        mut usage: SessionUsage,
    ) -> &SessionUsage {
        let window = &mut usage.context_window;
        if window.context_window_size <= 0.0
            && window.used_tokens > 0.0
            && let Some(known) = self.known_window(Some(&usage.model.id))
        {
            window.context_window_size = known;
            window.used_percentage = percentage(window.used_tokens, known);
        }
        let previous = self
            .usage
            .get_mut(session_id)
            .and_then(|usage| usage.rate_limits.take());
        if let Some(reported) = usage.rate_limits.take() {
            usage.rate_limits =
                Some(self.stamp_rate_limits(session_id, reported, previous.as_deref()));
        }
        usage.rate_limits = keep_unreported_windows(usage.rate_limits, previous);
        self.keep(session_id, usage)
    }

    fn keep(&mut self, session_id: &str, usage: SessionUsage) -> &SessionUsage {
        if let Some(effort) = usage
            .model
            .effort
            .as_ref()
            .filter(|effort| !effort.is_empty())
            && !self.first_efforts.contains_key(session_id)
        {
            self.first_efforts
                .insert(session_id.to_owned(), effort.clone());
        }
        let entry = self.usage.entry(session_id.to_owned()).insert_entry(usage);
        entry.into_mut()
    }

    /// Writes how many tool calls the session made into its usage, when it has one.
    pub fn stamp_tool_call_count(
        &mut self,
        session_id: &str,
        count: Number,
    ) -> Option<&SessionUsage> {
        let usage = self.usage.get_mut(session_id)?;
        usage.tool_call_count = Some(count);
        Some(usage)
    }

    /// The sessions whose usage windows another session's reset changed since the last call.
    pub fn take_sessions_caught_up_to_reset(&mut self) -> Vec<String> {
        std::mem::take(&mut self.caught_up).into_iter().collect()
    }

    /// A report that only repeats what the session said before a reset does not bring the old number back.
    fn stamp_rate_limits(
        &mut self,
        session_id: &str,
        windows: Vec<RateLimitWindow>,
        previous: Option<&[RateLimitWindow]>,
    ) -> Vec<RateLimitWindow> {
        let generations_before: Vec<(String, Number)> = windows
            .iter()
            .map(|window| {
                let generation = self.rate_limits.current_generation(&window_key(window));
                (window.id.clone(), generation)
            })
            .collect();
        let newest = |stamped: RateLimitWindow| {
            let kept = previous
                .into_iter()
                .flatten()
                .find(|window| window.id == stamped.id)
                .filter(|kept| kept.generation_or_zero() > stamped.generation_or_zero());
            kept.cloned().unwrap_or(stamped)
        };
        let stamped: Vec<RateLimitWindow> = self
            .rate_limits
            .stamp(session_id, windows)
            .into_iter()
            .map(newest)
            .collect();
        for window in &stamped {
            let before = generations_before.iter().rfind(|(id, _)| *id == window.id);
            if window.generation_or_zero()
                > before.map_or(Number::ZERO, |(_, generation)| *generation)
            {
                self.bring_others_up_to_reset(session_id, window);
            }
        }
        stamped
    }

    fn bring_others_up_to_reset(&mut self, resetting_session_id: &str, reset: &RateLimitWindow) {
        let generation = reset.generation_or_zero();
        let key = window_key(reset);
        for (session_id, usage) in &mut self.usage {
            if session_id == resetting_session_id {
                continue;
            }
            for window in usage.rate_limits.iter_mut().flatten() {
                if window_key(window) == key
                    && window.generation_or_zero() < generation
                    && is_same_rate_limit_window(window.resets_at, reset.resets_at)
                {
                    window.used_percentage = reset.used_percentage;
                    window.generation = Some(generation);
                    self.caught_up.insert(session_id.clone());
                }
            }
        }
    }

    #[must_use]
    pub fn first_reported_effort(&self, session_id: &str) -> Option<&str> {
        self.first_efforts.get(session_id).map(String::as_str)
    }

    /// Counts a tool call, and times it from its start to its end.
    pub fn record_tool_event(&mut self, session_id: &str, event: &SessionEvent) {
        match event.r#type.known() {
            Some(EventType::Idle) => {
                let Some(tools) = self.tools.get_mut(session_id) else {
                    return;
                };
                if is_permission_idle(event) {
                    tools.mark_waiting_call(named_tool(event));
                    return;
                }
                // Calls with an id stay: a subagent's go on after the turn.
                for totals in tools.by_tool.values_mut() {
                    totals.pending.clear();
                }
                tools.turn_start = event.ts;
            }
            Some(EventType::BackgroundShellStart) => {
                // The call went to the background, and its end never comes.
                if let (Some(id), Some(tools)) = (call_id(event), self.tools.get_mut(session_id)) {
                    tools.pending_by_id.shift_remove(id);
                }
            }
            Some(EventType::ToolStart) => self.tools_of(session_id).start(event),
            Some(EventType::ToolEnd) => self.tools_of(session_id).end(event, false),
            Some(EventType::Interrupted) => self.tools_of(session_id).end(event, true),
            _ => {}
        }
    }

    fn tools_of(&mut self, session_id: &str) -> &mut SessionTools {
        self.tools.entry(session_id.to_owned()).or_default()
    }

    pub(crate) fn carried(&self, session_id: &str) -> CarriedUsage {
        CarriedUsage {
            // Each app counts the resets of the windows for itself, so the old number would pass for a newer one. The
            // agent's next report brings them.
            usage: self.usage.get(session_id).map(|usage| SessionUsage {
                rate_limits: None,
                ..usage.clone()
            }),
            tools: self.tools.get(session_id).cloned(),
            compactions: self.compactions.get(session_id).copied(),
            first_effort: self.first_efforts.get(session_id).cloned(),
        }
    }

    pub(crate) fn take_over(&mut self, session_id: &str, carried: CarriedUsage) {
        let id = || session_id.to_owned();
        self.usage.extend(carried.usage.map(|usage| (id(), usage)));
        self.tools.extend(carried.tools.map(|tools| (id(), tools)));
        self.compactions
            .extend(carried.compactions.map(|count| (id(), count)));
        self.first_efforts
            .extend(carried.first_effort.map(|effort| (id(), effort)));
    }

    /// Adds what the run counted before this app took it over.
    pub fn restore_run_totals(
        &mut self,
        session_id: &str,
        tool_breakdown: &[PerToolStat],
        compaction_count: Number,
    ) {
        let tools = self.tools_of(session_id);
        for row in tool_breakdown {
            let totals = tools.totals(&row.tool_name);
            totals.call_count += row.call_count;
            totals.interrupted_count += row.interrupted_count;
            totals.total_duration_ms += row.total_duration_ms;
            totals.waited_count += row.waited_count.unwrap_or(Number::ZERO);
            add(&mut totals.cost_usd, row.cost_usd);
            add(&mut totals.input_tokens, row.input_tokens);
            add(&mut totals.output_tokens, row.output_tokens);
        }
        if compaction_count > 0.0 {
            *self.compactions.entry(session_id.to_owned()).or_default() += compaction_count;
        }
    }

    /// How many calls ended, in the whole run.
    #[must_use]
    pub fn tool_call_count(&self, session_id: &str) -> Number {
        let tools = self.tools.get(session_id);
        tools
            .into_iter()
            .flat_map(|tools| tools.by_tool.values())
            .map(|totals| totals.call_count)
            .sum()
    }

    /// One row for each tool, most calls first and then by name.
    #[must_use]
    pub fn tool_breakdown(&self, session_id: &str) -> Vec<PerToolStat> {
        let Some(tools) = self.tools.get(session_id) else {
            return Vec::new();
        };
        let mut rows: Vec<PerToolStat> = tools
            .by_tool
            .iter()
            .filter(|(_, totals)| totals.call_count != 0.0 || totals.interrupted_count != 0.0)
            .map(|(tool, totals)| PerToolStat {
                tool_name: tool.clone(),
                call_count: totals.call_count,
                total_duration_ms: totals.total_duration_ms,
                interrupted_count: totals.interrupted_count,
                waited_count: (totals.waited_count > 0.0).then_some(totals.waited_count),
                cost_usd: totals.cost_usd,
                input_tokens: totals.input_tokens,
                output_tokens: totals.output_tokens,
                result_tokens: None,
            })
            .collect();
        sort_by_calls(&mut rows);
        rows
    }

    pub fn record_compaction(&mut self, session_id: &str) {
        *self.compactions.entry(session_id.to_owned()).or_default() += Number::new(1.0);
    }

    #[must_use]
    pub fn compaction_count(&self, session_id: &str) -> Number {
        self.compactions
            .get(session_id)
            .copied()
            .unwrap_or_default()
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.usage.shift_remove(session_id);
        self.tools.remove(session_id);
        self.compactions.remove(session_id);
        self.first_efforts.remove(session_id);
        self.rate_limits.remove_session(session_id);
        self.caught_up.shift_remove(session_id);
    }
}

/// Most calls first, then by name.
pub fn sort_by_calls(rows: &mut [PerToolStat]) {
    rows.sort_by(|left, right| {
        right
            .call_count
            .get()
            .total_cmp(&left.call_count.get())
            .then_with(|| compare_text(&left.tool_name, &right.tool_name))
    });
}
