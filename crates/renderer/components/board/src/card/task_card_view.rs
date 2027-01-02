//! What a task's card shows, and the facts it shows them from.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_content::automations::manifest::can_task_run_automations;
use kangentic_shared_domain::pop_out::task_detail_pop_out_key;
use kangentic_shared_domain::sessions::is_context_occupancy_known;
use kangentic_shared_types::{
    ActivityReason, AgentLiveTelemetryUnsupported, AppConfigCardDensity,
    AssistantMessageTrailEntry, BrowserCrashKind, Number, OrUnknown, SessionDisplayState,
    StartBlockedReason, SuspendedBy, Task,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::backlog::priority_badge::{PriorityBadge, PriorityBadgeVariant};
use kangentic_ui_common::backlog::task_pills::{TaskPills, TaskPillsSize};
use kangentic_ui_common::badges::pr_link::{PrCardRow, PrLink, PrLinkVariant};
use kangentic_ui_common::issue_links::issue_chip::{IssueChip, IssueChipVariant};
use kangentic_ui_common::issue_links::issue_links_focus::open_issue_links_editor;
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_hooks::reactive::{use_followed, use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CIRCLE_EXCLAMATION_POINT, CIRCLE_PAUSE, CLOCK, GLOBE, LOADER_CIRCLE, PAPERCLIP,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{SESSIONS, use_shown};
use kangentic_ui_stores_board::sessions::{
    SessionState, shown_activity_session_id, working_design_agent_id,
};
use kangentic_ui_utils_board::board::task_progress::{TaskProgressInputs, get_task_progress};
use kangentic_ui_utils_board::format::format_tokens::context_window_display_percent;
use kangentic_ui_utils_text::strip_markdown::strip_markdown;

use crate::activity::agent_wait::{CardTitleMark, TitleRowMark, card_title_mark, title_row_mark};
use crate::activity::use_activity_reason_tip::use_activity_reason_tip;
use crate::board_page::{BoardPage, use_board_page};
use crate::card::automations_disabled_strip::AutomationsDisabledStrip;
use crate::card::card_message_trail::{
    CardMessageTrail, ExcerptLines, TrailMode, excerpt_lines_for, trail_mode_for,
};
use crate::card::card_strip::CardDensity;
use crate::card::context_usage_footer::ContextUsageFooter;

/// The line under a card.
#[component]
pub fn CardStatusBar(
    children: Element,
    #[props(into)] test_id: String,
    #[props(default)] tip: Option<String>,
    #[props(default = true)] divider: bool,
    #[props(default = "text-fg-faint")] tone_class: &'static str,
) -> Element {
    rsx! {
        div {
            class: if divider { "mt-2 pt-2 border-t border-edge" } else { "mt-2" },
            "data-testid": test_id,
            div { class: "flex items-center justify-between",
                Tooltip {
                    label: tip.unwrap_or_default(),
                    describe: false,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "text-xs {tone_class} flex items-center gap-1 min-w-0", ..tip, {children.clone()} }
                    },
                }
            }
        }
    }
}

struct QueuedStatus {
    label: String,
    tip: Option<String>,
}

fn use_queued_status(session_id: Option<&str>) -> QueuedStatus {
    let Some(place) = use_board_page().others.use_queue_place(session_id) else {
        return QueuedStatus {
            label: t!("Queued..."),
            tip: None,
        };
    };
    let ahead = place.position.get() - 1.0;
    let label = if ahead == 0.0 {
        t!("Next in line...")
    } else {
        t!(
            "{ahead, plural, one {# task ahead...} other {# tasks ahead...}}",
            ahead = ahead
        )
    };
    let tip = match place.column_name {
        None => t!("Waiting for a free agent slot."),
        Some(column_name) => t!(
            "Waiting for a slot in {columnName}.",
            columnName = column_name
        ),
    };
    QueuedStatus {
        label,
        tip: Some(tip),
    }
}

#[component]
fn QueuedFooter(session_id: Option<String>, divider: bool, test_id: Option<String>) -> Element {
    let QueuedStatus { label, tip } = use_queued_status(session_id.as_deref());
    rsx! {
        CardStatusBar { test_id: test_id.unwrap_or_else(|| "status-bar".to_owned()), divider, tip,
            Icon { icon: CLOCK, size: 12.0, class: "shrink-0" }
            span { class: "truncate", {label} }
        }
    }
}

