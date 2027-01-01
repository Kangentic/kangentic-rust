//! What a task's window shows while its agent waits for its turn: `QueuedPlaceholder.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::agent::agent_session_cap;
use kangentic_shared_domain::sessions::{QueuePlace, queue_place_of};
use kangentic_shared_types::{QueueColumnLine, QueueTask};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::badges::pill::{
    Pill, PillSize, TINTED_PILL_EDGE, TINTED_PILL_FILL, Trans,
};
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_common::marks::swimlane_icons::SwimlaneIcon;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LIST_ORDERED;
use kangentic_ui_stores_board::screen::{SESSIONS, use_shown};

use crate::app::use_task_detail_app;
use crate::task_detail_host::use_task_detail_host;

const ROW_FRAME: &str =
    "flex flex-1 min-w-0 items-center gap-2 border rounded-lg px-3.5 py-3 text-left";
const REASON_FRAME: &str =
    "inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-sm text-fg-muted";

/// The line a task waits in.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    /// For its column.
    Column(QueueColumnLine),
    /// For any agent slot of the app.
    App(Vec<QueueTask>),
}

/// `QueuePlace`, for a component to keep.
#[derive(Debug, Clone, PartialEq)]
struct Place {
    position: usize,
    total: usize,
    line: Line,
}

impl From<QueuePlace<'_>> for Place {
    fn from(place: QueuePlace<'_>) -> Self {
        match place {
            QueuePlace::Column {
                position,
                total,
                line,
            } => Self {
                position,
                total,
                line: Line::Column(line.clone()),
            },
            QueuePlace::Global {
                position,
                total,
                tasks,
            } => Self {
                position,
                total,
                line: Line::App(tasks.iter().copied().cloned().collect()),
            },
        }
    }
}

/// `useQueuePlace`
fn use_queue_place(session_id: Option<String>) -> Option<Place> {
    use_shown(&SESSIONS, session_id, |state, session_id| {
        let session_id = session_id.as_deref().filter(|id| !id.is_empty())?;
        queue_place_of(&state.queue_snapshot, session_id).map(Place::from)
    })
}

/// One task of the line. A click opens it, but not the task of this window, nor what has no task.
#[component]
fn QueueRow(
    lead: Option<Element>,
    task: QueueTask,
    #[props(default)] is_own: bool,
    #[props(default)] shows_project: bool,
    frame: &'static str,
) -> Element {
    let app = use_task_detail_app();
    let host = use_task_detail_host();
    // A new title changes nothing about the line, so the line does not have it yet.
    let live_title = host.actions.use_live_task_title(&task.task_id);
    let title = live_title
        .or_else(|| task.title.clone())
        .unwrap_or_else(|| t!("Command Terminal"));
    let name = rsx! {
        {lead}
        span { class: "text-sm font-medium truncate flex-1 min-w-0", {title} }
        if shows_project {
            span { class: "shrink-0 text-xs text-fg-muted", {task.project_name.clone()} }
        }
        if let Some(display_id) = task.display_id {
            span { class: "shrink-0 font-mono text-xs text-fg-muted",
                "#"
                "{display_id}"
            }
        }
    };
    if is_own || task.title.is_none() {
        return rsx! {
            div {
                class: "{ROW_FRAME} {frame}",
                "data-testid": if is_own { "queue-row-self" } else { "queue-row" },
                {name}
            }
        };
    }
    rsx! {
        button {
            r#type: "button",
            class: "{ROW_FRAME} {frame} hover:border-edge-input transition-colors cursor-pointer",
            "data-testid": "queue-row",
            onclick: move |_| app.window.open_task(&task.project_id, &task.task_id),
            {name}
        }
    }
}

/// A running task that holds a slot. The row of one that waits for the person is amber, because the whole line
/// waits with it.
#[component]
fn HolderItem(task: QueueTask) -> Element {
    let app = use_task_detail_app();
    // A restart that keeps its slot has no session for a moment, and reads as working.
    let has_session = task.session_id.is_some();
    let (activity, reason) = use_shown(&SESSIONS, task.session_id.clone(), |state, id| {
        let Some(id) = id.as_deref().filter(|id| !id.is_empty()) else {
            return (None, None);
        };
        let reason = state.session_activity_reason.get(id).cloned();
        (state.session_activity.get(id).copied(), reason)
    });
    let is_working = !has_session || is_active(activity);
    let mark = if has_session {
        app.elsewhere
            .agent_activity_mark(activity, reason.as_deref())
    } else {
        ActivityMarkName::AgentWorking
    };
    let label = if is_working {
        t!("Working", context: "Agent status")
    } else {
        t!("Needs you")
    };
    let frame = if is_working {
        "bg-surface-raised text-fg border-edge"
    } else {
        "bg-surface-raised text-fg border-attention"
    };
    rsx! {
        div { class: "relative flex items-center gap-3 min-w-0",
            span { class: "flex h-7 w-7 shrink-0 items-center justify-center",
                span { class: "h-2.5 w-2.5 rounded-full", class: if is_working { "bg-fg-faint" } else { "bg-attention" } }
            }
            QueueRow {
                lead: rsx! {
                    IconSlot { size: 16.0, class: "shrink-0",
                        ActivityMark {
                            mark,
                            size: 16.0,
                            class: if is_working { "text-active" } else { "text-attention" },
                            label,
                        }
                    }
                },
                task,
                frame,
            }
        }
    }
}

