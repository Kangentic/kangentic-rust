use std::cmp::Ordering;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_i18n::{compare_text, t};
use kangentic_shared_domain::js;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN, SEARCH};

use crate::Tooltip;
use crate::overlays::overlay_popover::OverlayPopover;
use crate::overlays::popover_position::{PopoverOptions, use_popover_position};
use crate::overlays::portal::Draw;
use crate::page::{self, use_element_ref};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProjectsPickerItem {
    pub id: String,
    pub name: String,
    /// Milliseconds since 1970.
    pub last_activity_ms: Option<f64>,
    pub count: Option<u32>,
    pub count_tip: Option<String>,
}

/// The open project, then the ones something happened in last.
#[must_use]
pub fn order_projects(
    projects: &[ProjectsPickerItem],
    open_project_id: Option<&str>,
) -> Vec<ProjectsPickerItem> {
    let mut ordered = projects.to_vec();
    let is_open = |project: &ProjectsPickerItem| Some(project.id.as_str()) == open_project_id;
    let active_at = |project: &ProjectsPickerItem| project.last_activity_ms.unwrap_or_default();
    ordered.sort_by(|left, right| {
        is_open(right).cmp(&is_open(left)).then_with(|| {
            let by_recency = active_at(right)
                .partial_cmp(&active_at(left))
                .unwrap_or(Ordering::Equal);
            by_recency.then_with(|| compare_text(&left.name, &right.name))
        })
    });
    ordered
}

/// What the closed picker says.
#[must_use]
pub fn scope_label(selected_ids: &[String], selectable: &[ProjectsPickerItem]) -> String {
    if let [only] = selected_ids {
        let project = selectable.iter().find(|project| project.id == *only);
        return project.map_or_else(|| t!("1 project"), |project| project.name.clone());
    }
    if selectable.len() > 1
        && selectable
            .iter()
            .all(|project| selected_ids.contains(&project.id))
    {
        return t!("All projects");
    }
    t!(
        "{selectedCount, plural, one {# project} other {# projects}}",
        selectedCount = selected_ids.len()
    )
}

/// The row an arrow key goes to from the row at `from`.
fn row_for_step(from: Option<usize>, is_down: bool, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match (from, is_down) {
        (None, true) => 0,
        (None, false) => last,
        (Some(from), true) => last.min(from + 1),
        (Some(from), false) => from.saturating_sub(1),
    })
}

