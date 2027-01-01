//! What one session did in the last two minutes, drawn for a developer. Its text is English in every language.

use dioxus::prelude::*;
use kangentic_shared_domain::js::to_fixed;
use kangentic_shared_types::{
    ActivityState, ActivityStatsSnapshot, ActivityStatsSnapshotCompensationCounters, EventType,
    Number, OrUnknown, SessionEvent,
};
use kangentic_ui_stores_board::{Rows, Shared};

const WINDOW_MS: f64 = 120_000.0;
const TRACK_HEIGHT_PX: f64 = 18.0;
const TRACK_GAP_PX: f64 = 4.0;
const GUTTER_WIDTH_PX: f64 = 44.0;
const TIMELINE_HEIGHT_PX: f64 = TRACK_HEIGHT_PX * 4.0 + TRACK_GAP_PX * 3.0;
const AXIS_HEIGHT_PX: f64 = 14.0;
const VIEW_WIDTH: f64 = 1000.0;
/// Seconds before now.
const AXIS_TICKS: [u16; 5] = [120, 90, 60, 30, 0];
const TIMER_COLOR: &str = "#ea580c";

const fn band_color(state: ActivityState) -> &'static str {
    match state {
        ActivityState::Idle => "rgba(148, 163, 184, 0.25)",
        ActivityState::Thinking => "rgba(34, 197, 94, 0.45)",
        ActivityState::Permission => "rgba(59, 130, 246, 0.45)",
    }
}

fn event_color(event: &OrUnknown<EventType>) -> &'static str {
    match event.known() {
        Some(EventType::ToolStart | EventType::ToolEnd | EventType::ToolSelectionStart) => {
            "#38bdf8"
        }
        Some(EventType::SubagentStart | EventType::SubagentStop) => "#a855f7",
        Some(EventType::BackgroundShellStart | EventType::BackgroundShellEnd) => "#f97316",
        Some(EventType::Idle) => "#94a3b8",
        Some(EventType::Interrupted) => "#ef4444",
        _ => "#cbd5e1",
    }
}

/// The timer that will end the thinking, and how long it waits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchdogPick {
    pub threshold_ms: f64,
    pub short_label: &'static str,
}

#[must_use]
pub fn pick_watchdog(snapshot: &ActivityStatsSnapshot) -> Option<WatchdogPick> {
    if snapshot.activity != ActivityState::Thinking || snapshot.permission_pending {
        return None;
    }
    let pick = |threshold_ms, short_label| {
        Some(WatchdogPick {
            threshold_ms,
            short_label,
        })
    };
    let named = !snapshot.background_shell_ids.is_empty();
    let anonymous = snapshot.anonymous_background_shell_count.get();
    let has_shells = named || anonymous != 0.0;
    let tools = snapshot.pending_tool_count.get();
    let depth = snapshot.subagent_depth.get();
    if !snapshot.turn_active && tools == 0.0 && depth == 0.0 {
        if named {
            return pick(300_000.0, "bg-shell-hatch 5m");
        }
        if anonymous > 0.0 {
            return pick(30_000.0, "bg-shell-hatch 30s");
        }
    }
    if tools > 0.0 && depth == 0.0 && !has_shells {
        return pick(300_000.0, "stuck-pending-tools 5m");
    }
    if snapshot.turn_active && tools == 0.0 && depth == 0.0 && !has_shells {
        return pick(180_000.0, "stale-thinking 180s");
    }
    if depth > 0.0 && tools == 0.0 && !has_shells {
        return pick(300_000.0, "stuck-subagent 5m");
    }
    None
}