#[component]
fn QueuedCompactLine(session_id: Option<String>) -> Element {
    let QueuedStatus { label, tip } = use_queued_status(session_id.as_deref());
    rsx! {
        Tooltip {
            label: tip.unwrap_or_default(),
            describe: false,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "text-xs text-fg-faint mt-1 flex items-center gap-1 min-w-0",
                    "data-testid": "task-card-queued-line",
                    ..tip,
                    Icon { icon: CLOCK, size: 12.0, class: "shrink-0" }
                    span { class: "truncate", {label.clone()} }
                }
            },
        }
    }
}

struct StartBlockedCopy {
    label: String,
    tip: String,
}

fn start_blocked_copy(reason: StartBlockedReason) -> StartBlockedCopy {
    let (label, tip) = match reason {
        StartBlockedReason::WorktreeMissing => (
            t!("Worktree missing"),
            t!("Its worktree folder is gone. Resume makes it again from the branch."),
        ),
        StartBlockedReason::WorktreeTaken => (
            t!("Worktree taken"),
            t!("Its folder on the host isn't this task's. Resume says what to do."),
        ),
        StartBlockedReason::FolderMissing => (
            t!("Folder missing"),
            t!("The folder this agent starts in is gone."),
        ),
        StartBlockedReason::NeverStarted => (
            t!("Didn't start"),
            t!("The agent never reported that it started."),
        ),
        StartBlockedReason::SpawnFailed => (
            t!("Didn't start"),
            t!("The terminal could not start. Its window shows why."),
        ),
        StartBlockedReason::PromptTooLong => (
            t!("Didn't start"),
            t!("Its prompt is too long for this agent to start with."),
        ),
        StartBlockedReason::ShimUnreadable => (
            t!("Didn't start"),
            t!("Its launcher could not be read, so it could not start safely from this shell."),
        ),
        StartBlockedReason::HostTerminalLive => (
            t!("Didn't start"),
            t!("A terminal for this task is still running on its host."),
        ),
    };
    StartBlockedCopy { label, tip }
}

#[component]
fn StartBlockedFooter(
    reason: StartBlockedReason,
    divider: bool,
    test_id: Option<String>,
) -> Element {
    let StartBlockedCopy { label, tip } = start_blocked_copy(reason);
    rsx! {
        CardStatusBar {
            test_id: test_id.unwrap_or_else(|| "status-bar".to_owned()),
            divider,
            tip,
            tone_class: "text-warning",
            Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 12.0, class: "shrink-0" }
            span { class: "truncate", {label} }
        }
    }
}

#[component]
fn StartBlockedCompactLine(reason: StartBlockedReason) -> Element {
    let StartBlockedCopy { label, tip } = start_blocked_copy(reason);
    rsx! {
        Tooltip {
            label: tip,
            describe: false,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "text-xs text-warning mt-1 flex items-center gap-1 min-w-0",
                    "data-testid": "task-card-start-blocked-line",
                    ..tip,
                    Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 12.0, class: "shrink-0" }
                    span { class: "truncate", {label.clone()} }
                }
            },
        }
    }
}

#[component]
pub fn WorkflowWaitingBar(#[props(into)] label: String, paused: bool) -> Element {
    rsx! {
        CardStatusBar { test_id: "workflow-status-bar", tip: label.clone(),
            if paused {
                Icon { icon: CIRCLE_PAUSE, size: 12.0, class: "shrink-0" }
            } else {
                Icon { icon: LOADER_CIRCLE, size: 12.0, class: "shrink-0" }
            }
            span { class: "truncate", {label} }
        }
    }
}

