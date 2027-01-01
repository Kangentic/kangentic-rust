//! The monitor's controls: how the sessions are laid out, grouped, sorted and filtered.

use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::{Message, Piece, compare_text, msg, pieces, t};
use kangentic_shared_types::{MonitorGroupBy, MonitorLayout, MonitorSort, MonitorView, OrUnknown};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::controls::button_group::{
    ButtonGroup, ButtonGroupOption, ButtonGroupSize,
};
use kangentic_ui_common::pickers::multi_select_dropdown::{
    MultiSelectAlign, MultiSelectDropdown, MultiSelectOption,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARROW_UP_DOWN, GROUP, IconData, LAYOUT_GRID, ROWS_3, SEARCH, TABLE_2,
};
use kangentic_ui_stores_board::Shared;

use crate::monitor::monitor_view_model::MonitorRow;
use crate::terminals_page::use_terminals_page;

const LAYOUT_OPTIONS: [(MonitorLayout, Message, IconData); 3] = [
    (MonitorLayout::Cards, msg!("Cards"), LAYOUT_GRID),
    (MonitorLayout::Table, msg!("Table"), TABLE_2),
    (MonitorLayout::List, msg!("List"), ROWS_3),
];

const GROUP_OPTIONS: [(MonitorGroupBy, Message); 2] = [
    (MonitorGroupBy::Project, msg!("Project")),
    (MonitorGroupBy::State, msg!("Status")),
];

const SORT_OPTIONS: [(MonitorSort, Message); 2] = [
    (MonitorSort::LongestRunning, msg!("Oldest")),
    (MonitorSort::RecentlyStarted, msg!("Newest")),
];

/// The options of a [`ButtonGroup`], in the language of the window now.
fn shown_options<Value: Clone>(
    options: impl IntoIterator<Item = (Value, Message)>,
) -> Vec<ButtonGroupOption<OrUnknown<Value>>>
where
    OrUnknown<Value>: From<Value>,
{
    let shown = |(value, label): (Value, Message)| ButtonGroupOption {
        value: value.into(),
        label: label.show(),
    };
    options.into_iter().map(shown).collect()
}

/// The projects of the sessions, by their names.
fn project_options(rows: &[MonitorRow]) -> Vec<MultiSelectOption> {
    let mut names: IndexMap<&str, &str> = IndexMap::new();
    for row in rows {
        names.entry(&row.project_id).or_insert(&row.project_name);
    }
    let mut options: Vec<MultiSelectOption> = names
        .into_iter()
        .map(|(id, name)| MultiSelectOption {
            value: id.to_owned(),
            label: name.to_owned(),
        })
        .collect();
    options.sort_by(|left, right| compare_text(&left.label, &right.label));
    options
}

/// How many of all sessions are shown. The languages put the two numbers in their own order.
fn count_piece(piece: Piece) -> Element {
    let (name, inside) = match piece {
        Piece::Text(text) => return rsx! { "{text}" },
        Piece::Element { name, inside } => (name, inside),
    };
    let inside = inside.into_iter().map(count_piece);
    match name.as_str() {
        "0" => rsx! {
            span { class: "tabular-nums text-fg font-medium", {inside} }
        },
        "1" => rsx! {
            span { class: "tabular-nums", {inside} }
        },
        _ => rsx! {
            {inside}
        },
    }
}

