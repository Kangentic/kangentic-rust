//! The bar under a terminal: what its agent runs on, and what it has used.
//!
//! A pill that does not fit folds away: it stays in the page unseen, and a copy of it goes into the list of
//! [`ContextBarOverflow`]. What a pill and its copy share is a function here.

pub mod by_tool_table;
pub mod context_bar_fold;
pub mod context_bar_overflow;
pub mod context_bar_pill;
pub mod context_bar_popover;
pub mod elapsed_time;
pub mod model_effort_picker;
pub mod pill_provenance;
pub mod pre_spawn_context_bar;
pub mod profile_picker;
pub mod queued_context_bar;
pub mod rate_limit_meter;
pub mod tool_breakdown_popover;
pub mod use_context_bar_fold;

use std::collections::BTreeSet;

use crate::shell_display_name::shell_display_name;
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js::round;
use kangentic_shared_domain::sessions::{is_context_occupancy_known, is_context_window_known};
use kangentic_shared_types::{
    AppConfigContextBar, Number, RateLimitWindow, SessionInjectSettingsInput, SessionStatus,
    SessionUsage,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::tooltip::TooltipHeader;
use kangentic_ui_common::page::{ElementRef, use_element_ref};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::{
    ARROW_DOWN, ARROW_UP, CHEVRON_DOWN, HOURGLASS, LOADER_CIRCLE, TIMER, WRENCH,
};
use kangentic_ui_kit::{INERT, Icon};
use kangentic_ui_stores::accounts::account_name_for;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, use_shown};
use kangentic_ui_utils_board::format::agent_display_name::agent_display_name;
use kangentic_ui_utils_board::format::format_session::{format_cost, format_duration};
use kangentic_ui_utils_board::format::format_tokens::{
    context_window_display_percent, format_token_count,
};
use kangentic_ui_utils_text::look::progress_color::progress_color;
use kangentic_ui_utils_text::rate_limit_window::{
    live_rate_limit_windows, rate_limit_window_label, rate_limit_windows_for_account,
    rate_limit_windows_for_agent, rate_limit_windows_shortest_first, session_rate_limit_agent,
};

use crate::context_bar::context_bar_fold::ContextBarFoldId;
use crate::context_bar::context_bar_overflow::{ContextBarOverflow, ContextBarOverflowItem};
use crate::context_bar::context_bar_pill::{PILL, pill_for_provenance};
use crate::context_bar::elapsed_time::ElapsedTime;
use crate::context_bar::model_effort_picker::{
    ModelEffortPicker, ModelEffortTarget, PickerMode, RuntimePatch,
};
use crate::context_bar::profile_picker::ProfilePicker;
use crate::context_bar::rate_limit_meter::{RateLimitTrack, format_reset_time, rate_limit_icon};
use crate::context_bar::tool_breakdown_popover::{ToolBreakdownPopover, ToolBreakdownSource};
use crate::context_bar::use_context_bar_fold::use_context_bar_fold;
use crate::terminals_page::use_terminals_page;
use crate::ticking::use_local_time_every;

/// The order of the list, which starts with what the bar shows first.
const OVERFLOW_LIST_ORDER: [ContextBarFoldId; 10] = [
    ContextBarFoldId::Shell,
    ContextBarFoldId::Version,
    ContextBarFoldId::RateLimits,
    ContextBarFoldId::Cost,
    ContextBarFoldId::ToolCalls,
    ContextBarFoldId::AgentActive,
    ContextBarFoldId::Tokens,
    ContextBarFoldId::ContextFraction,
    ContextBarFoldId::Context,
    ContextBarFoldId::Elapsed,
];

const CONTAINER_CLASS: &str = "relative min-h-8 bg-surface/80 border-t border-edge flex flex-nowrap items-center overflow-hidden px-1 py-1.5 gap-x-2 text-xs flex-shrink-0 [transform:translateZ(0)]";

/// `2.1.76 (Claude Code)` without what the brackets say.
fn parse_agent_version(version: Option<&str>) -> Option<String> {
    let version = version?;
    let cut = version
        .find('(')
        .zip(version.rfind(')'))
        .filter(|(open, close)| open < close);
    let bare = match cut {
        Some((open, close)) => format!("{}{}", version[..open].trim_end(), &version[close + 1..]),
        None => version.to_owned(),
    };
    Some(bare).filter(|bare| !bare.is_empty())
}

/// Whether a pill is folded, and what that writes on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fold {
    id: ContextBarFoldId,
    is_folded: bool,
}

impl Fold {
    const fn id(self) -> &'static str {
        self.id.as_str()
    }

    const fn class(self) -> &'static str {
        if self.is_folded {
            "absolute invisible pointer-events-none"
        } else {
            ""
        }
    }

    /// `data-folded`
    fn mark(self) -> Option<&'static str> {
        self.is_folded.then_some("")
    }

    /// `aria-hidden`
    fn hidden(self) -> Option<&'static str> {
        self.is_folded.then_some("true")
    }

    /// `inert`
    fn inert(self) -> Option<&'static str> {
        self.is_folded.then_some(INERT)
    }
}