/// `TaskCardViewModel`
#[derive(Debug, Clone, PartialEq)]
pub struct TaskCardViewModel {
    pub session_id: Option<String>,
    /// Its terminal is the one that shows, or its window is a window of its own.
    pub is_highlighted: bool,
    pub is_resuming: bool,
    /// Its shell is slow to run the agent's command, so the footer says that it starts.
    pub is_start_slow: bool,
    pub activity_reason: Option<Shared<ActivityReason>>,
    pub display_state: SessionDisplayState,
    pub browser_alive: bool,
    pub browser_crash: Option<BrowserCrashKind>,
    pub title_mark: TitleRowMark,
    pub shown_trail: Option<Shared<Vec<AssistantMessageTrailEntry>>>,
    pub trail_mode: Option<TrailMode>,
    pub label_colors: Rc<IndexMap<String, String>>,
    pub shown_labels: Vec<String>,
    pub shown_priority: i64,
    pub show_artifacts: bool,
    pub show_issues: bool,
    pub show_pull_request: bool,
    /// The time the card was drawn first since the task was finished. Its age counts to there.
    pub archived_age_at: f64,
    pub card_density: CardDensity,
    pub show_task_numbers: bool,
    pub live_telemetry_unsupported: Option<AgentLiveTelemetryUnsupported>,
}

impl TaskCardViewModel {
    /// The trail and how it shows, when the card shows one.
    fn trail(&self) -> Option<(Shared<Vec<AssistantMessageTrailEntry>>, TrailMode)> {
        Some((self.shown_trail.clone()?, self.trail_mode?))
    }
}

/// `useLiveTelemetryUnsupported`
#[must_use]
pub fn use_live_telemetry_unsupported(
    agent_name: Option<&str>,
) -> Option<AgentLiveTelemetryUnsupported> {
    let agent_name = agent_name.filter(|name| !name.is_empty());
    let agent_name = agent_name.map(str::to_owned);
    // Not the list: each change of project loads an equal one, and every card of the board would be drawn again for it.
    use_store(use_board_page().configs.store(), move |state| {
        let agent_name = agent_name.as_deref()?;
        let mut agents = state.agent_list.iter();
        let agent = agents.find(|agent| agent.name == agent_name)?;
        agent.live_telemetry_unsupported.clone()
    })
}

/// What a card reads from the sessions.
#[derive(Clone, PartialEq)]
struct SessionFacts {
    session_id: Option<String>,
    is_active_session: bool,
    is_resuming: bool,
    is_start_slow: bool,
    activity_reason: Option<Shared<ActivityReason>>,
    design_agent_works: bool,
    message_trail: Option<Shared<Vec<AssistantMessageTrailEntry>>>,
    display_state: SessionDisplayState,
    browser_alive: bool,
    browser_crash: Option<BrowserCrashKind>,
}

fn session_facts(state: &SessionState, task_id: &str) -> SessionFacts {
    let session = state.session_by_task_id.get(task_id);
    let session_id = session.map(|session| session.id.as_str());
    let shown_id = shown_activity_session_id(state, task_id, session_id);
    let of_session = session_id.filter(|id| !id.is_empty());
    SessionFacts {
        is_active_session: of_session.is_some() && of_session == state.active_session_id.as_deref(),
        is_resuming: session.is_some_and(|session| session.resuming),
        is_start_slow: session.is_some_and(|session| session.start_slow == Some(true)),
        activity_reason: shown_id.and_then(|id| state.session_activity_reason.get(id).cloned()),
        design_agent_works: working_design_agent_id(state, task_id).is_some(),
        message_trail: of_session.and_then(|id| state.session_message_trails.get(id).cloned()),
        display_state: get_task_progress(TaskProgressInputs {
            session: session.map(|session| &**session),
            usage: of_session.and_then(|id| state.session_usage.get(id).map(|usage| &**usage)),
            activity: shown_id.and_then(|id| state.session_activity.get(id).copied()),
            spawn_progress_label: state.spawn_progress.get(task_id).map(String::as_str),
        }),
        browser_alive: state.browser_guest_tasks.contains_key(task_id)
            || state.browser_offscreen_tasks.contains(task_id),
        browser_crash: state.browser_crashed_tasks.get(task_id).copied(),
        session_id: session_id.map(str::to_owned),
    }
}

/// What a card reads from the settings.
#[derive(Clone, PartialEq)]
struct CardSettings {
    label_colors: Rc<IndexMap<String, String>>,
    show_priority: bool,
    show_labels: bool,
    show_artifacts: bool,
    show_issues: bool,
    show_pull_request: bool,
    card_density: CardDensity,
    show_task_numbers: bool,
    trail_mode: Option<TrailMode>,
}