const fn counters(of: &ActivityStatsSnapshotCompensationCounters) -> [(&'static str, Number); 11] {
    [
        ("stale-thinking", of.stale_thinking),
        ("bg-shell-hatch", of.bg_shell_hatch),
        ("stuck-pending-tools", of.stuck_pending_tools),
        ("force-thinking", of.force_thinking),
        ("force-idle", of.force_idle),
        ("unmatched-bg-shell-end", of.unmatched_bg_shell_end),
        (
            "ignored-inner-subagent-stop",
            of.ignored_inner_subagent_stop,
        ),
        ("duplicate-subagent-stop", of.duplicate_subagent_stop),
        ("duplicate-subagent-start", of.duplicate_subagent_start),
        ("internal-agent-tool-event", of.internal_agent_tool_event),
        ("stuck-subagent", of.stuck_subagent),
    ]
}

struct Band {
    start: f64,
    end: f64,
    state: ActivityState,
}

fn bands_of(snapshot: &ActivityStatsSnapshot, window_start: f64, now: f64) -> Vec<Band> {
    let steps = snapshot.recent_transitions.iter();
    let transitions: Vec<_> = steps.filter(|step| step.from != step.to).collect();
    let Some(first) = transitions.first() else {
        return vec![Band {
            start: window_start,
            end: now,
            state: snapshot.activity,
        }];
    };
    let mut bands = vec![Band {
        start: window_start,
        end: window_start.max(first.ts.get()),
        state: first.from,
    }];
    for (index, step) in transitions.iter().enumerate() {
        let next = transitions.get(index + 1);
        bands.push(Band {
            start: window_start.max(step.ts.get()),
            end: next.map_or(now, |next| window_start.max(next.ts.get())),
            state: step.to,
        });
    }
    bands.retain(|band| band.end > band.start);
    bands
}

fn number(value: f64) -> String {
    Number::new(value).to_string()
}

/// A tip in a drawing. As markup, because dioxus has no `<title>` of a drawing, only that of a page.
fn title(text: &str) -> String {
    let text = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("<title>{text}</title>")
}

fn seconds(milliseconds: f64) -> String {
    to_fixed(milliseconds / 1000.0, 1)
}

fn track_top(index: u8) -> f64 {
    f64::from(index) * (TRACK_HEIGHT_PX + TRACK_GAP_PX)
}

#[component]
fn Drawing(
    snapshot: Shared<ActivityStatsSnapshot>,
    events: Option<Rows<SessionEvent>>,
    now: f64,
) -> Element {
    let window_start = now - WINDOW_MS;
    let x_of = |moment: f64| ((moment - window_start) / WINDOW_MS).clamp(0.0, 1.0) * VIEW_WIDTH;
    let ticks = events.iter().flat_map(|events| events.iter());
    let ticks = ticks.filter(|event| event.ts.get() >= window_start && event.ts.get() <= now);
    let chunks = &snapshot.recent_pty_chunks;
    let is_shown = |bucket: f64| bucket >= window_start;
    let most = chunks
        .iter()
        .filter(|chunk| is_shown(chunk.ts_bucket.get()))
        .map(|chunk| chunk.count.get())
        .fold(1.0, f64::max);
    let timer = pick_watchdog(&snapshot)
        .zip(snapshot.last_signal_at)
        .map(|(watchdog, signal)| {
            let deadline = signal.get() + watchdog.threshold_ms;
            let when = if deadline > now {
                format!("+{}s from now", seconds(deadline - now))
            } else {
                format!("{}s ago", seconds(now - deadline))
            };
            let tip = title(&format!("Timer: {}. Fires at {when}", watchdog.short_label));
            let opacity = if deadline <= now { "1" } else { "0.95" };
            (
                number(x_of(signal.get())),
                number(x_of(deadline)),
                opacity,
                tip,
            )
        });
    let height = number(TIMELINE_HEIGHT_PX);
    let track = number(TRACK_HEIGHT_PX);
    let foot = |index: u8| number(track_top(index) + TRACK_HEIGHT_PX);
    let middle = number(track_top(3) + TRACK_HEIGHT_PX / 2.0);
    rsx! {
        svg {
            view_box: "0 0 {VIEW_WIDTH} {height}",
            preserve_aspect_ratio: "none",
            class: "w-full block",
            style: "height:{height}px",
            role: "img",
            "aria-label": "Activity timeline (last 120 seconds)",
            for before in &AXIS_TICKS[1..4] {
                line {
                    key: "grid-{before}",
                    x1: number(x_of(now - f64::from(*before) * 1000.0)),
                    x2: number(x_of(now - f64::from(*before) * 1000.0)),
                    y1: "0",
                    y2: height.clone(),
                    stroke: "currentColor",
                    stroke_width: "1",
                    opacity: "0.18",
                    stroke_dasharray: "3 4",
                    vector_effect: "non-scaling-stroke",
                    class: "text-fg-disabled",
                }
            }
            for (index, band) in bands_of(&snapshot, window_start, now).into_iter().enumerate() {
                rect {
                    key: "band-{index}",
                    x: number(x_of(band.start)),
                    y: "0",
                    width: number((x_of(band.end) - x_of(band.start)).max(1.0)),
                    height: track.clone(),
                    fill: band_color(band.state),
                    dangerous_inner_html: title(&format!("{} ({}s)", band.state.as_str(), seconds(band.end - band.start))),
                }
            }
            for (index, tick) in ticks.enumerate() {
                line {
                    key: "event-{index}",
                    x1: number(x_of(tick.ts.get())),
                    x2: number(x_of(tick.ts.get())),
                    y1: number(track_top(1)),
                    y2: foot(1),
                    stroke: event_color(&tick.r#type),
                    stroke_width: "2",
                    vector_effect: "non-scaling-stroke",
                    dangerous_inner_html: title(&format!("{} @ -{}s", tick.r#type.as_str(), seconds(now - tick.ts.get()))),
                }
            }
            for (index, chunk) in chunks.iter().enumerate().filter(|(_, chunk)| is_shown(chunk.ts_bucket.get())) {
                line {
                    key: "pty-{index}",
                    x1: number(x_of(chunk.ts_bucket.get())),
                    x2: number(x_of(chunk.ts_bucket.get())),
                    y1: number(track_top(2)),
                    y2: foot(2),
                    stroke: "#64748b",
                    stroke_width: "1.5",
                    vector_effect: "non-scaling-stroke",
                    opacity: number((0.25 + 0.75 * (chunk.count.get() / most)).min(1.0)),
                    dangerous_inner_html: title(&format!("{} chunk{} in this 100ms bucket", chunk.count, plural(chunk.count))),
                }
            }
            if let Some((start, deadline, opacity, tip)) = timer {
                g {
                    line {
                        x1: start,
                        x2: deadline.clone(),
                        y1: middle.clone(),
                        y2: middle,
                        stroke: TIMER_COLOR,
                        stroke_width: "1.5",
                        vector_effect: "non-scaling-stroke",
                        opacity: "0.9",
                    }
                    line {
                        x1: deadline.clone(),
                        x2: deadline,
                        y1: number(track_top(3)),
                        y2: foot(3),
                        stroke: TIMER_COLOR,
                        stroke_width: "2",
                        stroke_dasharray: "3 2",
                        vector_effect: "non-scaling-stroke",
                        opacity,
                        dangerous_inner_html: tip,
                    }
                }
            }
            for index in 1..=3_u8 {
                line {
                    key: "sep-{index}",
                    x1: "0",
                    x2: "{VIEW_WIDTH}",
                    y1: number(track_top(index) - TRACK_GAP_PX / 2.0),
                    y2: number(track_top(index) - TRACK_GAP_PX / 2.0),
                    stroke: "currentColor",
                    stroke_width: "0.5",
                    vector_effect: "non-scaling-stroke",
                    opacity: "0.18",
                    class: "text-fg-disabled",
                }
            }
            line {
                x1: "{VIEW_WIDTH}",
                x2: "{VIEW_WIDTH}",
                y1: "0",
                y2: height.clone(),
                stroke: "currentColor",
                stroke_width: "1",
                vector_effect: "non-scaling-stroke",
                opacity: "0.5",
                class: "text-fg-secondary",
            }
        }
    }
}

/// The `s` of an English plural.
pub(crate) fn plural(count: Number) -> &'static str {
    if count == Number::from(1_usize) {
        ""
    } else {
        "s"
    }
}

#[component]
pub fn ActivityTimeline(
    snapshot: Shared<ActivityStatsSnapshot>,
    session_events: Option<Rows<SessionEvent>>,
    poll_now: f64,
) -> Element {
    let watchdog = pick_watchdog(&snapshot);
    let height = TIMELINE_HEIGHT_PX + AXIS_HEIGHT_PX;
    rsx! {
        div { class: "space-y-1.5 pt-1.5",
            div { class: "flex items-center justify-between gap-2",
                span {
                    class: "text-[10px] uppercase tracking-wider font-medium text-fg-faint",
                    title: "Lifetime tally of recovery / compensation events the engine fired without flipping the activity pill (watchdog hatches and force-thinking / force-idle paths). All zeros = clean session.",
                    "Recoveries"
                }
            }
            div { class: "flex flex-wrap gap-1.5",
                for (label, count) in counters(&snapshot.compensation_counters) {
                    span {
                        key: "{label}",
                        class: if count.get() > 0.0 {
                            "inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10px] font-mono border-edge bg-surface-raised text-fg-secondary"
                        } else {
                            "inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10px] font-mono border-edge-faint bg-surface text-fg-disabled"
                        },
                        title: if count.get() > 0.0 {
                            format!("{label} fired {count} time{} this session", plural(count))
                        } else {
                            format!("{label} - no firings yet")
                        },
                        {label}
                        span { class: "tabular-nums", "×" "{count}" }
                    }
                }
            }
            div { class: "flex", height: "{height}px",
                div {
                    class: "flex flex-col font-mono text-[10px] text-fg-faint shrink-0",
                    width: "{GUTTER_WIDTH_PX}px",
                    padding_right: "4px",
                    for (index, label) in ["state", "events", "pty", "timer"].into_iter().enumerate() {
                        {
                            let is_muted = label == "timer" && watchdog.is_none();
                            rsx! {
                                div {
                                    key: "{label}",
                                    class: if is_muted {
                                        "flex items-center justify-end text-fg-disabled italic"
                                    } else {
                                        "flex items-center justify-end "
                                    },
                                    height: "{TRACK_HEIGHT_PX}px",
                                    margin_top: if index == 0 { "0".to_owned() } else { format!("{TRACK_GAP_PX}px") },
                                    title: is_muted.then_some("No watchdog active (multi-holder thinking, idle, or permission). Single-holder thinking states arm one of the timer:* watchdogs and draw a deadline line on this row."),
                                    {label}
                                }
                            }
                        }
                    }
                    div { height: "{AXIS_HEIGHT_PX}px" }
                }
                div { class: "relative flex-1 min-w-0",
                    Drawing { snapshot, events: session_events, now: poll_now }
                    div {
                        class: "absolute left-0 right-0 font-mono text-[10px] text-fg-faint pointer-events-none",
                        top: "{TIMELINE_HEIGHT_PX}px",
                        height: "{AXIS_HEIGHT_PX}px",
                        for before in AXIS_TICKS {
                            span {
                                key: "axis-{before}",
                                class: "absolute",
                                left: "{(1.0 - f64::from(before) / 120.0) * 100.0}%",
                                transform: match before {
                                    0 => "translateX(-100%)",
                                    120 => "none",
                                    _ => "translateX(-50%)",
                                },
                                top: "0",
                                if before == 0 {
                                    "now"
                                } else {
                                    "-{before}s"
                                }
                            }
                        }
                    }
                }
            }
            div { class: "text-[10px] font-mono text-fg-disabled",
                "active timer:"
                " "
                if let Some(watchdog) = watchdog {
                    span { color: TIMER_COLOR, {watchdog.short_label} }
                } else {
                    span { class: "italic", "none (no single-holder thinking)" }
                }
            }
        }
    }
}