#[component]
fn RateLimitBar(limit_window: RateLimitWindow, now: f64) -> Element {
    let used = Number::new(round(limit_window.used_percentage.get()));
    rsx! {
        span { class: "flex items-center gap-1.5 flex-1 min-w-0",
            Icon {
                icon: rate_limit_icon(&limit_window.icon_kind),
                size: 11.0,
                class: "text-fg-faint flex-shrink-0",
                label: rate_limit_window_label(&limit_window.label),
            }
            RateLimitTrack { limit_window: Some(limit_window), now }
            span { class: "flex-shrink-0", "{used}" "%" }
        }
    }
}

/// What the tip of the limits says. It is drawn with the pill, so an open tip keeps up with the time.
fn rate_limit_blocks(
    rate_limits: &[RateLimitWindow],
    account_name: Option<&str>,
    time: &LocalTime,
) -> Element {
    rsx! {
        div { class: "flex min-w-[196px] flex-col gap-2.5", "data-testid": "rate-limits-tip-windows",
            if let Some(name) = account_name {
                span { class: "whitespace-nowrap text-tooltip-rich-muted", "data-testid": "rate-limits-tip-account", "{name}" }
            }
            for limit_window in rate_limits {
                div { key: "{limit_window.id}", class: "flex flex-col gap-0.5", "data-testid": "rate-limits-tip-window",
                    div { class: "flex items-center gap-1.5",
                        Icon {
                            icon: rate_limit_icon(&limit_window.icon_kind),
                            size: 12.0,
                            class: "shrink-0 text-tooltip-rich-muted",
                        }
                        span { class: "whitespace-nowrap font-semibold", {rate_limit_window_label(&limit_window.label)} }
                        span { class: "ml-auto pl-7 tabular-nums text-fg-secondary",
                            {Number::new(round(limit_window.used_percentage.get())).to_string()}
                            "%"
                        }
                    }
                    span { class: "whitespace-nowrap pl-[18px] text-tooltip-rich-muted",
                        {format_reset_time(limit_window.resets_at.get(), time)}
                    }
                }
            }
        }
    }
}

/// How much of its limits the account of a session has used.
#[component]
fn RateLimitsPill(
    rate_limits: Vec<RateLimitWindow>,
    captured_at: f64,
    session_id: String,
    account_name: Option<String>,
    /// How it folds in the bar. A copy in the list has none.
    row_fold: Option<Fold>,
) -> Element {
    let page = use_terminals_page();
    let time = use_local_time_every(30_000);
    let now = time.now;
    let live = live_rate_limit_windows(&rate_limits, now);
    let windows = rate_limit_windows_shortest_first(live.iter());
    let windows: Vec<RateLimitWindow> = windows.into_iter().cloned().collect();
    let used = |window: &RateLimitWindow| Number::new(round(window.used_percentage.get()));
    let key: Vec<String> = windows
        .iter()
        .map(|window| format!("{}:{}", window.id, used(window)))
        .collect();
    let pulse = page
        .terminals()
        .use_value_pulse(Some(key.join("|")), &session_id);
    if windows.is_empty() {
        return VNode::empty();
    }
    let clock = page.others.local_time();
    let spoken = windows.iter().map(|window| {
        let label = rate_limit_window_label(&window.label);
        let reset = format_reset_time(window.resets_at.get(), &clock);
        format!("{label} {}%. {reset}", used(window))
    });
    let spoken = spoken.collect::<Vec<_>>().join(". ");
    let account_name = account_name.as_deref().filter(|name| !name.is_empty());
    let spoken = match account_name {
        Some(name) => format!("{name}. {spoken}"),
        None => spoken,
    };
    let blocks = rate_limit_blocks(&windows, account_name, &clock);
    let time_ago = clock.format_time_ago(captured_at);
    rsx! {
        Tooltip {
            label: spoken,
            header: TooltipHeader { icon: None, title: t!("Rate limits") },
            content: blocks,
            footer: rsx! {
                span { "data-testid": "rate-limits-tip-updated", {t!("Updated {timeAgo}", timeAgo = time_ago)} }
            },
            test_id: "rate-limits-tip",
            draw: move |tip: Vec<Attribute>| {
                let bars = rsx! {
                    for limit_window in windows.clone() {
                        RateLimitBar { key: "{limit_window.id}", limit_window, now }
                    }
                };
                let Some(fold) = row_fold else {
                    return rsx! {
                        span { class: "{PILL} text-fg-muted tabular-nums flex w-[220px] items-center gap-2", ..tip, {bars} }
                    };
                };
                let pulse = pulse.clone();
                rsx! {
                    span {
                        onmounted: move |event| pulse.keep(&event),
                        class: "{PILL} text-fg-muted tabular-nums flex items-center gap-2 flex-1 basis-0 {fold.class()}",
                        "data-testid": "rate-limits-pill",
                        "data-meter": "",
                        "data-fold-id": fold.id(),
                        "data-folded": fold.mark(),
                        "aria-hidden": fold.hidden(),
                        "inert": fold.inert(),
                        ..tip,
                        {bars}
                    }
                }
            },
        }
    }
}

/// The two counts of the pill with the tokens.
fn token_counts(usage: &SessionUsage) -> Element {
    let window = &usage.context_window;
    rsx! {
        span { class: "flex items-center gap-1",
            Icon { icon: ARROW_UP, size: 11.0, class: "text-fg-faint" }
            {format_token_count(window.total_input_tokens.get())}
        }
        span { class: "flex items-center gap-1",
            Icon { icon: ARROW_DOWN, size: 11.0, class: "text-fg-faint" }
            {format_token_count(window.total_output_tokens.get())}
        }
    }
}