/// `useTaskPoppedOut`. It reads the answer and not the project, so another project that opens draws no card again for it.
fn use_task_popped_out(page: &BoardPage, task_id: &str) -> bool {
    let (projects, pop_outs) = (page.projects.store().clone(), page.pop_outs.store().clone());
    let task_id = task_id.to_owned();
    use_followed(
        |changed| {
            let project_changed = Rc::clone(&changed);
            vec![
                page.projects
                    .store()
                    .subscribe(move |_, _| project_changed()),
                page.pop_outs.store().subscribe(move |_, _| changed()),
            ]
        },
        move || {
            let projects = projects.get();
            projects.current_project.as_ref().is_some_and(|project| {
                let key = task_detail_pop_out_key(&project.id, &task_id);
                pop_outs.get().open_instance_keys.contains(&key)
            })
        },
    )
}

/// `useTaskCardViewModel`
#[must_use]
pub fn use_task_card_view_model(task: &Task) -> TaskCardViewModel {
    let page = use_board_page();
    let facts = use_shown(&SESSIONS, task.id.clone(), |state, task_id| {
        session_facts(state, task_id)
    });
    let settings = use_store(page.configs.store(), |state| CardSettings {
        label_colors: Rc::new(state.config.backlog.label_colors.clone()),
        show_priority: state.config.show_task_priority,
        show_labels: state.config.show_task_labels,
        show_artifacts: state.config.show_task_artifacts,
        show_issues: state.config.show_task_issues,
        show_pull_request: state.config.show_task_pull_requests,
        card_density: state.config.card_density.clone(),
        show_task_numbers: state.config.show_task_numbers,
        trail_mode: trail_mode_for(&state.config.card_preview),
    });
    let popped_out = use_task_popped_out(&page, &task.id);
    let own_agent = task.agent.clone();
    let agent_name = use_store(page.projects.store(), move |state| {
        let project = state.current_project.as_ref();
        let of_project = || project.map(|project| project.default_agent.clone());
        own_agent.clone().or_else(of_project)
    });
    let live_telemetry_unsupported = use_live_telemetry_unsupported(agent_name.as_deref());
    let archived_age_at = use_memo_with(task.archived_at.clone(), |_| page.others.local_time().now);

    let is_live = matches!(facts.display_state, SessionDisplayState::Running { .. });
    let title_mark = title_row_mark(
        &facts.display_state,
        facts.activity_reason.as_deref(),
        facts.design_agent_works,
    );
    TaskCardViewModel {
        is_highlighted: facts.is_active_session || popped_out,
        is_resuming: facts.is_resuming,
        is_start_slow: facts.is_start_slow,
        browser_alive: facts.browser_alive,
        browser_crash: facts.browser_crash,
        title_mark,
        shown_trail: facts
            .message_trail
            .filter(|trail| settings.trail_mode.is_some() && is_live && !trail.is_empty()),
        trail_mode: settings.trail_mode,
        label_colors: settings.label_colors,
        shown_labels: if settings.show_labels {
            task.labels.clone()
        } else {
            Vec::new()
        },
        shown_priority: if settings.show_priority {
            priority_of(task.priority)
        } else {
            0
        },
        show_artifacts: settings.show_artifacts,
        show_issues: settings.show_issues,
        show_pull_request: settings.show_pull_request,
        archived_age_at,
        card_density: settings.card_density,
        show_task_numbers: settings.show_task_numbers,
        live_telemetry_unsupported,
        session_id: facts.session_id,
        activity_reason: facts.activity_reason,
        display_state: facts.display_state,
    }
}

fn priority_of(priority: Number) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a priority is a small whole number"
    )]
    let priority = priority.get() as i64;
    priority
}

/// `taskCardFrameClass`
#[must_use]
pub fn task_card_frame_class(is_highlighted: bool, is_idle: bool, density: &CardDensity) -> String {
    let padding = if density.known() == Some(AppConfigCardDensity::Comfortable) {
        "p-3"
    } else {
        "p-2.5"
    };
    let border = if is_highlighted {
        "border-[2px] border-fg-faint/60"
    } else if is_idle {
        "border-edge/40"
    } else {
        "border-edge hover:border-edge-input"
    };
    format!("border rounded-md {padding} bg-surface-raised {border}")
}

