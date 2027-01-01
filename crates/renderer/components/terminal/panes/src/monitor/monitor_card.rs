//! One session in the monitor's cards and list.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::browser::command_terminal_browser_owner;
use kangentic_shared_types::{MonitorSessionRow, MonitorStateBucket, Number, SessionStatus};
use kangentic_ui_board::activity::activity_cell_content::ActivityCellContent;
use kangentic_ui_board::activity::activity_reason_text::format_activity_reason_text;
use kangentic_ui_board::activity::activity_reason_tooltip::activity_reason_icon;
use kangentic_ui_board::activity::agent_wait::is_stopped_reason;
use kangentic_ui_board::card::automations_disabled_strip::{
    AutomationsDisabledCardStrip, AutomationsDisabledGlyph, automations_paused_text,
};
use kangentic_ui_board::card::card_message_trail::{
    CardMessageTrail, ExcerptLines, TRAIL_WELL_CLASS, excerpt_lines_for, trail_mode_for,
};
use kangentic_ui_board::card::card_strip::{CardDensity, CardStrip, card_strip_bleed_class};
use kangentic_ui_board::card::context_usage_footer::ContextUsageFooter;
use kangentic_ui_board::card::task_card_view::{
    BrowserAliveGlobe, BrowserHost, NoModelFooter, PendingFooter, PendingFooterState, TicketNumber,
    task_card_frame_class, use_live_telemetry_unsupported,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::backlog::priority_badge::{PriorityBadge, PriorityBadgeVariant};
use kangentic_ui_common::backlog::task_pills::TaskPills;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::badges::pr_link::PrLink;
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::overlays::context_menu_placement::Pointer;
use kangentic_ui_common::page::{WebEvent, is_within, stop, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, GIT_BRANCH};
use kangentic_ui_stores_board::screen::{SESSIONS, use_shown};
use kangentic_ui_utils_text::strip_markdown::strip_markdown;

use crate::context_bar::elapsed_time::ElapsedTime;
use crate::monitor::monitor_view_model::{
    MonitorRow, MonitorSlotKind, bucket_of, monitor_activity_mark, monitor_slot_kind, needs_user,
};
use crate::monitor::use_monitor_activity_line::use_monitor_activity_line;
use crate::terminals_page::use_terminals_page;

/// Where a [`StateGlyph`] is. A row of the list also says that a session is paused, which a card has in its footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GlyphVariant {
    Card,
    Row,
}

fn reason_text(row: &MonitorSessionRow) -> String {
    let page = use_terminals_page();
    let reason = row.activity_reason.as_ref();
    reason.map_or_else(String::new, |reason| {
        format_activity_reason_text(reason, &page.others.local_time())
    })
}

/// The glyph, and the name it has.
fn state_glyph_content(
    row: &MonitorSessionRow,
    variant: GlyphVariant,
    reason_text: &str,
) -> Option<(Element, String)> {
    let bucket = bucket_of(row);
    match bucket {
        MonitorStateBucket::NeedsYou | MonitorStateBucket::Working => {
            let needs_you = bucket == MonitorStateBucket::NeedsYou;
            let name = match (reason_text, needs_you) {
                ("", true) => t!("Needs you"),
                ("", false) => t!("Working"),
                (reason, _) => reason.to_owned(),
            };
            let glyph = rsx! {
                ActivityMark {
                    mark: monitor_activity_mark(row, needs_you),
                    size: 16.0,
                    class: if needs_you { "text-attention" } else { "text-active" },
                    label: name.clone(),
                }
            };
            Some((glyph, name))
        }
        MonitorStateBucket::Finished => {
            let name = t!("Finished");
            let glyph = rsx! {
                Icon { icon: CHECK, size: 14.0, class: "text-fg-disabled", "aria-label": name.clone() }
            };
            Some((glyph, name))
        }
        MonitorStateBucket::Idle if variant == GlyphVariant::Card => None,
        MonitorStateBucket::Idle => {
            let name = if row.status == SessionStatus::Queued {
                t!("Waiting to start")
            } else {
                t!("Paused", context: "Agent status")
            };
            let glyph = rsx! {
                ActivityMark {
                    mark: ActivityMarkName::AgentPaused,
                    size: 16.0,
                    class: "text-fg-faint",
                    label: name.clone(),
                }
            };
            Some((glyph, name))
        }
    }
}