fn active_time(usage: &SessionUsage) -> Element {
    rsx! {
        Icon { icon: HOURGLASS, size: 11.0, class: "text-fg-faint" }
        {format_duration(usage.cost.total_duration_ms.get())}
    }
}

fn elapsed_time(started_at: &str) -> Element {
    rsx! {
        Icon { icon: TIMER, size: 11.0, class: "text-fg-faint" }
        ElapsedTime { started_at }
    }
}

/// What the bar shows of the context window.
#[derive(Debug, Clone, PartialEq)]
struct ContextMeter {
    /// The size of the window is known.
    window_known: bool,
    /// How full it is is known.
    occupancy_known: bool,
    percent: f64,
    /// `42k / 200k`
    fraction: String,
    /// What fills it.
    tip: String,
}

impl ContextMeter {
    fn of(usage: &SessionUsage) -> Self {
        let window = &usage.context_window;
        let (size, used) = (window.context_window_size.get(), window.used_tokens.get());
        let cached = window.cache_tokens.get();
        let window_known = is_context_window_known(size);
        let fraction = if window_known {
            format!(
                "{} / {}",
                format_token_count(used),
                format_token_count(size)
            )
        } else {
            String::new()
        };
        Self {
            window_known,
            occupancy_known: is_context_occupancy_known(size, used, window.used_percentage.get()),
            percent: context_window_display_percent(size, used, window.used_percentage.get()),
            fraction,
            tip: t!(
                "{cachedTokenText} cached (system) · {conversationTokenText} conversation",
                cachedTokenText = format_token_count(cached),
                conversationTokenText = format_token_count((used - cached).max(0.0))
            ),
        }
    }

    fn percent_text(&self) -> String {
        Number::new(self.percent).to_string()
    }

    /// `scaleX` of the bar.
    fn scale(&self) -> String {
        format!("scaleX({})", Number::new(self.percent.min(100.0) / 100.0))
    }
}

/// The parts of the bar that both a pill and its copy are drawn from.
#[derive(Clone, PartialEq)]
struct Shown {
    session_id: String,
    usage: Shared<SessionUsage>,
    config: AppConfigContextBar,
    /// The path of the shell and its short name.
    shell: Option<(String, String)>,
    agent_label: String,
    agent_version: Option<String>,
    rate_limits: Vec<RateLimitWindow>,
    captured_at: f64,
    account_name: Option<String>,
    started_at: Option<String>,
    meter: ContextMeter,
}

impl Shown {
    fn tool_call_count(&self) -> Number {
        self.usage.tool_call_count.unwrap_or(Number::ZERO)
    }

    fn shows_active_time(&self) -> bool {
        self.config.show_agent_active && self.usage.cost.total_duration_ms.get() > 0.0
    }

    /// The start, when the bar shows how long ago it was.
    fn shown_start(&self) -> Option<&str> {
        self.started_at
            .as_deref()
            .filter(|_| self.config.show_elapsed)
    }

