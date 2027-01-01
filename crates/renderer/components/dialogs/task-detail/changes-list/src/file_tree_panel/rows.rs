//! The rows of the file list, and the list that draws only those in sight.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_i18n::t;
use kangentic_shared_types::{
    AppConfigDiffFileSort, ChangesFileGroup, GitStageFilesInputPaths, GitStageFilesInputPathsAll,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::CountBadge;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::page::{self, Resized, SizeWatch, use_element_ref};
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN, CHEVRON_RIGHT, MINUS, PLUS};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_text::look::tooltip::tip_label;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::tree::{
    Expansion, ExpansionCommand, FileSection, FlatDirectoryRow, FlatFileRow, FlatGroupRow, FlatRow,
    FlatSectionRow, PickedFiles, RowPress, all_directory_keys, base_name, flat_rows, section_trees,
};
use super::{FileTreeStaging, true_false};
use crate::file_status::file_status_config;
use crate::styles::pixels;

const ROW_HEIGHT: f64 = 26.0;
/// Rows drawn above and below those in sight.
const OVERSCAN: usize = 5;

/// A right-click on the row of a file.
#[derive(Debug, Clone, PartialEq)]
pub struct RowMenu {
    pub row: FlatFileRow,
    /// From the corner of the window.
    pub x: f64,
    pub y: f64,
}

#[component]
pub fn GroupRowView(row: FlatGroupRow, first: bool) -> Element {
    let class = if first {
        "flex w-full items-end gap-1.5 px-2 pb-1 select-none "
    } else {
        "flex w-full items-end gap-1.5 px-2 pb-1 select-none border-t border-edge-subtle"
    };
    rsx! {
        div {
            class,
            style: "height:{ROW_HEIGHT}px",
            "data-testid": "changes-group-row",
            "data-status": row.status.as_str(),
            span { class: "inline-flex items-center gap-1.5 text-fg-faint",
                span { class: "text-[11px] font-semibold uppercase tracking-wider leading-none",
                    {file_status_config(row.status).label.show()}
                }
                CountBadge { count: row.count, test_id: "changes-group-count" }
            }
        }
    }
}

#[component]
pub fn SectionRowView(
    row: FlatSectionRow,
    first: bool,
    staging: Option<FileTreeStaging>,
) -> Element {
    let class = if first {
        "flex w-full items-end gap-1.5 pl-2 pr-1 pb-0.5 select-none "
    } else {
        "flex w-full items-end gap-1.5 pl-2 pr-1 pb-0.5 select-none border-t border-edge-subtle"
    };
    let is_staged = row.group == ChangesFileGroup::Staged;
    let label = if is_staged {
        t!("Staged Changes")
    } else {
        t!("Changes")
    };
    rsx! {
        div {
            class,
            style: "height:{ROW_HEIGHT}px",
            "data-testid": "changes-section-row",
            "data-group": row.group.as_str(),
            span { class: "inline-flex min-w-0 items-center gap-1.5 pb-0.5 text-fg-faint",
                span { class: "truncate text-[11px] font-semibold uppercase tracking-wider leading-none", {label} }
                CountBadge { count: row.count, test_id: "changes-section-count" }
            }
            if let Some(staging) = staging {
                {stage_all_button(staging, is_staged)}
            }
        }
    }
}

fn stage_all_button(staging: FileTreeStaging, is_staged: bool) -> Element {
    let action = if is_staged {
        t!("Unstage all")
    } else {
        t!("Stage all")
    };
    let FileTreeStaging {
        busy,
        disabled_reason,
        stage,
        ..
    } = staging;
    let is_off = disabled_reason.is_some();
    rsx! {
        Tooltip {
            label: tip_label(is_off, disabled_reason.as_deref(), Some(&action)),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| {
                        stage.call((GitStageFilesInputPaths::All(GitStageFilesInputPathsAll::All), !is_staged));
                    },
                    disabled: is_off || busy,
                    "aria-label": action.clone(),
                    "data-testid": if is_staged { "changes-unstage-all" } else { "changes-stage-all" },
                    class: "ml-auto flex-shrink-0 rounded p-1 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg disabled:cursor-default disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-fg-muted",
                    ..tip,
                    Icon { icon: if is_staged { MINUS } else { PLUS }, size: 14.0 }
                }
            },
        }
    }
}