/// `rows` are all sessions, and `visible_count` how many of them the filters leave.
#[component]
pub fn MonitorToolbar(
    view: Shared<MonitorView>,
    rows: Vec<MonitorRow>,
    visible_count: usize,
) -> Element {
    let page = use_terminals_page();
    let set_view = use_callback(move |change: Box<dyn FnOnce(&mut MonitorView)>| {
        page.monitor().set_view(change);
    });
    let is_table = view.layout == MonitorLayout::Table;
    let projects = project_options(&rows);
    let selected: IndexSet<String> = view.project_filter.iter().cloned().collect();
    // A picked project whose sessions are gone is no option, and is not counted.
    let selected_count = projects
        .iter()
        .filter(|project| selected.contains(&project.value))
        .count();
    let trigger_text = if selected_count == 0 {
        t!("All projects")
    } else {
        t!(
            "{projectOptionCount, plural, one {{representableSelectionCount} of # project} other {{representableSelectionCount} of # projects}}",
            projectOptionCount = projects.len(),
            representableSelectionCount = selected_count
        )
    };
    let shows_projects =
        projects.len() >= 2 || (!view.project_filter.is_empty() && !projects.is_empty());
    let total_count = rows.len();
    let toggle_project = move |project_id: String| {
        set_view.call(Box::new(move |view| {
            if view.project_filter.contains(&project_id) {
                view.project_filter.retain(|picked| *picked != project_id);
            } else {
                view.project_filter.push(project_id);
            }
        }));
    };
    let live_only = view.live_only;
    let live_look = if live_only {
        "border-accent/60 bg-accent/10 text-fg"
    } else {
        "border-edge bg-surface/60 text-fg-muted hover:text-fg hover:bg-surface-hover/40"
    };
    rsx! {
        div { class: "flex-shrink-0", "data-testid": "monitor-toolbar",
            div { class: "flex items-center gap-3 flex-wrap px-4 py-3",
                div {
                    class: "flex items-center gap-1 rounded-xl border border-edge bg-surface/60 p-1",
                    role: "group",
                    "aria-label": t!("Layout"),
                    for (layout , label , icon) in LAYOUT_OPTIONS {
                        LayoutButton {
                            key: "{layout.as_str()}",
                            layout,
                            label: label.show(),
                            icon,
                            is_picked: view.layout == layout,
                            onpick: move |layout: MonitorLayout| {
                                set_view.call(Box::new(move |view| view.layout = layout.into()));
                            },
                        }
                    }
                }
            }
            div { class: "flex items-center gap-6 flex-wrap px-4 py-2 bg-surface-inset/40 border-y border-edge",
                ButtonGroup {
                    options: shown_options(GROUP_OPTIONS),
                    value: view.group_by.clone(),
                    onchange: move |group_by| set_view.call(Box::new(move |view| view.group_by = group_by)),
                    size: ButtonGroupSize::Sm,
                    icon: rsx! {
                        Icon { icon: GROUP, size: 14.0 }
                    },
                    label: t!("Group"),
                    aria_label: t!("Group sessions by"),
                }
                if !is_table {
                    ButtonGroup {
                        options: shown_options(SORT_OPTIONS),
                        value: view.sort.clone(),
                        onchange: move |sort| set_view.call(Box::new(move |view| view.sort = sort)),
                        size: ButtonGroupSize::Sm,
                        icon: rsx! {
                            Icon { icon: ARROW_UP_DOWN, size: 14.0 }
                        },
                        label: t!("Sort"),
                        aria_label: t!("Sort sessions by"),
                    }
                }
                if shows_projects {
                    div { "data-testid": "monitor-project-filter",
                        MultiSelectDropdown {
                            label: t!("Projects"),
                            trigger_text,
                            align: MultiSelectAlign::Left,
                            options: projects,
                            selected,
                            ontoggle: toggle_project,
                            onclear: move |()| set_view.call(Box::new(|view| view.project_filter.clear())),
                        }
                    }
                }
                Tooltip {
                    label: t!("Show only sessions with a live agent, hiding paused and recently finished"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| set_view.call(Box::new(|view| view.live_only = !view.live_only)),
                            class: "rounded-full border px-3 py-1 text-xs font-medium cursor-pointer transition-colors {live_look}",
                            "aria-pressed": "{live_only}",
                            "data-testid": "monitor-live-only",
                            ..tip,
                            {t!("Live only")}
                        }
                    },
                }
                div { class: "relative flex-1 min-w-0 max-w-[22rem]",
                    Icon {
                        icon: SEARCH,
                        size: 12.0,
                        class: "absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-faint pointer-events-none",
                    }
                    input {
                        r#type: "text",
                        value: "{view.text_filter}",
                        oninput: move |event| {
                            let text = event.value();
                            set_view.call(Box::new(move |view| view.text_filter = text));
                        },
                        placeholder: t!("Filter sessions"),
                        class: "w-full min-w-0 rounded-full border border-edge bg-surface/60 pl-7 pr-3 py-1 text-xs text-fg placeholder:text-fg-disabled focus:outline-none focus:border-accent",
                        "data-testid": "monitor-text-filter",
                        "aria-label": t!("Filter sessions"),
                    }
                }
                if visible_count != total_count {
                    VisibleCount { visible_count, total_count }
                }
            }
        }
    }
}

#[component]
fn LayoutButton(
    layout: MonitorLayout,
    label: String,
    icon: IconData,
    is_picked: bool,
    onpick: EventHandler<MonitorLayout>,
) -> Element {
    let look = if is_picked {
        "bg-accent/20 text-fg shadow-sm"
    } else {
        "text-fg-muted hover:text-fg hover:bg-surface-hover/40"
    };
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onpick.call(layout),
            class: "flex items-center gap-2 rounded-lg px-4 py-2 text-sm font-semibold cursor-pointer transition-colors {look}",
            "aria-pressed": "{is_picked}",
            "data-testid": "monitor-layout-{layout.as_str()}",
            Icon { icon, size: 16.0, class: if is_picked { "text-accent" } else { "" } }
            "{label}"
        }
    }
}

#[component]
fn VisibleCount(visible_count: usize, total_count: usize) -> Element {
    let label = t!(
        "{totalSessionCount, plural, one {Filters are hiding {hiddenSessionCount} of # session} other {Filters are hiding {hiddenSessionCount} of # sessions}}",
        totalSessionCount = total_count,
        hiddenSessionCount = total_count.saturating_sub(visible_count)
    );
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| {
                let text = t!(
                    "<0>{visibleCount}</0>of<1>{totalSessionCount}</1>",
                    visibleCount = visible_count,
                    totalSessionCount = total_count
                );
                rsx! {
                    span {
                        class: "flex items-center gap-1.5 rounded-full border border-edge bg-surface/60 px-3 py-1 text-xs text-fg-muted flex-shrink-0",
                        "data-testid": "monitor-visible-count",
                        ..tip,
                        {pieces(&text).into_iter().map(count_piece)}
                    }
                }
            },
        }
    }
}
