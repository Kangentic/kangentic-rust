//! The columns of the board manager, at its left: the profile, the overview, and a list that is dragged into order.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{OrUnknown, SwimlaneRole};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::isolated_badge::IsolatedIcon;
use kangentic_ui_common::marks::swimlane_icons::ColumnIcon;
use kangentic_ui_common::page::WebEvent;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::{
    CollisionInput, Direction, DragArea, DragEvent, DragId, DragItemOptions, SortableList,
    use_drag_item,
};
use kangentic_ui_kit::icon::{BOT, COLUMNS_3, COLUMNS_3_COG, GRIP_VERTICAL, PLUS};
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;
use wasm_bindgen::JsCast;

use crate::column::column_mark::ColumnMark;

/// The id of "All columns".
pub const ALL_COLUMNS_ID: &str = "overview";

#[derive(Debug, Clone, PartialEq)]
pub struct RailRow {
    pub id: String,
    pub name: String,
    /// The name that is saved, or that of a new column.
    pub tab_name: String,
    pub color: String,
    pub icon: Option<String>,
    pub role: Option<OrUnknown<SwimlaneRole>>,
    pub dirty: bool,
    pub agent_override_label: Option<String>,
    pub isolated: bool,
    /// How many of its automations would run, of every trigger.
    pub automation_count: usize,
}

impl RailRow {
    fn is_todo(&self) -> bool {
        self.role
            .as_ref()
            .is_some_and(|role| *role == SwimlaneRole::Todo)
    }
}

/// The order after `active` was dropped on `over`. To Do is always first.
fn reordered(rows: &[RailRow], active: &str, over: &str) -> Option<Vec<String>> {
    let (todo, mut sortable): (Vec<&RailRow>, Vec<&RailRow>) =
        rows.iter().partition(|row| row.is_todo());
    let place = |id: &str| sortable.iter().position(|row| row.id == id);
    let (from, to) = (place(active)?, place(over)?);
    if from == to {
        return None;
    }
    let moved = sortable.remove(from);
    sortable.insert(to, moved);
    let order = todo.into_iter().take(1).chain(sortable);
    Some(order.map(|row| row.id.clone()).collect())
}

/// The next of these ids after or before the active one, and around the end.
fn neighbour(ids: &[&str], active: &str, is_next: bool) -> Option<String> {
    let index = ids.iter().position(|id| *id == active)?;
    let step = if is_next { 1 } else { ids.len() - 1 };
    ids.get((index + step) % ids.len())
        .map(|id| (*id).to_owned())
}

