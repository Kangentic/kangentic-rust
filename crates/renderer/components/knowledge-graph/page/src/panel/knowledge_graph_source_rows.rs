//! The tasks an answer is about, a row each: `KnowledgeGraphSourceRows.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::KnowledgeGraphRelatedTask;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_stores::Shared;

/// How many rows stand there before all are asked for.
pub const SOURCE_ROWS_SHOWN: usize = 5;

const MORE_CLASS: &str =
    "self-start py-0.5 text-[11.5px] text-fg-muted hover:text-fg cursor-pointer";

#[component]
fn SourceRow(
    task: KnowledgeGraphRelatedTask,
    can_open: bool,
    onopen: EventHandler<KnowledgeGraphRelatedTask>,
) -> Element {
    rsx! {
        Tooltip {
            label: task.title.clone(),
            detail: (!can_open).then(|| t!("No recorded conversation to open here")),
            draw: move |tip: Vec<Attribute>| {
                let opened = task.clone();
                let project_name = task.project_name.clone().filter(|name| !name.is_empty());
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onopen.call(opened.clone()),
                        disabled: !can_open,
                        class: "flex w-full items-center gap-2 rounded-lg border border-edge bg-surface px-2.5 py-[7px] text-left text-xs text-fg hover:bg-surface-hover cursor-pointer disabled:cursor-default disabled:text-fg-muted disabled:hover:bg-surface",
                        "data-testid": "knowledge-graph-chat-row",
                        "data-task-key": task.key.clone(),
                        ..tip,
                        if let Some(name) = project_name {
                            span {
                                class: "max-w-[8rem] flex-shrink-0 truncate text-fg-muted",
                                "data-testid": "knowledge-graph-chat-row-project",
                                {name}
                            }
                        }
                        if let Some(id) = task.display_id {
                            span { class: "flex-shrink-0 font-semibold text-fg",
                                "#"
                                "{id}"
                            }
                        }
                        span { class: "min-w-0 flex-1 truncate", {task.title.clone()} }
                    }
                }
            },
        }
    }
}

#[component]
pub fn KnowledgeGraphSourceRows(
    rows: Shared<Vec<KnowledgeGraphRelatedTask>>,
    /// An earlier question: one line until someone opens it.
    collapsed: bool,
    onopentask: EventHandler<KnowledgeGraphRelatedTask>,
    /// `false` for a task with no conversation in a window with no board.
    #[props(into)]
    can_open_task: Draw<KnowledgeGraphRelatedTask, bool>,
    /// They were opened, so the map is to show them.
    onreveal: EventHandler<()>,
) -> Element {
    let mut expanded = use_signal(|| false);
    if rows.is_empty() {
        return rsx! {};
    }
    let row_count = rows.len();
    let is_expanded = expanded();
    let expand = move |_| {
        expanded.set(true);
        onreveal.call(());
    };
    if collapsed && !is_expanded {
        return rsx! {
            button {
                r#type: "button",
                onclick: expand,
                class: MORE_CLASS,
                "data-testid": "knowledge-graph-chat-rows-collapsed",
                {t!("{taskCount, plural, one {Show # task} other {Show # tasks}}", taskCount = row_count)}
            }
        };
    }
    let shown = if is_expanded {
        row_count
    } else {
        SOURCE_ROWS_SHOWN
    };
    let is_long = row_count > SOURCE_ROWS_SHOWN;
    let keys = unique_keys(rows.iter().take(shown).map(|task| task.key.as_str()));
    rsx! {
        div { class: "flex flex-col gap-1", "data-testid": "knowledge-graph-chat-rows",
            for (key, task) in keys.into_iter().zip(rows.iter()) {
                SourceRow {
                    key: "{key}",
                    task: task.clone(),
                    can_open: can_open_task.with(task.clone()),
                    onopen: onopentask,
                }
            }
            if !is_expanded && is_long {
                button {
                    r#type: "button",
                    onclick: expand,
                    class: MORE_CLASS,
                    "data-testid": "knowledge-graph-chat-rows-more",
                    {t!("Show all {rowCount}", rowCount = row_count)}
                }
            }
            if is_expanded && (collapsed || is_long) {
                button {
                    r#type: "button",
                    onclick: move |_| expanded.set(false),
                    class: MORE_CLASS,
                    "data-testid": "knowledge-graph-chat-rows-fewer",
                    if collapsed {
                        {t!("Hide tasks")}
                    } else {
                        {t!("Show fewer")}
                    }
                }
            }
        }
    }
}