#[component]
pub fn TicketNumber(
    display_id: Number,
    #[props(into)] test_id: String,
    #[props(default)] class: String,
) -> Element {
    ticket_number(display_id, &test_id, &class)
}

/// [`TicketNumber`] inside the component that calls it.
fn ticket_number(display_id: Number, test_id: &str, class: &str) -> Element {
    rsx! {
        span { class: "shrink-0 font-mono text-xs text-fg-muted {class}", "data-testid": test_id,
            "#"
            "{display_id}"
        }
    }
}

/// Where the browser of a [`BrowserAliveGlobe`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowserHost {
    #[default]
    Task,
    Terminal,
}

#[component]
pub fn BrowserAliveGlobe(
    #[props(into)] test_id: String,
    tip: Option<String>,
    crash: Option<BrowserCrashKind>,
    #[props(default)] host: BrowserHost,
) -> Element {
    let crash_label = crash.map(|crash| match (host, crash) {
        (BrowserHost::Terminal, BrowserCrashKind::OutOfMemory) => {
            t!("The page in this terminal's browser ran out of memory. Open the terminal to reload it.")
        }
        (BrowserHost::Terminal, BrowserCrashKind::Crashed) => {
            t!("The page in this terminal's browser crashed. Open the terminal to reload it.")
        }
        (BrowserHost::Task, BrowserCrashKind::OutOfMemory) => {
            t!("The page in this task's browser ran out of memory. Open the task to reload it.")
        }
        (BrowserHost::Task, BrowserCrashKind::Crashed) => {
            t!("The page in this task's browser crashed. Open the task to reload it.")
        }
    });
    let label = crash_label.or(tip).unwrap_or_else(|| {
        t!("Browser running for the agent. Close it from the task menu to free memory.")
    });
    let name = if crash.is_some() {
        t!("Browser page stopped")
    } else {
        t!("Browser running")
    };
    let tone = if crash.is_some() {
        "text-danger"
    } else {
        "text-active"
    };
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "{tone} shrink-0 flex",
                    "data-testid": test_id.clone(),
                    "data-crash-kind": crash.map(|crash| crash.as_str()),
                    ..tip,
                    Icon { icon: GLOBE, size: 12.0, label: name.clone() }
                }
            },
        }
    }
}

/// What a card waits for: `PendingFooterState`, with what each one shows.
#[derive(Debug, Clone, PartialEq)]
pub enum PendingFooterState {
    Starting,
    Resuming,
    Queued {
        session_id: Option<String>,
    },
    Paused {
        start_blocked_reason: Option<OrUnknown<StartBlockedReason>>,
        suspended_by: Option<OrUnknown<SuspendedBy>>,
    },
}

fn known_reason(reason: Option<&OrUnknown<StartBlockedReason>>) -> Option<StartBlockedReason> {
    reason.and_then(OrUnknown::known)
}

#[component]
pub fn PendingFooter(state: PendingFooterState, divider: bool, test_id: Option<String>) -> Element {
    let is_resuming = state == PendingFooterState::Resuming;
    match state {
        PendingFooterState::Paused {
            start_blocked_reason,
            suspended_by,
        } => {
            if let Some(reason) = known_reason(start_blocked_reason.as_ref()) {
                return rsx! {
                    StartBlockedFooter { reason, divider, test_id }
                };
            }
            let was_idle = suspended_by.and_then(|by| by.known()) == Some(SuspendedBy::Auto);
            rsx! {
                CardStatusBar { test_id: test_id.unwrap_or_else(|| "status-bar".to_owned()), divider,
                    ActivityMark { mark: ActivityMarkName::AgentPaused, size: 16.0, class: "shrink-0" }
                    span { class: "truncate",
                        if was_idle {
                            {t!("Paused while idle", context: "Agent status")}
                        } else {
                            {t!("Paused", context: "Agent status")}
                        }
                    }
                }
            }
        }
        PendingFooterState::Queued { session_id } => rsx! {
            QueuedFooter { session_id, divider, test_id }
        },
        PendingFooterState::Starting | PendingFooterState::Resuming => rsx! {
            CardStatusBar { test_id: test_id.unwrap_or_else(|| "usage-bar".to_owned()), divider,
                Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin shrink-0" }
                span { class: "truncate",
                    if is_resuming {
                        {t!("Resuming agent...")}
                    } else {
                        {t!("Starting agent...")}
                    }
                }
            }
        },
    }
}