    /// The copy of a pill for the list, where the bar shows it at all.
    fn copy_of(&self, id: ContextBarFoldId, onopentools: EventHandler<()>) -> Option<Element> {
        let (config, usage, meter) = (&self.config, &self.usage, &self.meter);
        let copy = match id {
            ContextBarFoldId::Shell => {
                let (path, name) = self.shell.clone()?;
                rsx! {
                    Tooltip {
                        label: path,
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "{PILL} text-fg-faint", ..tip, "{name}" }
                        },
                    }
                }
            }
            ContextBarFoldId::Version => {
                if !config.show_version {
                    return None;
                }
                rsx! {
                    span { class: "{PILL} text-fg-muted",
                        "{self.agent_label}"
                        if let Some(version) = &self.agent_version {
                            span { class: "text-fg-faint ml-1.5", {version_text(version)} }
                        }
                    }
                }
            }
            ContextBarFoldId::RateLimits => {
                if self.rate_limits.is_empty() {
                    return None;
                }
                rsx! {
                    RateLimitsPill {
                        rate_limits: self.rate_limits.clone(),
                        captured_at: self.captured_at,
                        account_name: self.account_name.clone(),
                        session_id: self.session_id.clone(),
                    }
                }
            }
            ContextBarFoldId::Context => {
                let (fraction, bar) = (config.show_context_fraction, config.show_progress_bar);
                if !meter.window_known || !(fraction || bar) {
                    return None;
                }
                let shown = meter.clone();
                rsx! {
                    Tooltip {
                        label: meter.tip.clone(),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "{PILL} text-fg-muted tabular-nums flex w-[220px] items-center gap-2", ..tip,
                                if fraction {
                                    span { class: "text-fg-faint whitespace-nowrap", "{shown.fraction}" }
                                }
                                if bar {
                                    span { class: "flex-1 h-1.5 bg-surface-hover rounded-full overflow-hidden",
                                        span {
                                            class: "block h-full w-full origin-left rounded-full transition-[transform,background-color] duration-300",
                                            transform: shown.scale(),
                                            background_color: progress_color(shown.percent),
                                        }
                                    }
                                    span { class: "text-fg-faint whitespace-nowrap", {shown.percent_text()} "%" }
                                }
                            }
                        },
                    }
                }
            }
            ContextBarFoldId::AgentActive => {
                if !self.shows_active_time() {
                    return None;
                }
                let usage = usage.clone();
                rsx! {
                    Tooltip {
                        label: t!("Agent active time"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "{PILL} text-fg-muted tabular-nums flex items-center gap-1", ..tip, {active_time(&usage)} }
                        },
                    }
                }
            }
            ContextBarFoldId::Elapsed => {
                let started_at = self.shown_start()?.to_owned();
                rsx! {
                    Tooltip {
                        label: t!("Elapsed session time"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "{PILL} text-fg-muted tabular-nums flex items-center gap-1", ..tip, {elapsed_time(&started_at)} }
                        },
                    }
                }
            }
            ContextBarFoldId::Tokens => {
                if !config.show_tokens {
                    return None;
                }
                let usage = usage.clone();
                rsx! {
                    Tooltip {
                        label: t!("Input / output tokens"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "{PILL} text-fg-muted tabular-nums flex items-center gap-3", ..tip, {token_counts(&usage)} }
                        },
                    }
                }
            }
            ContextBarFoldId::ToolCalls => {
                if !config.show_tool_calls {
                    return None;
                }
                let count = self.tool_call_count();
                rsx! {
                    Tooltip {
                        label: t!("Tool calls across every run of this session"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| onopentools.call(()),
                                class: "{PILL} text-fg-muted tabular-nums inline-flex items-center gap-1 cursor-pointer hover:bg-surface-hover",
                                "aria-label": t!("Tool calls: {toolCallCountText}", toolCallCountText = count.to_string()),
                                "data-testid": "context-bar-tool-calls-overflow",
                                ..tip,
                                Icon { icon: WRENCH, size: 11.0, class: "text-fg-faint" }
                                span { "{count}" }
                                Icon { icon: CHEVRON_DOWN, size: 11.0, class: "text-fg-faint flex-shrink-0" }
                            }
                        },
                    }
                }
            }
            ContextBarFoldId::Cost => {
                if !config.show_cost {
                    return None;
                }
                let cost = format_cost(usage.cost.total_cost_usd.get());
                rsx! {
                    Tooltip {
                        label: t!("Session API cost"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "{PILL} text-fg-muted tabular-nums", ..tip, "{cost}" }
                        },
                    }
                }
            }
            ContextBarFoldId::ContextFraction => {
                if !meter.window_known || !config.show_context_fraction {
                    return None;
                }
                let fraction = meter.fraction.clone();
                rsx! {
                    Tooltip {
                        label: t!("Context tokens used / total window size"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "{PILL} text-fg-muted tabular-nums", ..tip, "{fraction}" }
                        },
                    }
                }
            }
            ContextBarFoldId::Agent => return None,
        };
        Some(copy)
    }
}

fn version_text(version: &str) -> String {
    t!(
        "v{taskAgentVersionNumber}",
        taskAgentVersionNumber = version
    )
}

/// The pills that folded, as the list shows them. The version comes with the agent's name, and the count of
/// tokens is part of the copy of the meter.
fn overflow_items(
    shown: &Shown,
    folded: &BTreeSet<ContextBarFoldId>,
    onopentools: EventHandler<()>,
) -> Vec<ContextBarOverflowItem> {
    let is_folded = |id: ContextBarFoldId| folded.contains(&id);
    let items = OVERFLOW_LIST_ORDER.into_iter().filter(|id| match id {
        ContextBarFoldId::Version => {
            is_folded(ContextBarFoldId::Version) || is_folded(ContextBarFoldId::Agent)
        }
        ContextBarFoldId::ContextFraction => {
            is_folded(*id) && !is_folded(ContextBarFoldId::Context)
        }
        id => is_folded(*id),
    });
    items
        .filter_map(|id| {
            let node = shown.copy_of(id, onopentools)?;
            Some(ContextBarOverflowItem { id, node })
        })
        .collect()
}

/// The elements that light up when their value changes.
#[derive(Clone, PartialEq)]
struct Pulses {
    cost: ElementRef,
    tool_calls: ElementRef,
    tokens: ElementRef,
    percent: ElementRef,
    fraction: ElementRef,
}