#[component]
fn WaitingItem(task: QueueTask, place: usize, is_own: bool, shows_project: bool) -> Element {
    let (tone, frame) = if is_own {
        (
            "border-accent bg-accent text-accent-on",
            "border-accent bg-accent/10 text-fg",
        )
    } else {
        let quiet = "border-edge bg-surface-raised text-fg-muted";
        (quiet, quiet)
    };
    rsx! {
        div { class: "relative flex items-center gap-3 min-w-0",
            span { class: "flex h-7 w-7 shrink-0 items-center justify-center rounded-full border text-xs font-semibold tabular-nums {tone}",
                "{place}"
            }
            QueueRow { task, is_own, shows_project, frame }
        }
    }
}

/// What the task waits for. It leads to the setting that says so, where the window can show it.
#[component]
fn QueueReason(line: Line) -> Element {
    let app = use_task_detail_app();
    let host = use_task_detail_host();
    let cap = use_store(app.configs.store(), |state| {
        agent_session_cap(Some(&state.config.agent))
    });
    let line = match line {
        Line::Column(line) => line,
        Line::App(_) => {
            // Without a limit nothing waits here. The next snapshot takes the place away.
            let Some(cap) = cap else {
                return VNode::empty();
            };
            return rsx! {
                button {
                    r#type: "button",
                    class: "{REASON_FRAME} cursor-pointer hover:text-fg hover:underline",
                    "data-testid": "queue-reason",
                    onclick: move |_| {
                        drop(app.configs.set(|state| state.set_last_settings_tab("performance")));
                        app.configs.set_settings_open(true);
                    },
                    Icon { icon: LIST_ORDERED, size: 16.0, class: "shrink-0" }
                    span {
                        {t!("Up to {maxConcurrent, plural, one {# agent runs} other {# agents run}} at a time", maxConcurrent = cap.get())}
                    }
                }
            };
        }
    };
    let lane = host
        .swimlanes
        .iter()
        .find(|lane| lane.id == line.swimlane_id);
    let content = rsx! {
        if let Some(lane) = lane {
            SwimlaneIcon { swimlane: (**lane).clone(), size: 16.0, dot_class: "w-2.5 h-2.5 rounded-full flex-shrink-0" }
        }
        span {
            {t!("{columnName} runs {maxAgents, plural, one {one agent} other {# agents}} at a time", columnName = line.column_name, maxAgents = line.max_agents.get())}
        }
    };
    if !host.has_column_manager {
        return rsx! {
            Tooltip {
                label: t!("Open the board to change this"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { class: REASON_FRAME, "data-testid": "queue-reason", ..tip, {content.clone()} }
                },
            }
        };
    }
    rsx! {
        button {
            r#type: "button",
            class: "{REASON_FRAME} cursor-pointer hover:text-fg hover:underline",
            "data-testid": "queue-reason",
            onclick: move |_| host.actions.open_column_manager(&line.swimlane_id),
            {content}
        }
    }
}

/// The task's place in words, what holds it, and the whole line.
#[component]
pub fn QueuedPlaceholder(session_id: Option<String>) -> Element {
    let place = use_queue_place(session_id.clone());
    let (holders, waiting) = match place.as_ref().map(|place| &place.line) {
        Some(Line::Column(line)) => (line.holders.clone(), line.waiting.clone()),
        Some(Line::App(tasks)) => (Vec::new(), tasks.clone()),
        None => (Vec::new(), Vec::new()),
    };
    let own = waiting.iter().find(|task| task.session_id == session_id);
    let own_project_id = own.map(|task| task.project_id.clone());
    let row_count = holders.len() + waiting.len();
    let heading = match place.as_ref().map(|place| place.position - 1) {
        None => t!("Queued"),
        Some(0) => t!("Next in line"),
        Some(ahead) => t!(
            "{ahead, plural, one {# task ahead} other {# tasks ahead}}",
            ahead = ahead
        ),
    };
    let key_of = |task: &QueueTask| {
        task.session_id
            .clone()
            .unwrap_or_else(|| task.task_id.clone())
    };
    rsx! {
        div {
            class: "flex-1 flex flex-col items-center min-w-0 min-h-0 bg-surface/50 px-4 pb-7",
            "data-testid": "queued-placeholder",
            div { class: "basis-[14%] shrink" }
            div { class: "flex flex-col min-h-0 w-full max-w-[560px]",
                div { class: "flex flex-col items-center gap-2 mb-7 shrink-0",
                    div { class: "flex items-center gap-3",
                        span { class: "text-3xl font-semibold text-fg", "data-testid": "queued-title", {heading} }
                        if let Some(place) = &place {
                            Pill {
                                size: PillSize::Xs,
                                class: "border font-semibold text-fg-muted tabular-nums",
                                background_color: TINTED_PILL_FILL,
                                border_color: TINTED_PILL_EDGE,
                                "data-testid": "queued-count",
                                Trans { {t!("{position} of {total}", position = place.position, total = place.total)} }
                            }
                        }
                    }
                    if let Some(place) = &place {
                        QueueReason { line: place.line.clone() }
                    }
                }
                div { class: "min-h-0 overflow-y-auto -mr-2 pr-2", "data-testid": "queue-line",
                    div { class: "relative flex flex-col gap-2.5",
                        if row_count > 1 {
                            div { class: "absolute left-[13px] top-6 bottom-6 w-0.5 bg-edge", "aria-hidden": "true" }
                        }
                        for task in holders {
                            HolderItem { key: "{key_of(&task)}", task }
                        }
                        for (index, task) in waiting.into_iter().enumerate() {
                            WaitingItem {
                                key: "{key_of(&task)}",
                                place: index + 1,
                                is_own: task.session_id == session_id,
                                shows_project: Some(&task.project_id) != own_project_id.as_ref(),
                                task,
                            }
                        }
                    }
                }
            }
        }
    }
}