#[component]
pub fn ColumnRail(
    rows: Vec<RailRow>,
    /// A column, or [`ALL_COLUMNS_ID`].
    active_id: String,
    onselect: EventHandler<String>,
    onselectoverview: EventHandler<()>,
    onreorder: EventHandler<Vec<String>>,
    onaddcolumn: EventHandler<()>,
    profile_bar: Option<Element>,
    /// A profile is shown. Every profile has the same columns in the same order.
    #[props(default)]
    structure_locked: bool,
) -> Element {
    let is_overview = active_id == ALL_COLUMNS_ID;
    let rows = Rc::new(rows);
    let drop = use_callback({
        let rows = Rc::clone(&rows);
        move |event: DragEvent| {
            let Some(over) = event.over else {
                return;
            };
            if let Some(order) = reordered(&rows, &event.active.id, &over.id) {
                onreorder.call(order);
            }
        }
    });
    let key_pressed = {
        let (rows, active_id) = (Rc::clone(&rows), active_id.clone());
        move |event: KeyboardEvent| {
            let is_next = match event.key() {
                Key::ArrowDown => true,
                Key::ArrowUp => false,
                _ => return,
            };
            // A grip that has the focus moves its row with these keys.
            let target = event.web().and_then(|event| event.target());
            let target = target.and_then(|target| target.dyn_into::<web_sys::Element>().ok());
            if target
                .is_some_and(|target| matches!(target.closest("[data-drag-handle]"), Ok(Some(_))))
            {
                return;
            }
            event.prevent_default();
            let ids: Vec<&str> = [ALL_COLUMNS_ID]
                .into_iter()
                .chain(rows.iter().map(|row| row.id.as_str()))
                .collect();
            match neighbour(&ids, &active_id, is_next) {
                Some(id) if id == ALL_COLUMNS_ID => onselectoverview.call(()),
                Some(id) => onselect.call(id),
                None => {}
            }
        }
    };
    let todo = rows.iter().find(|row| row.is_todo()).cloned();
    let sortable: Vec<RailRow> = rows.iter().filter(|row| !row.is_todo()).cloned().collect();
    let ids: Vec<DragId> = sortable
        .iter()
        .map(|row| DragId::from(row.id.as_str()))
        .collect();
    let overview_look = if is_overview {
        "bg-surface-hover text-fg"
    } else {
        "text-fg-muted hover:text-fg hover:bg-surface-hover/60"
    };
    rsx! {
        div {
            role: "tablist",
            "aria-orientation": "vertical",
            onkeydown: key_pressed,
            class: "w-[224px] flex-shrink-0 border-r border-edge/60 bg-surface/40 flex flex-col",
            {profile_bar}
            div { class: "flex-shrink-0 border-b border-edge/50 px-2 pt-3 pb-2",
                div { class: "px-2 pb-1.5 text-[11px] uppercase tracking-wide text-fg-faint", {t!("Overview")} }
                button {
                    r#type: "button",
                    role: "tab",
                    "aria-selected": "{is_overview}",
                    onclick: move |_| onselectoverview.call(()),
                    "data-testid": "board-manager-tab-all",
                    class: "flex items-center gap-2 w-full px-2 py-1.5 rounded text-xs transition-colors {overview_look}",
                    Icon { icon: COLUMNS_3, size: 14.0, class: "flex-shrink-0" }
                    {t!("All columns")}
                }
            }
            div { class: "pl-4 pr-2 pt-3 pb-1.5 text-[11px] uppercase tracking-wide text-fg-faint flex-shrink-0",
                {t!("Columns")}
            }
            div { class: "flex-1 overflow-y-auto px-2 pb-2 space-y-0.5",
                // Above the list and no part of it, so nothing can be dropped before it.
                if let Some(row) = todo {
                    ColumnRailRow { active: row.id == active_id, row, sortable: false, onselect }
                }
                DragArea {
                    collision: |input: CollisionInput| closest_center(&input),
                    press_distance: DRAG_START_DISTANCE_PX,
                    on_end: drop,
                    SortableList { items: ids, direction: Direction::Vertical,
                        div { class: "space-y-0.5",
                            for row in sortable {
                                ColumnRailRow {
                                    key: "{row.id}",
                                    active: row.id == active_id,
                                    row,
                                    sortable: !structure_locked,
                                    onselect,
                                }
                            }
                        }
                    }
                }
                if !structure_locked {
                    button {
                        r#type: "button",
                        onclick: move |_| onaddcolumn.call(()),
                        "data-testid": "board-manager-add-column",
                        class: "flex items-center gap-2 w-full mt-1.5 h-8 px-2 rounded border border-dashed border-edge/70 text-xs text-fg-faint hover:text-fg-secondary hover:border-edge hover:bg-surface-hover/40 transition-colors",
                        Icon { icon: PLUS, size: 13.0, class: "flex-shrink-0" }
                        {t!("Add column")}
                    }
                }
            }
        }
    }
}

