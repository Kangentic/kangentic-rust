use std::rc::Rc;

use crate::issue_links::external_issue_link::{is_local_note_link, open_external_issue_link};
use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::{language, t};
use kangentic_shared_types::BacklogTask;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::backlog::priority_badge::PriorityBadge;
use kangentic_ui_common::layout::data_table::{
    DATA_TABLE_GRIP_WIDTH_PX, DataTableColumn, SortDirection, SortValue, TableFn,
};
use kangentic_ui_common::page;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::EXTERNAL_LINK;
use kangentic_ui_kit::link::use_core;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::Ids;
use kangentic_ui_utils_text::look::text_measure::body_font_family;
use kangentic_ui_utils_text::strip_markdown::strip_markdown;

use super::backlog_labels::BacklogLabels;
use super::backlog_row_actions::{BacklogRowActions, ROW_MENU_BUTTON_SIZE_PX};
use super::column_widths::{
    CELL_PADDING_PX, LABELS_WIDTH_PX, priority_column_width_px, updated_column_width_px,
};
use crate::connect::github_icon::GitHubIcon;
use crate::core_shell::CoreShell;
use crate::import::import_providers::get_provider_label;
use crate::view::page_text::use_page_text;

pub type BacklogColumn = DataTableColumn<Shared<BacklogTask>>;

/// The narrowest a title gets before the table scrolls sideways.
const TITLE_MIN_WIDTH_PX: f64 = 240.0;
const SELECT_WIDTH_PX: f64 = 40.0;
const ACTIONS_WIDTH_PX: f64 = ROW_MENU_BUTTON_SIZE_PX as f64 + CELL_PADDING_PX;

/// The width under which the table scrolls sideways instead of taking more from the titles.
#[must_use]
pub fn backlog_min_table_width(columns: &[BacklogColumn], has_grip: bool) -> f64 {
    let fixed = columns.iter().filter(|column| column.key != "title");
    let fixed: f64 = fixed.filter_map(|column| column.width_px).sum();
    let grip = if has_grip {
        f64::from(DATA_TABLE_GRIP_WIDTH_PX)
    } else {
        0.0
    };
    (fixed + TITLE_MIN_WIDTH_PX + grip).ceil()
}

/// What the link at an imported item's title says.
#[must_use]
pub fn open_in_source_label(external_source: &str, external_url: &str) -> String {
    if is_local_note_link(external_url) {
        return t!("Open file");
    }
    // A provider's own name, which is in no language.
    t!(
        "Open in {sourceName}",
        sourceName = get_provider_label(external_source)
    )
}

/// The mark of the tracker an item came from.
#[component]
pub fn SourceMark(external_source: String, size: f64) -> Element {
    if external_source.starts_with("github") {
        rsx! {
            GitHubIcon { size }
        }
    } else {
        rsx! {
            Icon { icon: EXTERNAL_LINK, size }
        }
    }
}

#[component]
fn SourceLink(external_source: String, external_url: String) -> Element {
    let core = use_core();
    let label = open_in_source_label(&external_source, &external_url);
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| {
                let (core, external_url) = (core.clone(), external_url.clone());
                rsx! {
                    button {
                        r#type: "button",
                        class: "shrink-0 text-fg-faint hover:text-fg transition-colors",
                        onclick: move |event| {
                            page::stop(&event);
                            open_external_issue_link(&external_url, &CoreShell(&core));
                        },
                        "aria-label": label.clone(),
                        ..tip,
                        SourceMark { external_source: external_source.clone(), size: 13.0 }
                    }
                }
            },
        }
    }
}

fn title(item: &BacklogTask) -> Element {
    let source = item
        .external_source
        .clone()
        .filter(|source| !source.is_empty());
    let link = source.zip(item.external_url.clone().filter(|url| !url.is_empty()));
    rsx! {
        // As tall as a title over a description, so every row is.
        div { class: "min-w-0 min-h-[2.375rem] flex flex-col justify-center",
            div { class: "flex items-center gap-1.5",
                if let Some((external_source, external_url)) = link {
                    SourceLink { external_source, external_url }
                }
                span { class: "text-fg font-medium truncate", {item.title.clone()} }
            }
            if !item.description.is_empty() {
                div { class: "text-xs text-fg-faint truncate mt-0.5", {strip_markdown(&item.description)} }
            }
        }
    }
}

fn updated(item: &BacklogTask) -> Element {
    let clock = LocalTime::now();
    let created = clock.format_relative_time(&item.created_at);
    let updated = clock.format_relative_time(&item.updated_at);
    rsx! {
        Tooltip {
            label: t!("Created {created}", created = created),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "text-fg-faint text-xs whitespace-nowrap",
                    "data-testid": "backlog-updated",
                    ..tip,
                    {updated.clone()}
                }
            },
        }
    }
}

/// What the columns show and tell.
pub struct ColumnsInput {
    pub selected_ids: Ids,
    pub label_colors: IndexMap<String, String>,
    /// How many levels the project's scale of priorities has, with None.
    pub priority_level_count: usize,
    /// The row whose menu was opened with its button.
    pub menu_item_id: Option<String>,
    /// These three have to stay the same from one drawing to the next.
    pub toggle_selected: Callback<String>,
    pub select_all: Callback<Vec<String>>,
    pub open_row_menu: EventHandler<(String, web_sys::Element)>,
}