#[component]
pub fn ContextBar(
    session_id: String,
    /// The agent of a session that has no task.
    #[props(default)]
    agent_fallback: Option<String>,
) -> Element {
    let page = use_terminals_page();
    let usage = use_shown(&SESSIONS, session_id.clone(), |state, id| {
        state.session_usage.get(id).cloned()
    });
    let latest_rate_limits = use_shown(&SESSIONS, (), |state, ()| state.latest_rate_limits.clone());
    let session = use_shown(&SESSIONS, session_id.clone(), |state, id| {
        state
            .sessions
            .iter()
            .find(|session| session.id == *id)
            .cloned()
    });
    let project_id = session.as_ref().map(|session| session.project_id.clone());
    let projects = use_store(page.projects.store(), |state| state.projects.clone());
    let on_host = projects.iter().any(|project| {
        Some(&project.id) == project_id.as_ref()
            && project.remote.as_ref().is_some_and(Option::is_some)
    });
    let task_id = session.as_ref().map(|session| session.task_id.clone());
    let task = use_shown(&BOARD, task_id, |state, task_id| {
        let task_id = task_id.as_ref()?;
        let task = state.tasks.iter().find(|task| task.id == *task_id);
        task.map(|task| (task.id.clone(), task.agent.clone()))
    });
    let task_agent = task
        .as_ref()
        .and_then(|(_, agent)| agent.clone())
        .or(agent_fallback);
    let reported = usage
        .as_ref()
        .and_then(|usage| usage.rate_limits.as_deref());
    let account_id = session
        .as_ref()
        .and_then(|session| session.account_id.clone())
        .or_else(|| {
            reported?
                .iter()
                .find_map(|window| window.account_id.clone())
        });
    let account_cards = use_store(page.accounts().store(), |state| state.cards.clone());
    let account_name = account_name_for(&account_cards, account_id.as_deref()).map(str::to_owned);
    let limit_agent = session_rate_limit_agent(reported, task_agent.as_deref()).map(str::to_owned);
    let agents = use_store(page.configs.store(), |state| state.agent_list.clone());
    let info = agents
        .iter()
        .find(|info| task_agent.as_ref() == Some(&info.name));
    let config = use_store(page.configs.store(), |state| {
        state.config.context_bar.clone()
    });

    let window = usage.as_ref().map(|usage| usage.context_window);
    let text = |value: Option<Number>| value.map(|value| value.to_string());
    let token_text = |value: Option<Number>| text(value).unwrap_or_else(|| "undefined".to_owned());
    let token_key = format!(
        "{}-{}",
        token_text(window.map(|window| window.total_input_tokens)),
        token_text(window.map(|window| window.total_output_tokens))
    );
    let percent = window.map_or(0.0, |window| {
        context_window_display_percent(
            window.context_window_size.get(),
            window.used_tokens.get(),
            window.used_percentage.get(),
        )
    });
    let pulse_of = |value: Option<String>| page.terminals().use_value_pulse(value, &session_id);
    let cost = usage.as_ref().map(|usage| usage.cost.total_cost_usd);
    let tool_calls = usage.as_ref().and_then(|usage| usage.tool_call_count);
    let pulses = Pulses {
        cost: pulse_of(text(cost)),
        tool_calls: pulse_of(text(tool_calls)),
        tokens: pulse_of(Some(token_key)),
        percent: pulse_of(text(Some(Number::new(percent)))),
        fraction: pulse_of(text(window.map(|window| window.used_tokens))),
    };

    let mut open_tool_breakdown = use_signal(|| false);
    let mut breakdown_from_overflow = use_signal(|| false);
    let mut overflow_open = use_signal(|| false);
    let overflow_button = use_element_ref();
    let bar = use_element_ref();
    // The start can name a model while a slow shell has not run the agent's command yet.
    let is_start_slow = session.as_ref().is_some_and(|session| {
        session.status == SessionStatus::Running && session.start_slow == Some(true)
    });
    let usage = usage.filter(|usage| !usage.model.display_name.is_empty() && !is_start_slow);
    let folded = use_context_bar_fold(&bar, usage.is_some(), overflow_open());
    let open_from = use_callback(move |from_overflow: bool| {
        let is_other = from_overflow != breakdown_from_overflow();
        breakdown_from_overflow.set(from_overflow);
        let was_open = open_tool_breakdown();
        open_tool_breakdown.set(!was_open || is_other);
    });
    let open_from_list = use_callback(move |()| {
        overflow_open.set(false);
        open_from.call(true);
    });
    let live_model = usage
        .as_ref()
        .map(|usage| (usage.model.id.clone(), usage.model.effort.clone()));
    // A terminal of its own, with no task, takes a pick as something typed into it.
    let is_transient = session
        .as_ref()
        .is_some_and(|session| session.transient == Some(true));
    let transient_agent = task_agent
        .clone()
        .filter(|_| task.is_none() && is_transient);
    let inject = use_callback({
        let (page, session_id, agent) = (page.clone(), session_id.clone(), transient_agent.clone());
        move |patch: RuntimePatch| {
            let Some((agent, (model_id, effort))) = agent.clone().zip(live_model.clone()) else {
                return;
            };
            drop(
                page.sessions
                    .inject_transient_settings(SessionInjectSettingsInput {
                        session_id: session_id.clone(),
                        agent,
                        model: patch.model,
                        effort: patch.effort,
                        current_model: Some(Some(model_id)),
                        current_effort: Some(effort.filter(|effort| !effort.is_empty())),
                    }),
            );
        }
    });

    let Some(usage) = usage else {
        let unsupported = info
            .and_then(|info| info.live_telemetry_unsupported.clone())
            .filter(|_| !is_start_slow);
        let is_resuming = session.is_some_and(|session| session.resuming);
        return match unsupported {
            Some(unsupported) => rsx! {
                div {
                    class: CONTAINER_CLASS,
                    "data-testid": "usage-bar",
                    "data-live-telemetry": "unsupported",
                    "data-no-dismiss": "true",
                    Tooltip {
                        label: unsupported.unavailable_title,
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "{PILL} text-fg-muted", ..tip, "{unsupported.unavailable_label}" }
                        },
                    }
                }
            },
            None => rsx! {
                div { class: CONTAINER_CLASS, "data-testid": "usage-bar", "data-no-dismiss": "true",
                    span { class: "{PILL} text-fg-muted flex items-center gap-1.5",
                        Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
                        if is_resuming {
                            {t!("Resuming agent...")}
                        } else {
                            {t!("Starting agent...")}
                        }
                    }
                }
            },
        };
    };

    let shell = session.as_ref().map(|session| session.shell.clone());
    let shell = shell.filter(|shell| !shell.is_empty() && config.show_shell);
    let reports_limits = info.and_then(|info| info.reports_rate_limits) == Some(true);
    let snapshot = latest_rate_limits.filter(|_| reports_limits && config.show_rate_limits);
    let rate_limits = snapshot.as_ref().map(|snapshot| {
        let of_agent = rate_limit_windows_for_agent(&snapshot.rate_limits, limit_agent.as_deref());
        let of_agent: Vec<RateLimitWindow> = of_agent.into_iter().cloned().collect();
        let of_account = rate_limit_windows_for_account(&of_agent, account_id.as_deref());
        of_account.into_iter().cloned().collect::<Vec<_>>()
    });
    let shown = Shown {
        shell: shell.map(|path| {
            let name = shell_display_name(Some(&path), on_host, page.platform());
            (path, name)
        }),
        agent_label: info.map_or_else(
            || agent_display_name(task_agent.as_deref()),
            |info| info.display_name.clone(),
        ),
        agent_version: parse_agent_version(info.and_then(|info| info.version.as_deref())),
        rate_limits: rate_limits.unwrap_or_default(),
        captured_at: snapshot.map_or(0.0, |snapshot| snapshot.captured_at.get()),
        account_name,
        started_at: session
            .map(|session| session.started_at.clone())
            .filter(|started_at| !started_at.is_empty()),
        meter: ContextMeter::of(&usage),
        usage: usage.clone(),
        config,
        session_id: session_id.clone(),
    };
    let fold = |id: ContextBarFoldId| Fold {
        id,
        is_folded: folded.contains(&id),
    };
    let telemetry_landed = usage.model.reported_by_agent == Some(true);
    let live_effort = usage
        .model
        .effort
        .clone()
        .filter(|effort| !effort.is_empty());
    let target = match (&task, &transient_agent) {
        (Some((task_id, _)), _) => Some((
            ModelEffortTarget::Task {
                task_id: task_id.clone(),
            },
            task_agent.clone(),
        )),
        (None, Some(agent)) => Some((
            ModelEffortTarget::Session { oninject: inject },
            Some(agent.clone()),
        )),
        (None, None) => None,
    };
    let items = overflow_items(&shown, &folded, open_from_list);
    let is_open = open_tool_breakdown();
    let breakdown = is_open.then(|| {
        let from_overflow = breakdown_from_overflow();
        (from_overflow, overflow_button.clone())
    });
    rsx! {
        div {
            onmounted: move |event| bar.keep(&event),
            class: CONTAINER_CLASS,
            "data-testid": "usage-bar",
            "data-no-dismiss": "true",
            if let Some((task_id, _)) = task {
                ProfilePicker { task_id }
            }
            if let Some((path, name)) = shown.shell.clone() {
                ShellPill { path, name, fold: fold(ContextBarFoldId::Shell) }
            }
            if shown.config.show_version {
                AgentPill {
                    label: shown.agent_label.clone(),
                    version: shown.agent_version.clone(),
                    fold: fold(ContextBarFoldId::Agent),
                    version_fold: fold(ContextBarFoldId::Version),
                }
            }
            if let Some((target, agent)) = target {
                ModelEffortPicker {
                    target,
                    agent,
                    live_model_name: usage.model.display_name.clone(),
                    live_model_id: usage.model.id.clone(),
                    live_effort,
                    telemetry_landed,
                    mode: PickerMode::Live,
                }
            } else {
                span {
                    class: "{pill_for_provenance(telemetry_landed)} text-fg-muted",
                    "data-model-source": if telemetry_landed { "live" } else { "configured" },
                    "{usage.model.display_name}"
                }
                if let Some(effort) = live_effort {
                    span { class: "{PILL} text-fg-faint", "data-effort-source": "live", "{effort}" }
                }
            }
            if !shown.rate_limits.is_empty() {
                RateLimitsPill {
                    rate_limits: shown.rate_limits.clone(),
                    captured_at: shown.captured_at,
                    account_name: shown.account_name.clone(),
                    session_id: session_id.clone(),
                    row_fold: fold(ContextBarFoldId::RateLimits),
                }
            }
            if shown.config.show_cost {
                CostPill {
                    cost: format_cost(usage.cost.total_cost_usd.get()),
                    pulse: pulses.cost.clone(),
                    fold: fold(ContextBarFoldId::Cost),
                }
            }
            if shown.config.show_tool_calls {
                ToolCallsPill {
                    session_id,
                    count: shown.tool_call_count(),
                    pulse: pulses.tool_calls.clone(),
                    fold: fold(ContextBarFoldId::ToolCalls),
                    breakdown,
                    onopen: move |()| open_from.call(false),
                    onclose: move |()| open_tool_breakdown.set(false),
                }
            }
            if shown.shows_active_time() {
                ActiveTimePill { usage: shown.usage.clone(), fold: fold(ContextBarFoldId::AgentActive) }
            }
            if shown.config.show_tokens {
                TokensPill {
                    usage: shown.usage.clone(),
                    pulse: pulses.tokens.clone(),
                    fold: fold(ContextBarFoldId::Tokens),
                }
            }
            ContextPart {
                meter: shown.meter.clone(),
                show_fraction: shown.config.show_context_fraction,
                show_progress_bar: shown.config.show_progress_bar,
                fraction_pulse: pulses.fraction,
                percent_pulse: pulses.percent,
                fold: fold(ContextBarFoldId::Context),
                fraction_fold: fold(ContextBarFoldId::ContextFraction),
            }
            if let Some(started_at) = shown.shown_start() {
                ElapsedPill { started_at, fold: fold(ContextBarFoldId::Elapsed) }
            }
            ContextBarOverflow {
                button: overflow_button,
                items,
                open: overflow_open(),
                onopenchange: move |open| overflow_open.set(open),
            }
        }
    }
}

