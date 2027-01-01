//! What the tabs of a finished task are made of: `report-parts.tsx`.

use crate::completed::readable_text::{prefers_dark_text, readable_text_on};
use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_domain::js::{first_units, parse_date};
use kangentic_shared_types::{
    Number, OrUnknown, PerToolStat, SwimlaneRole, TaskReport, TaskReportColumn,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::asking::use_life;
use kangentic_ui_common::badges::isolated_badge::IsolatedIcon;
use kangentic_ui_common::marks::swimlane_icons::{ColumnGlyph, ColumnIcon};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN, WRENCH};

use crate::app::use_task_detail_app;
use crate::elsewhere::ToolBreakdown;

/// How long a pill shows that it copied.
const COPIED_MS: u32 = 1500;

/// From the task's start to its end. `None` when one is not known, or the end is before the start.
#[must_use]
pub fn elapsed_ms_of(report: &TaskReport, zone: &TimeZone) -> Option<f64> {
    let time = |text: &Option<String>| parse_date(text.as_deref()?, zone);
    let elapsed = time(&report.ended_at)? - time(&report.started_at)?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "a span of dates fits a float exactly"
    )]
    (elapsed >= 0).then_some(elapsed as f64)
}

#[component]
pub fn ReportCard(
    #[props(into)] title: String,
    /// Beside the title.
    aside: Option<String>,
    /// At the right end.
    action: Option<Element>,
    children: Element,
    test_id: &'static str,
) -> Element {
    rsx! {
        section {
            class: "rounded-[10px] border border-edge bg-surface-hover/30 px-5 pb-4 pt-3.5",
            "data-testid": test_id,
            div { class: "mb-2.5 flex items-center gap-2.5",
                h3 { class: "text-[13px] font-semibold text-fg-secondary", {title} }
                if let Some(aside) = aside {
                    span { class: "text-xs text-fg-faint", {aside} }
                }
                if let Some(action) = action {
                    span { class: "ml-auto flex items-center", {action} }
                }
            }
            {children}
        }
    }
}

#[component]
pub fn LinkButton(children: Element, onclick: EventHandler<()>, test_id: &'static str) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onclick.call(()),
            class: "text-xs text-accent-fg hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-accent rounded",
            "data-testid": test_id,
            {children}
        }
    }
}

/// The start of a conversation's id. A click copies all of it.
#[component]
pub fn SessionPill(conversation_id: String, #[props(default)] isolated: bool) -> Element {
    let app = use_task_detail_app();
    let is_copied = use_hook(Live::<bool>::default);
    let copied = use_live(&is_copied);
    let life = use_life();
    let label = if isolated {
        t!("Copy isolated conversation ID")
    } else {
        t!("Copy conversation ID")
    };
    let id = conversation_id.clone();
    let copy = use_callback(move |()| {
        let copying = app.page.copy_text(&id);
        let (rings, is_copied, life) = (app.clone(), is_copied.clone(), life.clone());
        drop(app.start(async move {
            if let Err(error) = copying.await {
                tracing::warn!(
                    "[completed-task] conversation id copy failed: {}",
                    error.message
                );
                return;
            }
            is_copied.set(|copied| copied.0 = true);
            // The timer of an earlier click also takes the check mark away, as in the original.
            life.keep(rings.after(COPIED_MS, move || {
                is_copied.set(|copied| copied.0 = false);
            }));
        }));
    });
    let shown = first_units(&conversation_id, 8).to_owned();
    rsx! {
        Tooltip {
            label,
            detail: conversation_id,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| copy.call(()),
                    class: "inline-flex h-[22px] items-center gap-1 rounded-full border border-edge/60 bg-surface-hover/60 px-2 font-mono text-[11px] text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg-secondary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                    "data-testid": "completed-copy-conversation-id",
                    ..tip,
                    if copied {
                        Icon { icon: CHECK, size: 11.0, class: "text-green-400" }
                    }
                    if isolated {
                        IsolatedIcon { size: 11.0, class: "-translate-y-px" }
                    }
                    {shown.clone()}
                }
            },
        }
    }
}

#[component]
pub fn ValuePill(children: Element) -> Element {
    rsx! {
        span { class: "inline-flex h-[22px] max-w-full items-center truncate rounded border border-edge bg-surface-raised px-2 text-xs font-medium text-fg-secondary",
            {children}
        }
    }
}

fn icon_of(icon: Option<&String>, role: Option<&OrUnknown<SwimlaneRole>>) -> ColumnIcon {
    ColumnIcon {
        icon: icon.cloned(),
        role: role.cloned(),
    }
}