#[component]
fn StateGlyph(row: MonitorRow, variant: GlyphVariant) -> Element {
    let reason_text = reason_text(&row);
    let Some((glyph, name)) = state_glyph_content(&row, variant, &reason_text) else {
        return VNode::empty();
    };
    if variant == GlyphVariant::Row {
        return rsx! {
            IconSlot { size: 16.0, class: "shrink-0", {glyph} }
        };
    }
    rsx! {
        CardStateTip { row, reason_text, name, {glyph} }
    }
}

/// The glyph of a card with what its session does in a tip. The list has that in words beside it.
#[component]
fn CardStateTip(row: MonitorRow, reason_text: String, name: String, children: Element) -> Element {
    let (line, _) = use_monitor_activity_line(&row);
    let reason = row.activity_reason.as_ref();
    let label = if is_stopped_reason(reason) {
        String::new()
    } else if reason.is_some() {
        reason_text
    } else {
        line.tip_text
    };
    rsx! {
        Tooltip {
            describe: label != name,
            label,
            icon: reason.map(activity_reason_icon),
            draw: move |tip: Vec<Attribute>| rsx! {
                IconSlot { size: 16.0, class: "shrink-0", attributes: tip, {children.clone()} }
            },
        }
    }
}

/// The last lines of the session's terminal.
#[component]
fn OutputPeek(lines: Vec<String>, rows: ExcerptLines) -> Element {
    if lines.is_empty() {
        return VNode::empty();
    }
    let first = lines.len().saturating_sub(rows.count());
    rsx! {
        div {
            class: "mt-1 {TRAIL_WELL_CLASS} text-fg-muted select-text",
            "data-testid": "monitor-card-peek",
            "data-rows": "{rows.count()}",
            div { class: "overflow-hidden {rows.trail_height_class()}",
                for (index , line) in lines.into_iter().skip(first).enumerate() {
                    div { key: "{index}", class: "whitespace-pre overflow-hidden text-ellipsis", "{line}" }
                }
            }
        }
    }
}

/// What a press on a card or a row does: the two components have the same.
#[component]
fn CardFrame(
    row: MonitorRow,
    #[props(into)] class: String,
    dense: bool,
    onopen: EventHandler<MonitorRow>,
    oncontextmenu: Option<EventHandler<(MonitorRow, Pointer)>>,
    children: Element,
) -> Element {
    let card = use_element_ref();
    let (clicked, entered, pressed) = (row.clone(), row.clone(), row.clone());
    let within = card.clone();
    rsx! {
        div {
            onmounted: move |event| card.keep(&event),
            role: "button",
            tabindex: "0",
            onclick: move |_| onopen.call(clicked.clone()),
            onkeydown: move |event| {
                if event.key() == Key::Enter {
                    onopen.call(entered.clone());
                }
            },
            oncontextmenu: move |event| {
                let Some(oncontextmenu) = oncontextmenu else {
                    return;
                };
                // A popover of the card is elsewhere in the page, and its presses come here too.
                let is_own = event
                    .web()
                    .zip(within.get())
                    .is_some_and(|(event, card)| is_within(&event, &card));
                if !is_own {
                    return;
                }
                event.prevent_default();
                stop(&event);
                let at = event.client_coordinates();
                oncontextmenu.call((pressed.clone(), Pointer { x: at.x, y: at.y }));
            },
            class,
            "data-testid": "monitor-card",
            "data-dense": if dense { "true" },
            "data-session-id": row.session_id.clone(),
            "data-project-id": row.project_id.clone(),
            {children}
        }
    }
}

fn workflow_label(row: &MonitorSessionRow, test_id: &'static str, class: &'static str) -> Element {
    let page = use_terminals_page();
    let Some(workflow) = &row.workflow else {
        return VNode::empty();
    };
    let glyph = page.others.workflow_glyph(workflow.color_slot);
    page.terminals()
        .workflow_strip_label(glyph, &workflow.title, class, test_id)
}