/// The columns of the backlog's table. They stay the same ones until something in them changes, or each row
/// would be drawn again each time.
pub fn use_backlog_columns(input: ColumnsInput) -> Vec<BacklogColumn> {
    let ColumnsInput {
        selected_ids,
        label_colors,
        priority_level_count,
        menu_item_id,
        toggle_selected,
        select_all,
        open_row_menu,
    } = input;
    let text = use_page_text();
    let locale = language();
    // As wide as what they show in this language.
    let priority_header = t!("Priority", context: "column header");
    let updated_header = t!("Updated", context: "column header");
    let priority_width = use_memo_with(
        (priority_header.clone(), priority_level_count),
        |(header, levels)| priority_column_width_px(header, *levels, &*text.0),
    );
    let updated_width = use_memo_with((updated_header.clone(), locale), |(header, _)| {
        updated_column_width_px(header, &LocalTime::now().relative_time_samples(), &*text.0)
    });
    // Read once and not for each cell, because the browser works out the page's styles for it.
    let font_family = use_memo_with(locale, |_| body_font_family(&*text.0));

    let of = (
        (selected_ids, menu_item_id, label_colors),
        (toggle_selected, select_all, open_row_menu),
        (
            priority_header,
            priority_width,
            updated_header,
            updated_width,
        ),
        (font_family, locale),
    );
    use_memo_with(of, move |of| {
        let ((selected_ids, menu_item_id, label_colors), _, widths, (font_family, _)) = of.clone();
        let (priority_header, priority_width, updated_header, updated_width) = widths;
        let label_colors = Rc::new(label_colors);

        let all_selected = selected_ids.clone();
        let select = BacklogColumn {
            width_px: Some(SELECT_WIDTH_PX),
            header_render: Some(TableFn::new(move |data: &[Shared<BacklogTask>]| {
                let is_empty = data.is_empty();
                let ids: Vec<String> = data.iter().map(|item| item.id.clone()).collect();
                let checked = !is_empty && ids.iter().all(|id| all_selected.contains(id));
                rsx! {
                    label { class: "flex items-center justify-center p-1 cursor-pointer",
                        input {
                            r#type: "checkbox",
                            checked,
                            // With no row there is nothing to check. React takes the check away again, and here
                            // the browser is told not to set it.
                            onclick: move |event| {
                                if is_empty {
                                    event.prevent_default();
                                    select_all.call(Vec::new());
                                }
                            },
                            onchange: move |_| select_all.call(ids.clone()),
                            class: "w-3 h-3 accent-accent-fg cursor-pointer",
                            "data-testid": "backlog-select-all",
                        }
                    }
                }
            })),
            ..BacklogColumn::new("select", "", move |item| {
                let checked = selected_ids.contains(&item.id);
                let id = item.id.clone();
                rsx! {
                    label {
                        class: "flex items-center justify-center p-1 cursor-pointer",
                        onclick: move |event| page::stop(&event),
                        input {
                            r#type: "checkbox",
                            checked,
                            onchange: move |_| toggle_selected.call(id.clone()),
                            class: "w-3 h-3 accent-accent-fg cursor-pointer",
                            "data-testid": "backlog-task-checkbox",
                        }
                    }
                }
            })
        };
        let priority = BacklogColumn {
            width_px: Some(priority_width),
            sort_value: Some(TableFn::new(|item: &Shared<BacklogTask>| {
                Some(SortValue::Number(item.priority.get()))
            })),
            ..BacklogColumn::new("priority", priority_header, |item| {
                rsx! {
                    PriorityBadge { priority: item.priority.as_i64().unwrap_or_default(), show_none: true }
                }
            })
        };
        let title = BacklogColumn {
            width: "min-w-[300px]",
            sort_value: Some(TableFn::new(|item: &Shared<BacklogTask>| {
                Some(SortValue::Text(item.title.to_lowercase()))
            })),
            ..BacklogColumn::new("title", t!("Title", context: "column header"), |item| {
                title(item)
            })
        };
        let labels = BacklogColumn {
            width_px: Some(LABELS_WIDTH_PX),
            ..BacklogColumn::new(
                "labels",
                t!("Labels", context: "column header"),
                move |item| {
                    if item.labels.is_empty() {
                        return VNode::empty();
                    }
                    rsx! {
                        BacklogLabels {
                            labels: item.labels.clone(),
                            label_colors: label_colors.clone(),
                            font_family: font_family.clone(),
                            text: text.clone(),
                        }
                    }
                },
            )
        };
        let updated = BacklogColumn {
            width_px: Some(updated_width),
            // The first click has the newest on top.
            initial_sort_direction: Some(SortDirection::Desc),
            sort_value: Some(TableFn::new(|item: &Shared<BacklogTask>| {
                Some(SortValue::Text(item.updated_at.clone()))
            })),
            ..BacklogColumn::new("updated", updated_header, |item| updated(item))
        };
        let actions = BacklogColumn {
            width_px: Some(ACTIONS_WIDTH_PX),
            ..BacklogColumn::new("actions", "", move |item| {
                rsx! {
                    BacklogRowActions {
                        item_id: item.id.clone(),
                        menu_open: menu_item_id.as_ref() == Some(&item.id),
                        onopenmenu: open_row_menu,
                    }
                }
            })
        };
        vec![select, priority, title, labels, updated, actions]
    })
}