fn padding_left(depth: usize) -> usize {
    depth * 12 + 8
}

#[component]
pub fn DirectoryRowView(
    row: FlatDirectoryRow,
    expanded: bool,
    on_toggle: EventHandler<String>,
) -> Element {
    let FlatDirectoryRow {
        name,
        expansion_key,
        depth,
        ..
    } = row;
    rsx! {
        button {
            onclick: move |_| on_toggle.call(expansion_key.clone()),
            "data-testid": "changes-directory-row",
            class: "flex items-center gap-1 w-full px-2 text-xs text-fg-muted hover:bg-surface-raised/50 transition-colors",
            style: "padding-left:{padding_left(depth)}px;height:{ROW_HEIGHT}px",
            Icon { icon: if expanded { CHEVRON_DOWN } else { CHEVRON_RIGHT }, size: 12.0 }
            span { class: "font-medium truncate",
                "{name}"
                "/"
            }
        }
    }
}

/// The added and the removed lines, where there are any.
fn line_counts(row: &FlatFileRow) -> Element {
    let file = &row.file;
    if file.binary || !(file.insertions > 0.0 || file.deletions > 0.0) {
        return rsx! {};
    }
    rsx! {
        span { class: "ml-auto flex-shrink-0 flex items-center justify-end gap-1 min-w-[52px] text-[11px] tabular-nums",
            if file.insertions > 0.0 {
                span { class: "text-green-400",
                    "+"
                    "{file.insertions}"
                }
            }
            if file.deletions > 0.0 {
                span { class: "text-red-400",
                    "-"
                    "{file.deletions}"
                }
            }
        }
    }
}