/// The strips on top of a card: which project it is of, its workflow and where on its board it stands.
#[component]
fn MonitorCardStrips(row: MonitorRow, density: CardDensity) -> Element {
    let page = use_terminals_page();
    let others = page.terminals();
    let project = others.project_strip_label(&row.project_name, "monitor-card-project");
    let branch = row.command_terminal_branch.as_deref();
    let branch = branch.filter(|branch| !branch.is_empty()).map(|branch| {
        let icon = rsx! {
            Icon { icon: GIT_BRANCH, size: 11.0 }
        };
        others.workflow_strip_label(icon, branch, "gap-1 text-fg-muted", "monitor-card-branch")
    });
    rsx! {
        div { class: card_strip_bleed_class(&density),
            if row.automations_disabled {
                AutomationsDisabledCardStrip { test_id: "monitor-card-automations-disabled" }
            }
            CardStrip { "data-testid": "monitor-card-strip",
                span { class: "flex items-center gap-2.5 min-w-0",
                    if row.is_command_terminal {
                        span { class: "inline-flex items-center gap-1.5 min-w-0",
                            {project}
                            if let Some(branch) = branch {
                                span { class: "text-xs text-fg-disabled shrink-0", "/" }
                                {branch}
                            }
                        }
                    } else {
                        {project}
                        {workflow_label(&row, "monitor-card-workflow", "gap-[5px] text-fg-muted")}
                    }
                }
                if let Some(track) = &row.track {
                    {others.workflow_step_track(track)}
                }
            }
        }
    }
}

/// The right end of a row of the list, with what a card has in its strips.
#[component]
fn MonitorRowSlice(row: MonitorRow) -> Element {
    let page = use_terminals_page();
    let track = row
        .track
        .as_ref()
        .map(|track| page.terminals().workflow_step_track(track));
    rsx! {
        if row.automations_disabled {
            AutomationsPausedSlice {}
        }
        if row.workflow.is_some() {
            span {
                class: "shrink-0 flex items-center px-2.5 border-l border-edge bg-surface/30 text-xs text-fg-muted whitespace-nowrap gap-2.5",
                "data-testid": "monitor-row-workflow",
                {workflow_label(&row, "monitor-row-workflow-name", "gap-[5px] text-fg-muted max-w-[22ch]")}
                {track}
            }
        }
    }
}

#[component]
fn AutomationsPausedSlice() -> Element {
    let text = automations_paused_text();
    rsx! {
        Tooltip {
            label: text.tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "shrink-0 flex items-center px-2.5 border-l border-edge bg-surface/30 text-xs text-fg-muted whitespace-nowrap gap-[5px]",
                    "data-testid": "monitor-row-automations-disabled",
                    ..tip,
                    AutomationsDisabledGlyph {}
                    span { {text.label.clone()} }
                }
            },
        }
    }
}

#[component]
fn MonitorDenseCard(
    row: MonitorRow,
    onopen: EventHandler<MonitorRow>,
    oncontextmenu: Option<EventHandler<(MonitorRow, Pointer)>>,
    hide_project: bool,
) -> Element {
    let page = use_terminals_page();
    let (line, time) = use_monitor_activity_line(&row);
    let show_task_numbers = use_store(page.configs.store(), |state| state.config.show_task_numbers);
    let title = row.task_title.clone();
    rsx! {
        CardFrame {
            row: row.clone(),
            class: "border border-edge rounded-md bg-surface-raised min-w-0 flex items-stretch overflow-hidden hover:border-edge-input transition-colors cursor-pointer select-none text-left",
            dense: true,
            onopen,
            oncontextmenu,
            div { class: "flex-1 min-w-0 px-2.5 py-1.5 flex items-center gap-2",
                StateGlyph { row: row.clone(), variant: GlyphVariant::Row }
                if !hide_project {
                    span { class: "text-[11px] text-fg-muted truncate shrink-0 max-w-[18ch]", "{row.project_name}" }
                }
                Tooltip {
                    label: title.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "text-sm text-fg font-medium truncate min-w-0", ..tip, "{title}" }
                    },
                }
                if let Some(display_id) = row.display_id.filter(|_| show_task_numbers) {
                    TicketNumber { display_id, test_id: "monitor-row-display-id", class: "select-text" }
                }
                span { class: "flex-1" }
                span { class: "inline-flex items-center gap-2 min-w-0", "data-testid": "monitor-row-activity",
                    span { class: "text-xs min-w-0 max-w-[36ch]",
                        ActivityCellContent { line, now: time.now, show_mark: false }
                    }
                    if row.status != SessionStatus::Exited {
                        ElapsedTime {
                            started_at: row.started_at.clone(),
                            class: "shrink-0 tabular-nums text-[11px] text-fg-faint",
                        }
                    }
                }
            }
            MonitorRowSlice { row }
        }
    }
}