/// The footer of a running agent that has not named its model.
#[component]
pub fn NoModelFooter(
    live_telemetry_unsupported: Option<AgentLiveTelemetryUnsupported>,
    resuming: bool,
    divider: bool,
    test_id: Option<String>,
) -> Element {
    if let Some(unsupported) = live_telemetry_unsupported {
        return rsx! {
            CardStatusBar {
                test_id: test_id.unwrap_or_else(|| "usage-bar".to_owned()),
                tip: unsupported.unavailable_title,
                divider,
                span { class: "truncate", {unsupported.unavailable_label} }
            }
        };
    }
    rsx! {
        PendingFooter { state: starting_state(resuming), divider, test_id }
    }
}

const fn starting_state(is_resuming: bool) -> PendingFooterState {
    if is_resuming {
        PendingFooterState::Resuming
    } else {
        PendingFooterState::Starting
    }
}

#[component]
pub fn TaskCardBody(
    task: Shared<Task>,
    view: TaskCardViewModel,
    density: CardDensity,
    /// For a card in a window of its own, which has the number elsewhere.
    #[props(default)]
    hide_display_id: bool,
    /// The footer while no agent has one.
    idle_footer: Option<Element>,
    #[props(default)] stalled: bool,
) -> Element {
    task_card_body(task, view, density, hide_display_id, idle_footer, stalled)
}

/// [`TaskCardBody`] inside the component that calls it. A board makes and drops hundreds of cards at once, and each
/// component of a card takes its share of that.
pub(crate) fn task_card_body(
    task: Shared<Task>,
    view: TaskCardViewModel,
    density: CardDensity,
    hide_display_id: bool,
    idle_footer: Option<Element>,
    stalled: bool,
) -> Element {
    let footer_divider = view.trail().is_none() || !view.shown_labels.is_empty();
    let is_compact = density.known() == Some(AppConfigCardDensity::Compact);
    rsx! {
        if can_task_run_automations(task.automations_disabled).is_err() {
            AutomationsDisabledStrip { density: density.clone() }
        }
        TaskCardBodyContent {
            task,
            view: view.clone(),
            density,
            hide_display_id,
            has_idle_footer: idle_footer.is_some(),
            stalled,
        }
        if !is_compact {
            {task_card_footer(view, idle_footer, footer_divider)}
        }
    }
}

#[component]
fn TitleRowActivityMark(
    title_mark: CardTitleMark,
    tone_class: &'static str,
    is_idle: bool,
    is_thinking: bool,
) -> Element {
    let tip = use_activity_reason_tip(title_mark.reason.as_ref(), is_idle, is_thinking);
    let (mark, name) = (title_mark.mark, tip.accessible_name);
    rsx! {
        Tooltip {
            label: tip.tip_text,
            icon: tip.icon,
            trigger_name: name.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                ActivityMark {
                    mark,
                    size: 16.0,
                    class: "{tone_class} shrink-0",
                    label: name.clone(),
                    attributes: tip,
                }
            },
        }
    }
}