#[component]
fn ShellPill(path: String, name: String, fold: Fold) -> Element {
    rsx! {
        Tooltip {
            label: path,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "{PILL} text-fg-faint {fold.class()}",
                    "data-fold-id": fold.id(),
                    "data-folded": fold.mark(),
                    "aria-hidden": fold.hidden(),
                    "inert": fold.inert(),
                    ..tip,
                    "{name}"
                }
            },
        }
    }
}

#[component]
fn AgentPill(label: String, version: Option<String>, fold: Fold, version_fold: Fold) -> Element {
    rsx! {
        span {
            class: "{PILL} text-fg-muted {fold.class()}",
            "data-fold-id": fold.id(),
            "data-folded": fold.mark(),
            "aria-hidden": fold.hidden(),
            "inert": fold.inert(),
            "{label}"
            if let Some(version) = version {
                span {
                    class: "text-fg-faint ml-1.5 {version_fold.class()}",
                    "data-fold-id": version_fold.id(),
                    "data-folded": version_fold.mark(),
                    "aria-hidden": version_fold.hidden(),
                    "inert": version_fold.inert(),
                    {version_text(&version)}
                }
            }
        }
    }
}

#[component]
fn CostPill(cost: String, pulse: ElementRef, fold: Fold) -> Element {
    rsx! {
        Tooltip {
            label: t!("Session API cost"),
            draw: move |tip: Vec<Attribute>| {
                let pulse = pulse.clone();
                rsx! {
                    span {
                        onmounted: move |event| pulse.keep(&event),
                        class: "{PILL} text-fg-muted tabular-nums {fold.class()}",
                        "data-fold-id": fold.id(),
                        "data-folded": fold.mark(),
                        "aria-hidden": fold.hidden(),
                        "inert": fold.inert(),
                        ..tip,
                        "{cost}"
                    }
                }
            },
        }
    }
}