#[component]
pub fn FileRowView(
    row: FlatFileRow,
    is_selected: bool,
    is_picked: bool,
    viewed: bool,
    /// Whether the row shows the whole path.
    flat: bool,
    on_row_click: EventHandler<RowPress>,
    on_toggle_viewed: EventHandler<String>,
    on_context_menu: EventHandler<RowMenu>,
    on_open_in_new_window: Option<EventHandler<String>>,
) -> Element {
    let status = file_status_config(row.file.status);
    let path = row.file.path.clone();
    let shown_name = if flat {
        path.clone()
    } else {
        base_name(&path).to_owned()
    };
    let row_class = match (is_selected, is_picked) {
        (true, _) => "group flex items-stretch w-full transition-colors bg-accent/15",
        (false, true) => "group flex items-stretch w-full transition-colors bg-accent/10",
        (false, false) => {
            "group flex items-stretch w-full transition-colors hover:bg-surface-raised/50"
        }
    };
    let text_class = if is_selected {
        "text-fg"
    } else {
        "text-fg-secondary"
    };
    let faded_class = if viewed { "opacity-45" } else { "" };
    let icon_class = format!("flex-shrink-0 {}", status.color_class);
    let viewed_label = if viewed {
        t!("Mark as not viewed")
    } else {
        t!("Mark as viewed")
    };
    let box_class = if viewed {
        "flex items-center justify-center w-3.5 h-3.5 rounded border transition-colors bg-accent-emphasis border-accent-emphasis text-accent-on"
    } else {
        "flex items-center justify-center w-3.5 h-3.5 rounded border transition-colors border-edge-input text-transparent group-hover:border-fg-muted"
    };
    let toggled = path.clone();
    let tip = t!(
        "{statusLabel}: {filePath}",
        statusLabel = status.label.show(),
        filePath = path.as_str()
    );
    let shown_path = path.clone();
    let group = row.group.map(|group| group.as_str());
    rsx! {
        div {
            class: row_class,
            style: "height:{ROW_HEIGHT}px",
            "data-testid": "changes-file-row",
            "data-path": shown_path,
            "data-group": group,
            "data-selected": true_false(is_selected),
            "data-picked": true_false(is_picked),
            Tooltip {
                label: tip,
                draw: move |tip: Vec<Attribute>| {
                    let (pressed, opened, asked) = (row.clone(), path.clone(), row.clone());
                    rsx! {
                        button {
                            onclick: move |event| {
                                let held = page::click_modifiers(&event);
                                on_row_click.call(RowPress {
                                    row: pressed.clone(),
                                    toggle: held.ctrl_key || held.meta_key,
                                    shift: held.shift_key,
                                });
                            },
                            ondoubleclick: move |_| {
                                if let Some(on_open) = on_open_in_new_window {
                                    on_open.call(opened.clone());
                                }
                            },
                            oncontextmenu: move |event| {
                                event.prevent_default();
                                let at = event.client_coordinates();
                                on_context_menu.call(RowMenu {
                                    row: asked.clone(),
                                    x: at.x,
                                    y: at.y,
                                });
                            },
                            class: "flex items-center gap-1.5 min-w-0 flex-1 px-2 text-xs transition-opacity duration-150 outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent {text_class} {faded_class}",
                            style: "padding-left:{padding_left(row.depth)}px",
                            ..tip,
                            Icon { icon: status.icon.clone(), size: 12.0, class: icon_class.clone() }
                            span { class: "truncate", {shown_name.clone()} }
                            {line_counts(&row)}
                        }
                    }
                },
            }
            Tooltip {
                label: viewed_label.clone(),
                draw: move |tip: Vec<Attribute>| {
                    let path = toggled.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| on_toggle_viewed.call(path.clone()),
                            "aria-label": viewed_label.clone(),
                            "aria-pressed": true_false(viewed),
                            "data-testid": "changes-viewed-toggle",
                            "data-path": toggled.clone(),
                            class: "flex-shrink-0 flex items-center px-2",
                            ..tip,
                            span { class: box_class,
                                Icon { icon: CHECK, size: 10.0, stroke_width: 3.0 }
                            }
                        }
                    }
                },
            }
        }
    }
}

/// Which rows of the list are drawn: from the first number up to the second.
fn rows_in_sight(scroll_top: f64, height: f64) -> (usize, usize) {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count of rows, and never below zero"
    )]
    let whole = |rows: f64| rows.max(0.0) as usize;
    let first = whole((scroll_top / ROW_HEIGHT).floor());
    let last = whole(((scroll_top + height) / ROW_HEIGHT).ceil());
    (first.saturating_sub(OVERSCAN), last + OVERSCAN)
}

/// How high this many rows are.
fn height_of(rows: usize) -> String {
    pixels(rows as f64 * ROW_HEIGHT)
}