#[component]
fn ColumnRailRow(
    row: RailRow,
    active: bool,
    sortable: bool,
    onselect: EventHandler<String>,
) -> Element {
    let item = use_drag_item(DragItemOptions {
        can_drag: sortable,
        can_drop: sortable,
        ..DragItemOptions::sortable(row.id.as_str())
    });
    let (handle, is_dragging) = (item.handle(), item.is_dragging());
    let opacity = if is_dragging { "0.5" } else { "1" };
    let look = if active {
        "bg-surface-hover text-fg"
    } else {
        "text-fg-muted hover:text-fg-secondary hover:bg-surface-hover/50"
    };
    let id = row.id.clone();
    let name = if row.name.is_empty() {
        t!("Untitled")
    } else {
        row.name
    };
    rsx! {
        div {
            opacity,
            class: "flex items-stretch gap-0.5 relative",
            ..item.node(),
            if sortable {
                Tooltip {
                    label: t!("Drag to reorder"),
                    // One that is open would take the Escape that ends a drag by keyboard.
                    enabled: !is_dragging,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        div {
                            "data-drag-handle": "true",
                            "aria-label": t!("Drag to reorder"),
                            class: "flex items-center px-0.5 cursor-grab active:cursor-grabbing text-fg-disabled hover:text-fg-muted flex-shrink-0",
                            ..handle.clone(),
                            ..tip,
                            Icon { icon: GRIP_VERTICAL, size: 13.0 }
                        }
                    },
                }
            } else {
                div { class: "w-[17px] flex-shrink-0" }
            }
            button {
                r#type: "button",
                role: "tab",
                "aria-selected": "{active}",
                "data-testid": "board-manager-tab",
                "data-tab-name": row.tab_name,
                "data-tab-id": row.id,
                onclick: move |_| onselect.call(id.clone()),
                class: "flex-1 min-w-0 flex items-center gap-2 px-2 py-2 rounded text-left transition-colors {look}",
                ColumnMark {
                    column: ColumnIcon { icon: row.icon, role: row.role },
                    color: row.color,
                    size: 14.0,
                    dot_class: "w-2.5 h-2.5 rounded-full flex-shrink-0",
                }
                span { class: "flex-1 min-w-0 truncate text-sm", {name} }
                if let Some(agent) = row.agent_override_label.filter(|label| !label.is_empty()) {
                    Tooltip {
                        label: t!("Agent: {agentOverrideLabel}", agentOverrideLabel = agent),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "flex-shrink-0 text-fg-muted", ..tip,
                                Icon { icon: BOT, size: 12.0, stroke_width: 2.0 }
                            }
                        },
                    }
                }
                if row.isolated {
                    IsolatedIcon { size: 12.0, explained: true }
                }
                if row.automation_count > 0 {
                    Tooltip {
                        label: t!(
                            "{automationCount, plural, one {# automation runs here} other {# automations run here}}",
                            automationCount = row.automation_count
                        ),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span {
                                "data-testid": "board-manager-tab-automation",
                                class: "flex-shrink-0 text-fg-muted",
                                ..tip,
                                Icon { icon: COLUMNS_3_COG, size: 12.0, stroke_width: 2.0 }
                            }
                        },
                    }
                }
                if row.dirty {
                    span {
                        "aria-label": t!("unsaved changes"),
                        "data-testid": "board-manager-tab-dirty",
                        class: "w-1.5 h-1.5 rounded-full bg-accent flex-shrink-0",
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, role: Option<SwimlaneRole>) -> RailRow {
        RailRow {
            id: id.to_owned(),
            name: id.to_owned(),
            tab_name: id.to_owned(),
            color: String::new(),
            icon: None,
            role: role.map(Into::into),
            dirty: false,
            agent_override_label: None,
            isolated: false,
            automation_count: 0,
        }
    }

    #[test]
    fn to_do_stays_first() {
        let rows = [
            row("a", None),
            row("todo", Some(SwimlaneRole::Todo)),
            row("b", None),
            row("done", Some(SwimlaneRole::Done)),
        ];
        let order = |active, over| reordered(&rows, active, over).map(|order| order.join(" "));
        assert_eq!(order("done", "a").as_deref(), Some("todo done a b"));
        assert_eq!(order("a", "b").as_deref(), Some("todo b a done"));
        assert_eq!(order("a", "a"), None);
        assert_eq!(order("a", "todo"), None);
    }

    #[test]
    fn the_arrows_go_around() {
        let ids = ["overview", "a", "b"];
        assert_eq!(neighbour(&ids, "b", true).as_deref(), Some("overview"));
        assert_eq!(neighbour(&ids, "overview", false).as_deref(), Some("b"));
        assert_eq!(neighbour(&ids, "a", false).as_deref(), Some("overview"));
        assert_eq!(neighbour(&ids, "gone", true), None);
    }
}