/// A column in a table: its mark, and its name where the table is wide.
#[component]
pub fn ColumnLabel(column: TaskReportColumn) -> Element {
    let text_color = readable_text_on(&column.color);
    let icon = icon_of(column.icon.as_ref(), column.role.as_ref());
    rsx! {
        Tooltip {
            label: column.name.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "inline-flex min-w-0 items-center gap-[7px] font-medium text-fg",
                    role: "img",
                    "aria-label": column.name.clone(),
                    "data-testid": "report-column-label",
                    ..tip,
                    span {
                        class: "inline-flex h-5 w-5 flex-shrink-0 items-center justify-center rounded-full",
                        style: "background-color:{column.color};color:{text_color}",
                        ColumnGlyph { column: icon.clone(), size: 12.0, color: text_color.to_owned() }
                    }
                    span { class: "hidden truncate @[860px]:inline", "aria-hidden": "true", {column.name.clone()} }
                }
            },
        }
    }
}

pub const OPENS_CONVERSATION_DETAIL: Message = msg!("Opens this part of the conversation");

/// A column of the route in its own color, with its time.
///
/// The original also draws one that no click opens. Nothing in the app asks for that.
#[component]
pub fn ColumnPill(
    name: String,
    color: String,
    icon: ColumnIcon,
    label: String,
    tip: String,
    onclick: EventHandler<()>,
) -> Element {
    let text_color = readable_text_on(&color);
    let disc_color = if prefers_dark_text(&color) {
        "rgba(255, 255, 255, 0.42)"
    } else {
        "rgba(255, 255, 255, 0.2)"
    };
    rsx! {
        Tooltip {
            label: tip,
            detail: OPENS_CONVERSATION_DETAIL.show(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onclick.call(()),
                    class: "flex h-[30px] items-center gap-[7px] whitespace-nowrap rounded-md pl-[5px] pr-2.5 text-xs tabular-nums w-full cursor-pointer transition-[filter,box-shadow] hover:brightness-110 hover:ring-2 hover:ring-fg/40 focus:outline-none focus-visible:ring-2 focus-visible:ring-accent",
                    style: "background-color:{color};color:{text_color}",
                    "data-testid": "route-column-pill",
                    "data-swimlane-name": name.clone(),
                    ..tip,
                    span {
                        class: "inline-flex h-5 w-5 flex-shrink-0 items-center justify-center rounded-full",
                        style: "background-color:{disc_color}",
                        ColumnGlyph { column: icon.clone(), size: 12.0, color: text_color.to_owned() }
                    }
                    span { class: "font-medium", {name.clone()} }
                    span { class: "ml-auto pl-3.5 font-semibold", {label.clone()} }
                }
            },
        }
    }
}

/// How many tools were called. With their names known, a click lists them.
#[component]
pub fn ToolCallsPill(count: Number, rows: Vec<PerToolStat>, test_id: &'static str) -> Element {
    let app = use_task_detail_app();
    let trigger = use_element_ref();
    let mut open = use_signal(|| false);
    let close = use_callback(move |()| open.set(false));
    if rows.is_empty() {
        return rsx! {
            span { class: "tabular-nums", "{count}" }
        };
    }
    let is_open = open();
    let look = if is_open {
        "inline-flex h-6 items-center gap-1 rounded border pl-[7px] pr-[5px] tabular-nums transition-colors border-fg-faint bg-surface-hover"
    } else {
        "inline-flex h-6 items-center gap-1 rounded border pl-[7px] pr-[5px] tabular-nums transition-colors border-edge hover:bg-surface-hover"
    };
    let popover = is_open.then(|| {
        app.elsewhere.tool_breakdown_popover(ToolBreakdown {
            trigger: trigger.clone(),
            rows,
            onclose: close,
            test_id: "completed-tool-breakdown-popover",
        })
    });
    rsx! {
        button {
            onmounted: move |event| trigger.keep(&event),
            r#type: "button",
            onclick: move |_| open.toggle(),
            "aria-expanded": "{is_open}",
            "aria-label": t!("{count, plural, one {# tool call, by tool} other {# tool calls, by tool}}", count = count.get()),
            class: look,
            "data-testid": test_id,
            Icon { icon: WRENCH, size: 12.0, class: "text-fg-faint" }
            "{count}"
            Icon { icon: CHEVRON_DOWN, size: 12.0, class: "text-fg-faint" }
        }
        {popover}
    }
}