#[component]
fn MonitorCardFooter(row: MonitorRow, divider: bool) -> Element {
    let live_telemetry_unsupported = use_live_telemetry_unsupported(row.agent_name.as_deref());
    let pending = match row.status {
        SessionStatus::Queued => Some(PendingFooterState::Queued {
            session_id: Some(row.session_id.clone()),
        }),
        SessionStatus::Suspended => Some(PendingFooterState::Paused {
            start_blocked_reason: row.start_blocked_reason.clone(),
            suspended_by: row.suspended_by.clone(),
        }),
        SessionStatus::Running | SessionStatus::Exited => None,
    };
    if let Some(state) = pending {
        return rsx! {
            PendingFooter { state, divider, test_id: "monitor-card-status" }
        };
    }
    if row.status == SessionStatus::Running && row.start_slow == Some(true) {
        return rsx! {
            PendingFooter {
                state: PendingFooterState::Starting,
                divider,
                test_id: "monitor-card-usage",
            }
        };
    }
    if row.status == SessionStatus::Running && !row.model_reported {
        return rsx! {
            NoModelFooter {
                live_telemetry_unsupported,
                resuming: false,
                divider,
                test_id: "monitor-card-usage",
            }
        };
    }
    rsx! {
        ContextUsageFooter {
            model_name: row.model_display_name.clone().unwrap_or_else(|| "-".to_owned()),
            percent: row.context_percent.map_or(0.0, Number::get),
            occupancy_known: row.context_percent.is_some(),
            unknown_label: "-",
            test_id: "monitor-card-usage",
            divider,
        }
    }
}

/// What a card reads from the settings.
#[derive(Clone, PartialEq)]
struct CardSettings {
    density: CardDensity,
    trail_mode: Option<kangentic_ui_board::card::card_message_trail::TrailMode>,
    show_task_numbers: bool,
    show_priority: bool,
    show_labels: bool,
    show_pull_requests: bool,
}

/// The 0 of a task with no priority shows no badge.
fn shown_priority(priority: Number) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a priority is a small whole number"
    )]
    let priority = priority.get() as i64;
    priority
}