/// The files under their folders, or one below the other.
#[component]
pub fn VirtualizedFileTree(
    sections: Shared<Vec<FileSection>>,
    selected_file: Option<String>,
    selected_group: ChangesFileGroup,
    picked_files: Option<PickedFiles>,
    viewed_files: Shared<IndexSet<String>>,
    sort: AppConfigDiffFileSort,
    flat: bool,
    expansion_command: ExpansionCommand,
    /// With every row of the list, for a Shift click.
    on_row_click: EventHandler<(RowPress, Shared<Vec<FlatRow>>)>,
    on_toggle_viewed: EventHandler<String>,
    on_context_menu: EventHandler<RowMenu>,
    on_open_in_new_window: Option<EventHandler<String>>,
    staging: Option<FileTreeStaging>,
) -> Element {
    let trees = use_memo_with((sections, sort), |(sections, sort)| {
        Shared::new(section_trees(sections, *sort))
    });
    let all = use_memo_with(trees.clone(), |trees| {
        Shared::new(all_directory_keys(trees))
    });
    let expansion = use_hook(|| Rc::new(RefCell::new(Expansion::new(&all, expansion_command))));
    let redraw = use_hook(schedule_update);
    expansion.borrow_mut().follow(&all, expansion_command);
    let expanded: Shared<HashSet<String>> = expansion.borrow().expanded().clone();
    let toggle_directory = use_callback(move |key: String| {
        expansion.borrow_mut().toggle(&key);
        redraw();
    });
    let rows = use_memo_with(
        (trees, flat, sort, expanded.clone()),
        |(trees, flat, sort, expanded)| Shared::new(flat_rows(trees, *flat, *sort, expanded)),
    );
    let click_rows = rows.clone();
    let row_click =
        use_callback(move |press: RowPress| on_row_click.call((press, click_rows.clone())));

    let container = use_element_ref();
    let mut scroll_top = use_signal(|| 0.0_f64);
    let mut height = use_signal(|| 0.0_f64);
    let in_sight = use_memo(move || rows_in_sight(scroll_top(), height()));
    use_effect_on((), {
        let container = container.clone();
        move |()| {
            let watch = SizeWatch::of_each(move |resized| {
                for Resized {
                    element,
                    height: whole,
                } in resized
                {
                    // As `contentRect` has it, which leaves out the bar that scrolls sideways.
                    let bar = element
                        .dyn_ref::<HtmlElement>()
                        .map_or(0, |list| list.offset_height() - list.client_height());
                    height.set(whole - f64::from(bar));
                }
            });
            if let (Some(watch), Some(container)) = (&watch, container.get()) {
                watch.watch(&container);
            }
            watch
        }
    });
    let (start, end) = in_sight();
    let end = end.min(rows.len());
    let visible = rows.get(start..end).unwrap_or_default();
    let keys = unique_keys(visible.iter().map(FlatRow::key));
    let drawn = visible
        .iter()
        .zip(keys)
        .enumerate()
        .map(|(index, (row, key))| {
            let first = start + index == 0;
            match row.clone() {
                FlatRow::Directory(row) => rsx! {
                    DirectoryRowView {
                        key: "{key}",
                        expanded: expanded.contains(&row.expansion_key),
                        row,
                        on_toggle: toggle_directory,
                    }
                },
                FlatRow::Group(row) => rsx! {
                    GroupRowView { key: "{key}", row, first }
                },
                FlatRow::Section(row) => rsx! {
                    SectionRowView { key: "{key}", row, first, staging: staging.clone() }
                },
                FlatRow::File(row) => {
                    let path = &row.file.path;
                    let is_selected = selected_file.as_ref() == Some(path)
                        && row.group.is_none_or(|group| group == selected_group);
                    let is_picked = picked_files.as_ref().is_some_and(|picked| {
                        row.group == Some(picked.group) && picked.paths.contains(path)
                    });
                    rsx! {
                        FileRowView {
                            key: "{key}",
                            is_selected,
                            is_picked,
                            viewed: viewed_files.contains(path),
                            row,
                            flat,
                            on_row_click: row_click,
                            on_toggle_viewed,
                            on_context_menu,
                            on_open_in_new_window,
                        }
                    }
                }
            }
        });
    let scrolled = container.clone();
    rsx! {
        div {
            onmounted: move |event| container.keep(&event),
            class: "flex-1 overflow-y-auto",
            onscroll: move |_| {
                if let Some(container) = scrolled.get() {
                    scroll_top.set(page::scroll_offset(&container, "scrollTop"));
                }
            },
            div { style: "height:{height_of(rows.len())};position:relative",
                div { style: "position:absolute;top:{height_of(start)};left:0;right:0", {drawn} }
            }
        }
    }
}