#[component]
fn TaskCardBodyContent(
    task: Shared<Task>,
    view: TaskCardViewModel,
    density: CardDensity,
    hide_display_id: bool,
    has_idle_footer: bool,
    stalled: bool,
) -> Element {
    let outside = use_outside();
    let others = &use_board_page().others;
    let TitleRowMark {
        mark,
        is_idle,
        is_thinking,
        tone_class,
    } = view.title_mark;
    let session_mark = CardTitleMark {
        shown: is_idle || is_thinking,
        mark,
        reason: view.activity_reason.as_deref().cloned(),
    };
    let title_mark = card_title_mark(&view.display_state, stalled, session_mark);
    let is_compact = density.known() == Some(AppConfigCardDensity::Compact);
    let under_title_gap = if is_compact { "mt-1" } else { "mt-1.5" };
    let excerpt_lines = excerpt_lines_for(&density);
    let local_artifacts = task.local_artifacts.as_ref().map_or(0, Vec::len);
    let has_artifacts = view.show_artifacts && task.artifacts.len() + local_artifacts > 0;
    let has_issues = view.show_issues && !task.issue_links.is_empty();
    let pr_url = task
        .pr_url
        .clone()
        .filter(|url| view.show_pull_request && !url.is_empty());
    let pr_on_own_row = has_issues && has_artifacts && pr_url.is_some();
    let blocked = match &view.display_state {
        SessionDisplayState::Suspended {
            start_blocked_reason,
            ..
        }
        | SessionDisplayState::Exited {
            start_blocked_reason,
            ..
        } => known_reason(start_blocked_reason.as_ref()),
        _ => None,
    };
    let is_queued = view.display_state == SessionDisplayState::Queued;
    let has_no_session = view.display_state == SessionDisplayState::None;
    let excerpt = if is_compact && is_queued {
        rsx! {
            QueuedCompactLine { session_id: view.session_id.clone() }
        }
    } else if let Some(reason) = blocked.filter(|_| is_compact) {
        rsx! {
            StartBlockedCompactLine { reason }
        }
    } else if let Some((entries, mode)) = view.trail() {
        rsx! {
            div { class: under_title_gap,
                CardMessageTrail {
                    entries,
                    lines: excerpt_lines,
                    mode,
                    line_class: "text-fg-muted",
                    terminal: true,
                }
            }
        }
    } else if !task.description.is_empty() {
        let clamp = excerpt_lines.clamp_class();
        rsx! {
            div {
                class: "text-xs text-fg-faint {under_title_gap} {clamp}",
                "data-testid": "task-card-description",
                {strip_markdown(&task.description)}
            }
        }
    } else {
        VNode::empty()
    };
    let title = task.title.clone();
    let task_id = task.id.clone();
    let onedit = use_callback(move |()| open_issue_links_editor(&*outside, &task_id));
    rsx! {
        div { class: "flex items-center gap-1.5", "data-card-title-row": "true",
            if title_mark.shown {
                TitleRowActivityMark { title_mark, tone_class, is_idle, is_thinking }
            }
            Tooltip {
                label: task.title.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    div {
                        class: "text-sm text-fg font-medium truncate flex-1 min-w-0",
                        "data-testid": "task-card-title",
                        ..tip,
                        {title.clone()}
                    }
                },
            }
            if view.show_task_numbers && !hide_display_id {
                {ticket_number(task.display_id, "task-card-display-id", "")}
            }
            if view.shown_priority != 0 {
                PriorityBadge { priority: view.shown_priority, variant: PriorityBadgeVariant::Inline }
            }
            if view.browser_alive {
                BrowserAliveGlobe { test_id: "task-card-browser-alive", crash: view.browser_crash }
            }
        }
        if !is_compact && (has_artifacts || has_issues || pr_url.is_some()) {
            div {
                class: if pr_on_own_row { "flex min-w-0 items-center gap-1.5 mt-1.5 flex-wrap" } else { "flex min-w-0 items-center gap-1.5 mt-1.5" },
                "data-testid": "task-card-links",
                if has_issues {
                    IssueChip {
                        task_id: task.id.clone(),
                        issue_links: task.issue_links.clone(),
                        variant: IssueChipVariant::Card,
                        onedit: (!hide_display_id).then_some(onedit),
                        test_id: "task-card-issues",
                    }
                }
                if has_artifacts {
                    {others.artifacts_card_chip(task.clone(), "task-card-artifacts")}
                }
                if let Some(pr_url) = pr_url {
                    PrLink {
                        pr_url,
                        pr_number: task.pr_number,
                        pr_state: task.pr_state.clone(),
                        pr_merge_readiness: task.pr_merge_readiness.clone(),
                        task_id: task.id.clone(),
                        variant: PrLinkVariant::Card,
                        card_row: if pr_on_own_row { PrCardRow::Full } else { PrCardRow::Share },
                        test_id: "task-card-pr-link",
                    }
                }
            }
        }
        {excerpt}
        div { class: under_title_gap,
            if !view.shown_labels.is_empty() {
                TaskPills {
                    labels: view.shown_labels.clone(),
                    label_colors: view.label_colors.clone(),
                    size: TaskPillsSize::Card,
                }
            }
        }
        if !is_compact && task.attachment_count.get() > 0.0 && has_no_session && !has_idle_footer {
            div { class: "flex items-center gap-1.5 mt-2 pt-2 border-t border-edge",
                Icon { icon: PAPERCLIP, size: 15.0, class: "text-fg-faint" }
                span { class: "text-xs text-fg-faint", "{task.attachment_count}" }
            }
        }
    }
}