#[component]
fn MonitorFullCard(
    row: MonitorRow,
    label_colors: Rc<IndexMap<String, String>>,
    onopen: EventHandler<MonitorRow>,
    oncontextmenu: Option<EventHandler<(MonitorRow, Pointer)>>,
) -> Element {
    let page = use_terminals_page();
    let settings = use_store(page.configs.store(), |state| CardSettings {
        density: state.config.card_density.clone(),
        trail_mode: trail_mode_for(&state.config.card_preview),
        show_task_numbers: state.config.show_task_numbers,
        show_priority: state.config.show_task_priority,
        show_labels: state.config.show_task_labels,
        show_pull_requests: state.config.show_task_pull_requests,
    });
    let message_trail = use_shown(&SESSIONS, row.session_id.clone(), |state, session_id| {
        state.session_message_trails.get(session_id).cloned()
    });
    let browser_crash = use_shown(&SESSIONS, row.clone(), |state, row| {
        if !row.is_command_terminal {
            return state.browser_crashed_tasks.get(&row.task_id).copied();
        }
        let session = state.session_by_task_id.get(&row.task_id)?;
        let slot = session.command_terminal_slot.as_ref()?.as_ref()?;
        let owner = command_terminal_browser_owner(&row.project_id, slot);
        state
            .browser_crashed_tasks
            .get(&owner)
            .copied()
            .filter(|_| !slot.is_empty())
    });
    let is_compact =
        settings.density.known() == Some(kangentic_shared_types::AppConfigCardDensity::Compact);
    let lines = excerpt_lines_for(&settings.density);
    let trail = message_trail.filter(|trail| !trail.is_empty());
    let slot = monitor_slot_kind(&row, settings.trail_mode.is_some(), trail.is_some());
    let priority = if settings.show_priority {
        shown_priority(row.priority)
    } else {
        0
    };
    let has_label_row = settings.show_labels && !row.labels.is_empty();
    let title = row.task_title.clone();
    let pull_request = row
        .pr_url
        .clone()
        .filter(|url| !is_compact && settings.show_pull_requests && !url.is_empty());
    let excerpt = match (slot, settings.trail_mode, trail) {
        (MonitorSlotKind::Trail, Some(mode), Some(entries)) => rsx! {
            div { class: "mt-1 select-text",
                CardMessageTrail {
                    entries,
                    lines,
                    mode,
                    line_class: "text-fg-muted",
                    terminal: true,
                    test_id: "monitor-card-trail",
                }
            }
        },
        (MonitorSlotKind::Description, ..) => rsx! {
            div {
                class: "text-xs text-fg-faint mt-1 {lines.clamp_class()}",
                "data-testid": "monitor-card-description",
                "data-lines": "{lines.count()}",
                {strip_markdown(row.description.as_deref().unwrap_or_default())}
            }
        },
        _ => rsx! {
            OutputPeek { lines: row.output_peek.clone(), rows: lines }
        },
    };
    let frame = task_card_frame_class(false, needs_user(&row), &settings.density);
    rsx! {
        CardFrame {
            row: row.clone(),
            class: "{frame} min-w-0 flex flex-col cursor-pointer select-none transition-colors text-left",
            dense: false,
            onopen,
            oncontextmenu,
            MonitorCardStrips { row: row.clone(), density: settings.density.clone() }
            div { class: "flex items-center gap-1.5",
                StateGlyph { row: row.clone(), variant: GlyphVariant::Card }
                Tooltip {
                    label: title.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        div {
                            class: "text-sm text-fg font-medium truncate flex-1 min-w-0",
                            "data-testid": "monitor-card-title",
                            ..tip,
                            "{title}"
                        }
                    },
                }
                if let Some(display_id) = row.display_id.filter(|_| settings.show_task_numbers) {
                    TicketNumber { display_id, test_id: "monitor-card-display-id", class: "select-text" }
                }
                if priority != 0 {
                    PriorityBadge { priority, variant: PriorityBadgeVariant::Inline }
                }
                if row.browser_running {
                    BrowserAliveGlobe {
                        test_id: "monitor-card-browser-alive",
                        crash: browser_crash,
                        host: if row.is_command_terminal { BrowserHost::Terminal } else { BrowserHost::Task },
                    }
                }
            }
            if let Some(pr_url) = pull_request {
                div { class: "flex items-center gap-2 mt-1.5",
                    PrLink {
                        pr_url,
                        pr_number: row.pr_number,
                        pr_state: row.pr_state.clone(),
                        pr_merge_readiness: row.pr_merge_readiness.clone(),
                        test_id: "monitor-card-pr-link",
                    }
                }
            }
            {excerpt}
            if has_label_row {
                div { class: "mt-1.5",
                    TaskPills { labels: row.labels.clone(), label_colors: IndexMap::clone(&label_colors) }
                }
            }
            div { class: "flex-1" }
            if !is_compact {
                MonitorCardFooter { row, divider: slot != MonitorSlotKind::Trail || has_label_row }
            }
        }
    }
}

/// `dense` is a row of the list. `hide_project` is only for that: its group already says the project.
#[component]
pub fn MonitorCard(
    row: MonitorRow,
    label_colors: Rc<IndexMap<String, String>>,
    #[props(default)] dense: bool,
    onopen: EventHandler<MonitorRow>,
    oncontextmenu: Option<EventHandler<(MonitorRow, Pointer)>>,
    #[props(default)] hide_project: bool,
) -> Element {
    if dense {
        rsx! {
            MonitorDenseCard { row, onopen, oncontextmenu, hide_project }
        }
    } else {
        rsx! {
            MonitorFullCard { row, label_colors, onopen, oncontextmenu }
        }
    }
}