/// The count of tool calls, and what each tool did over it.
#[component]
fn ToolCallsPill(
    session_id: String,
    count: Number,
    pulse: ElementRef,
    fold: Fold,
    /// While the breakdown is open: whether the list opened it, and the button of the list.
    #[props(!optional)]
    breakdown: Option<(bool, ElementRef)>,
    onopen: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let trigger = use_element_ref();
    let is_open = breakdown.is_some();
    let place = if fold.is_folded {
        fold.class()
    } else {
        "relative"
    };
    let button = trigger.clone();
    rsx! {
        span {
            class: "inline-flex {place}",
            "data-fold-id": fold.id(),
            "data-folded": fold.mark(),
            "aria-hidden": fold.hidden(),
            "inert": fold.inert(),
            Tooltip {
                label: t!("Tool calls across every run of this session"),
                enabled: !is_open,
                draw: move |tip: Vec<Attribute>| {
                    let (button, pulse) = (button.clone(), pulse.clone());
                    rsx! {
                        button {
                            onmounted: move |event| button.keep(&event),
                            r#type: "button",
                            onclick: move |_| onopen.call(()),
                            class: "{PILL} text-fg-muted tabular-nums inline-flex items-center gap-1 cursor-pointer hover:bg-surface-hover",
                            "aria-label": t!("Tool calls: {toolCallCountText}", toolCallCountText = count.to_string()),
                            "aria-expanded": "{is_open}",
                            "data-testid": "context-bar-tool-calls-trigger",
                            ..tip,
                            Icon { icon: WRENCH, size: 11.0, class: "text-fg-faint" }
                            span { onmounted: move |event| pulse.keep(&event), "{count}" }
                            Icon { icon: CHEVRON_DOWN, size: 11.0, class: "text-fg-faint flex-shrink-0" }
                        }
                    }
                },
            }
            if let Some((from_overflow, overflow_button)) = breakdown {
                ToolBreakdownPopover {
                    trigger: if from_overflow { overflow_button } else { trigger },
                    source: ToolBreakdownSource::Session { session_id, refresh_signal: count },
                    onclose,
                    test_id: "context-bar-tool-breakdown-popover",
                }
            }
        }
    }
}

#[component]
fn ActiveTimePill(usage: Shared<SessionUsage>, fold: Fold) -> Element {
    rsx! {
        Tooltip {
            label: t!("Agent active time"),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "{PILL} text-fg-muted tabular-nums flex items-center gap-1 {fold.class()}",
                    "data-testid": "context-agent-active",
                    "data-fold-id": fold.id(),
                    "data-folded": fold.mark(),
                    "aria-hidden": fold.hidden(),
                    "inert": fold.inert(),
                    ..tip,
                    {active_time(&usage)}
                }
            },
        }
    }
}