fn task_card_footer(
    view: TaskCardViewModel,
    idle_footer: Option<Element>,
    divider: bool,
) -> Element {
    match view.display_state {
        // The start already named a model, which would read as an agent that runs at 0%.
        SessionDisplayState::Running { .. } if view.is_start_slow => rsx! {
            PendingFooter { state: starting_state(view.is_resuming), divider }
        },
        SessionDisplayState::Running { usage, .. } => {
            let Some(usage) = usage.filter(|usage| !usage.model.display_name.is_empty()) else {
                return rsx! {
                    NoModelFooter {
                        live_telemetry_unsupported: view.live_telemetry_unsupported,
                        resuming: view.is_resuming,
                        divider,
                    }
                };
            };
            let window = &usage.context_window;
            let (size, used) = (window.context_window_size.get(), window.used_tokens.get());
            let percentage = window.used_percentage.get();
            rsx! {
                ContextUsageFooter {
                    model_name: usage.model.display_name.clone(),
                    percent: context_window_display_percent(size, used, percentage),
                    occupancy_known: is_context_occupancy_known(size, used, percentage),
                    divider,
                }
            }
        }
        SessionDisplayState::Preparing { label } | SessionDisplayState::Initializing { label } => {
            rsx! {
                CardStatusBar { test_id: "status-bar", tip: label.clone(), divider,
                    Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin shrink-0" }
                    span { class: "truncate", {label} }
                }
            }
        }
        SessionDisplayState::Queued => rsx! {
            PendingFooter { state: PendingFooterState::Queued { session_id: view.session_id }, divider }
        },
        SessionDisplayState::Suspended {
            start_blocked_reason,
            suspended_by,
        } => rsx! {
            PendingFooter { state: PendingFooterState::Paused { start_blocked_reason, suspended_by }, divider }
        },
        SessionDisplayState::Exited {
            start_blocked_reason,
            ..
        } => match known_reason(start_blocked_reason.as_ref()) {
            Some(reason) => rsx! {
                StartBlockedFooter { reason, divider }
            },
            None => idle_footer.unwrap_or_else(VNode::empty),
        },
        SessionDisplayState::None => idle_footer.unwrap_or_else(VNode::empty),
    }
}

/// The card of a finished task.
#[component]
pub fn TaskCardCompactBody(task: Shared<Task>, view: TaskCardViewModel) -> Element {
    let others = &use_board_page().others;
    let title = task.title.clone();
    let archived_age = task.archived_at.as_deref().map(|archived_at| {
        let mut time = others.local_time();
        time.now = view.archived_age_at;
        time.format_relative_time(archived_at)
    });
    rsx! {
        div { class: "flex items-center gap-1.5",
            Tooltip {
                label: task.title.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "text-sm text-fg-tertiary truncate flex-1 min-w-0",
                        "data-testid": "compact-title",
                        ..tip,
                        {title.clone()}
                    }
                },
            }
            if view.show_task_numbers {
                {ticket_number(task.display_id, "task-card-display-id", "")}
            }
            if view.shown_priority != 0 {
                PriorityBadge { priority: view.shown_priority, variant: PriorityBadgeVariant::Inline }
            }
        }
        if let Some((entries, mode)) = view.trail() {
            div { class: "mt-0.5",
                CardMessageTrail {
                    entries,
                    lines: ExcerptLines::One,
                    mode,
                    line_class: "text-fg-faint",
                    terminal: true,
                }
            }
        } else if !task.description.is_empty() {
            div { class: "mt-0.5",
                span {
                    class: "text-xs text-fg-disabled truncate block",
                    "data-testid": "task-card-description",
                    {strip_markdown(&task.description)}
                }
            }
        }
        div { class: "mt-1",
            TaskPills {
                labels: view.shown_labels.clone(),
                label_colors: view.label_colors.clone(),
                size: TaskPillsSize::Card,
            }
        }
        if let Some(archived_age) = archived_age {
            div { class: "mt-0.5",
                span { class: "text-xs text-fg-disabled", {archived_age} }
            }
        }
    }
}