/// Picks one or more projects. The last one that is picked cannot be taken away.
#[component]
pub fn ProjectsPicker(
    projects: Vec<ProjectsPickerItem>,
    open_project_id: Option<String>,
    selected_ids: Vec<String>,
    onchange: EventHandler<Vec<String>>,
    /// Those that cannot be picked stand under a head of their own. Without it all can.
    #[props(into)]
    is_selectable: Option<Draw<ProjectsPickerItem, bool>>,
    unselectable_label: Option<String>,
    unselectable_tip: Option<String>,
    /// Those that are picked but do not show yet.
    #[props(default)]
    pending_ids: Vec<String>,
    pending_label: Option<String>,
    #[props(into)] test_id_prefix: String,
    #[props(default = "w-full".to_owned())] trigger_class: String,
) -> Element {
    let mut open = use_signal(|| false);
    let mut query = use_signal(String::new);
    let mut close = move || {
        open.set(false);
        query.set(String::new());
    };
    let trigger = use_element_ref();
    let menu = use_element_ref();
    let search = use_element_ref();
    use_popover_position(&trigger, &menu, open(), PopoverOptions::FIXED);
    page::use_outside_press(open(), [&trigger, &menu], close);
    page::use_escape(open(), {
        let trigger = trigger.clone();
        move |event| {
            event.stop_propagation();
            close();
            if let Some(trigger) = trigger.get() {
                page::focus(&trigger);
            }
        }
    });
    use_effect({
        let search = search.clone();
        move || {
            if let (true, Some(search)) = (open(), search.get()) {
                page::focus(&search);
            }
        }
    });

    let ordered = order_projects(&projects, open_project_id.as_deref());
    let can_pick = |project: &ProjectsPickerItem| {
        is_selectable
            .as_ref()
            .is_none_or(|is_selectable| is_selectable.with(project.clone()))
    };
    let (selectable, unselectable): (Vec<_>, Vec<_>) = ordered.into_iter().partition(can_pick);
    let wanted = js::trim(&query.read()).to_lowercase();
    let matches = |project: &&ProjectsPickerItem| project.name.to_lowercase().contains(&wanted);
    let shown_selectable: Vec<ProjectsPickerItem> =
        selectable.iter().filter(matches).cloned().collect();
    let shown_unselectable: Vec<ProjectsPickerItem> =
        unselectable.iter().filter(matches).cloned().collect();
    let has_nothing = shown_selectable.is_empty() && shown_unselectable.is_empty();
    let selected: IndexSet<String> = selected_ids.iter().cloned().collect();

    let toggle = {
        let (selected, selected_ids) = (selected.clone(), selected_ids.clone());
        use_callback(move |project_id: String| {
            if !selected.contains(&project_id) {
                onchange.call(selected_ids.iter().cloned().chain([project_id]).collect());
            } else if selected.len() > 1 {
                onchange.call(
                    selected_ids
                        .iter()
                        .filter(|id| **id != project_id)
                        .cloned()
                        .collect(),
                );
            }
        })
    };
    let move_focus = {
        let menu = menu.clone();
        move |from: Option<web_sys::Element>, is_down: bool| {
            let rows = menu
                .get()
                .map(|menu| page::all_in(&menu, "[data-picker-row]:not(:disabled)"));
            let rows = rows.unwrap_or_default();
            let at = from.and_then(|from| rows.iter().position(|row| *row == from));
            if let Some(next) = row_for_step(at, is_down, rows.len()) {
                page::focus(&rows[next]);
            }
        }
    };
    let search_keydown = {
        let move_focus = move_focus.clone();
        move |event: KeyboardEvent| {
            if event.key() == Key::ArrowDown {
                event.prevent_default();
                move_focus(None, true);
            }
        }
    };
    let list_keydown = move |event: KeyboardEvent| {
        let is_down = event.key() == Key::ArrowDown;
        if is_down || event.key() == Key::ArrowUp {
            event.prevent_default();
            move_focus(page::focused(), is_down);
        }
    };

    let label = scope_label(&selected_ids, &selectable);
    let (selected_count, selectable_count) = (selected_ids.len(), selectable.len());
    let open_id =
        open_project_id.filter(|open_id| selectable.iter().any(|project| project.id == *open_id));
    let all_ids: Vec<String> = selectable
        .iter()
        .map(|project| project.id.clone())
        .collect();
    let is_everything_picked = all_ids.iter().all(|id| selected.contains(id));
    let none_tip = if open_id.is_some() {
        t!("Just the open project")
    } else {
        String::new()
    };
    let only: Vec<String> = open_id
        .or_else(|| all_ids.first().cloned())
        .into_iter()
        .collect();
    let none_test_id = format!("{test_id_prefix}-none");
    let edge = if open() {
        "border-accent"
    } else {
        "border-edge-input focus:border-accent"
    };
    rsx! {
        div { class: "relative {trigger_class}",
            button {
                onmounted: move |event| trigger.keep(&event),
                r#type: "button",
                onclick: move |_| if open() { close() } else { open.set(true) },
                "aria-haspopup": "listbox",
                "aria-expanded": "{open}",
                class: "flex w-full items-center gap-2 rounded border bg-surface-control py-1.5 pl-3 pr-2.5 text-left text-sm text-fg-tertiary cursor-pointer select-none focus:outline-none {edge}",
                "data-testid": test_id_prefix.clone(),
                span { class: "min-w-0 flex-1 truncate", {label} }
                span { class: "flex-shrink-0 text-[11px] tabular-nums text-fg-faint",
                    {t!("{selectedCount} of {selectableCount}", selectedCount = selected_count, selectableCount = selectable_count)}
                }
                Icon { icon: CHEVRON_DOWN, size: 14.0, class: "flex-shrink-0 text-fg-muted" }
            }
            OverlayPopover {
                open: open(),
                popover: menu,
                portal: true,
                transform_origin: "top center",
                class: "fixed z-[2147483646] flex max-h-[min(26rem,var(--popover-available-height,26rem))] w-72 flex-col overflow-hidden rounded-lg border border-edge bg-surface-raised shadow-xl",
                "data-testid": "{test_id_prefix}-menu",
                div { class: "relative m-2 mb-1.5",
                    Icon {
                        icon: SEARCH,
                        size: 12.0,
                        class: "pointer-events-none absolute left-2 top-1/2 -translate-y-1/2 text-fg-muted",
                    }
                    input {
                        onmounted: move |event| search.keep(&event),
                        value: query(),
                        oninput: move |event| query.set(event.value()),
                        onkeydown: search_keydown,
                        placeholder: t!("Find a project"),
                        "aria-label": t!("Find a project"),
                        class: "w-full rounded border border-edge-input bg-surface py-1 pl-7 pr-2 text-xs text-fg placeholder:text-fg-muted outline-none focus:border-accent",
                        "data-testid": "{test_id_prefix}-search",
                    }
                }
                div { class: "flex items-center gap-1 px-3 pb-1.5 text-[11px] text-fg-muted",
                    span { class: "flex-1",
                        {t!("{selectedCount} of {selectableCount} shown", selectedCount = selected_count, selectableCount = selectable_count)}
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| onchange.call(all_ids.clone()),
                        disabled: is_everything_picked,
                        class: "rounded px-1.5 py-0.5 hover:bg-surface-hover hover:text-fg disabled:opacity-40 disabled:hover:bg-transparent cursor-pointer disabled:cursor-default",
                        "data-testid": "{test_id_prefix}-all",
                        {t!("All")}
                    }
                    Tooltip {
                        label: none_tip,
                        draw: move |tip: Vec<Attribute>| {
                            let only = only.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| onchange.call(only.clone()),
                                    disabled: selected_count == 1,
                                    class: "rounded px-1.5 py-0.5 hover:bg-surface-hover hover:text-fg disabled:opacity-40 disabled:hover:bg-transparent cursor-pointer disabled:cursor-default",
                                    "data-testid": none_test_id.clone(),
                                    ..tip,
                                    {t!("None")}
                                }
                            }
                        },
                    }
                }
                div {
                    class: "min-h-0 flex-1 overflow-y-auto pb-1.5",
                    role: "listbox",
                    "aria-multiselectable": "true",
                    "aria-label": t!("Projects"),
                    onkeydown: list_keydown,
                    if has_nothing {
                        p { class: "px-3 py-2 text-xs text-fg-muted", {t!("No project matches that.")} }
                    }
                    for project in shown_selectable {
                        {
                            let is_on = selected.contains(&project.id);
                            let pending = pending_label.clone();
                            let pending = pending.filter(|_| is_on && pending_ids.contains(&project.id));
                            rsx! {
                                PickerRow { key: "{project.id}", project, is_on, pending, ontoggle: toggle, test_id: "{test_id_prefix}-row" }
                            }
                        }
                    }
                    if !shown_unselectable.is_empty() {
                        div { class: "mx-3 mb-1 mt-1.5 border-t border-edge pt-2 text-[11px] font-semibold uppercase tracking-wide text-fg-muted",
                            {unselectable_label}
                        }
                        for project in shown_unselectable {
                            UnselectableRow {
                                key: "{project.id}",
                                project,
                                tip_text: unselectable_tip.clone().unwrap_or_default(),
                                test_id: "{test_id_prefix}-row-unselectable",
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PickerRow(
    project: ProjectsPickerItem,
    is_on: bool,
    pending: Option<String>,
    ontoggle: EventHandler<String>,
    test_id: String,
) -> Element {
    let look = if is_on {
        "border-accent bg-accent text-accent-on"
    } else {
        "border-edge-input"
    };
    let pending = pending.filter(|pending| !pending.is_empty());
    let id = project.id.clone();
    rsx! {
        button {
            r#type: "button",
            role: "option",
            "aria-selected": "{is_on}",
            "data-picker-row": "true",
            onclick: move |_| ontoggle.call(id.clone()),
            class: "flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs text-fg hover:bg-surface-hover focus:bg-surface-hover focus:outline-none cursor-pointer",
            "data-testid": test_id,
            "data-project-id": project.id,
            span {
                class: "flex h-3.5 w-3.5 flex-shrink-0 items-center justify-center rounded-[3px] border {look}",
                "aria-hidden": "true",
                if is_on {
                    Icon { icon: CHECK, size: 10.0, stroke_width: 3.0 }
                }
            }
            span { class: "min-w-0 flex-1 truncate", {project.name} }
            if let Some(pending) = pending {
                span { class: "flex-shrink-0 text-[11px] text-fg-muted", {pending} }
            }
            if let Some(count) = project.count {
                Tooltip {
                    label: project.count_tip.unwrap_or_default(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "flex-shrink-0 text-[11px] tabular-nums text-fg-faint", ..tip, "{count}" }
                    },
                }
            }
        }
    }
}

#[component]
fn UnselectableRow(project: ProjectsPickerItem, tip_text: String, test_id: String) -> Element {
    rsx! {
        Tooltip {
            label: tip_text,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    role: "option",
                    "aria-selected": "false",
                    "aria-disabled": "true",
                    disabled: true,
                    "data-picker-row": "true",
                    class: "flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs text-fg-muted cursor-default",
                    "data-testid": test_id.clone(),
                    ..tip,
                    span {
                        class: "h-3.5 w-3.5 flex-shrink-0 rounded-[3px] border border-edge",
                        "aria-hidden": "true",
                    }
                    span { class: "min-w-0 flex-1 truncate", {project.name.clone()} }
                    if let Some(count) = project.count {
                        span { class: "flex-shrink-0 text-[11px] tabular-nums", "{count}" }
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_stays_in_the_list() {
        assert_eq!(row_for_step(None, true, 3), Some(0));
        assert_eq!(row_for_step(None, false, 3), Some(2));
        assert_eq!(row_for_step(Some(2), true, 3), Some(2));
        assert_eq!(row_for_step(Some(0), false, 3), Some(0));
        assert_eq!(row_for_step(Some(1), true, 3), Some(2));
        assert_eq!(row_for_step(None, true, 0), None);
    }

    fn item(id: &str, name: &str, last_activity_ms: Option<f64>) -> ProjectsPickerItem {
        ProjectsPickerItem {
            id: id.to_owned(),
            name: name.to_owned(),
            last_activity_ms,
            ..ProjectsPickerItem::default()
        }
    }

    /// The cases of `tests/unit/projects-picker-helpers.test.ts`.
    #[test]
    fn the_open_project_is_first_and_the_rest_go_by_their_last_work() {
        let ids = |projects: &[ProjectsPickerItem], open: Option<&str>| {
            let ordered = order_projects(projects, open);
            ordered
                .into_iter()
                .map(|project| project.id)
                .collect::<Vec<_>>()
        };
        let one = [
            item("a", "Alpha", Some(900.0)),
            item("b", "Beta", Some(1.0)),
            item("c", "Gamma", Some(500.0)),
        ];
        assert_eq!(ids(&one, Some("b")), ["b", "a", "c"]);
        assert_eq!(ids(&one, None), ["a", "c", "b"]);
        let ties = [
            item("z", "Zulu", Some(50.0)),
            item("n", "None", None),
            item("a", "Alpha", Some(50.0)),
            item("u", "Unset", None),
        ];
        assert_eq!(ids(&ties, None), ["a", "z", "n", "u"]);
    }

    #[test]
    fn the_closed_picker_names_one_project_and_counts_several() {
        let label = |selected: &[&str], projects: &[ProjectsPickerItem]| {
            let selected: Vec<String> = selected.iter().map(|&id| id.to_owned()).collect();
            scope_label(&selected, projects)
        };
        let projects = [
            item("a", "Alpha", None),
            item("b", "Beta", None),
            item("c", "Gamma", None),
        ];
        assert_eq!(label(&["b"], &projects), "Beta");
        assert_eq!(label(&["a", "b"], &projects), "2 projects");
        assert_eq!(label(&["a", "b", "c"], &projects), "All projects");
        assert_eq!(label(&["a", "b"], &projects[..1]), "2 projects");
    }
}