#[component]
fn TokensPill(usage: Shared<SessionUsage>, pulse: ElementRef, fold: Fold) -> Element {
    rsx! {
        Tooltip {
            label: t!("Input / output tokens"),
            draw: move |tip: Vec<Attribute>| {
                let pulse = pulse.clone();
                rsx! {
                    span {
                        onmounted: move |event| pulse.keep(&event),
                        class: "{PILL} text-fg-muted tabular-nums flex items-center gap-3 {fold.class()}",
                        "data-fold-id": fold.id(),
                        "data-folded": fold.mark(),
                        "aria-hidden": fold.hidden(),
                        "inert": fold.inert(),
                        ..tip,
                        {token_counts(&usage)}
                    }
                }
            },
        }
    }
}

#[component]
fn ElapsedPill(started_at: String, fold: Fold) -> Element {
    rsx! {
        Tooltip {
            label: t!("Elapsed session time"),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "{PILL} text-fg-muted tabular-nums flex items-center gap-1 {fold.class()}",
                    "data-testid": "context-elapsed",
                    "data-fold-id": fold.id(),
                    "data-folded": fold.mark(),
                    "aria-hidden": fold.hidden(),
                    "inert": fold.inert(),
                    ..tip,
                    {elapsed_time(&started_at)}
                }
            },
        }
    }
}

/// How full the context window is: a meter, the count of tokens alone, or a mark that nobody knows.
#[component]
fn ContextPart(
    meter: ContextMeter,
    show_fraction: bool,
    show_progress_bar: bool,
    fraction_pulse: ElementRef,
    percent_pulse: ElementRef,
    fold: Fold,
    fraction_fold: Fold,
) -> Element {
    if !meter.occupancy_known {
        return rsx! {
            span { "data-context-window": "unknown", class: "hidden" }
        };
    }
    let has_fraction = show_fraction && meter.window_known;
    let fraction = meter.fraction.clone();
    if !show_progress_bar {
        if !has_fraction {
            return VNode::empty();
        }
        return rsx! {
            Tooltip {
                label: t!("Context tokens used / total window size"),
                draw: move |tip: Vec<Attribute>| {
                    let pulse = fraction_pulse.clone();
                    rsx! {
                        span {
                            onmounted: move |event| pulse.keep(&event),
                            class: "{PILL} text-fg-muted tabular-nums {fold.class()}",
                            "data-fold-id": fold.id(),
                            "data-folded": fold.mark(),
                            "aria-hidden": fold.hidden(),
                            "inert": fold.inert(),
                            ..tip,
                            "{fraction}"
                        }
                    }
                },
            }
        };
    }
    let remaining = Number::new(100.0 - meter.percent).to_string();
    let remaining = t!(
        "{remainingPercent}% remaining",
        remainingPercent = remaining
    );
    let percent = meter.percent_text();
    let filled = meter.clone();
    rsx! {
        div {
            class: "{PILL} text-fg-muted flex items-center gap-2 flex-1 basis-0 {fold.class()}",
            "data-meter": "",
            "data-fold-id": fold.id(),
            "data-folded": fold.mark(),
            "aria-hidden": fold.hidden(),
            "inert": fold.inert(),
            if has_fraction {
                Tooltip {
                    label: t!("Context tokens used / total window size"),
                    draw: move |tip: Vec<Attribute>| {
                        let pulse = fraction_pulse.clone();
                        rsx! {
                            span {
                                onmounted: move |event| pulse.keep(&event),
                                class: "tabular-nums text-fg-faint whitespace-nowrap {fraction_fold.class()}",
                                "data-fold-id": fraction_fold.id(),
                                "data-folded": fraction_fold.mark(),
                                "aria-hidden": fraction_fold.hidden(),
                                "inert": fraction_fold.inert(),
                                ..tip,
                                "{fraction}"
                            }
                        }
                    },
                }
            }
            Tooltip {
                label: if meter.window_known { meter.tip.clone() } else { remaining.clone() },
                draw: move |tip: Vec<Attribute>| rsx! {
                    div {
                        class: "flex-1 min-w-[40px] h-1.5 bg-surface-hover rounded-full overflow-hidden",
                        "data-meter-track": "",
                        ..tip,
                        div {
                            class: "h-full w-full origin-left rounded-full transition-[transform,background-color] duration-300",
                            "data-percent": Number::new(filled.percent.min(100.0)).to_string(),
                            transform: filled.scale(),
                            background_color: progress_color(filled.percent),
                        }
                    }
                },
            }
            Tooltip {
                label: remaining,
                draw: move |tip: Vec<Attribute>| {
                    let pulse = percent_pulse.clone();
                    let text = if show_fraction {
                        format!("{percent}%")
                    } else {
                        t!("{pct}% context", pct = &*percent)
                    };
                    rsx! {
                        span {
                            onmounted: move |event| pulse.keep(&event),
                            class: "tabular-nums text-fg-faint whitespace-nowrap transition-colors duration-300",
                            ..tip,
                            "{text}"
                        }
                    }
                },
            }
        }
    }
}
