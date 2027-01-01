use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_types::{AppConfigBacklogPriority, Number};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::backlog::priority_labels::{
    display_priority_label, stored_priority_label,
};
use kangentic_ui_common::backlog::priority_meter::{MAX_PRIORITY_LEVELS, PriorityMeter};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{
    AutoScroll, Direction, DragArea, DragEvent, DragId, DragItemOptions, SortableList,
    use_drag_item,
};
use kangentic_ui_kit::icon::{GRIP_VERTICAL, PLUS};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;

use super::parts::{
    ColorButton, DeleteButton, GRAY, MenuButton, NameField, RenameButton, TintedPill,
    backlog_patch, skip_delete_confirm_patch, use_renaming, use_ways_out,
};
use super::popover_shell::PopoverShell;
use crate::messages::RemapPriorities;
use crate::stores::{BacklogStores, use_backlog_stores};
use kangentic_ui_common::asking::{Show, ask, go_on};

/// What the button's icon shows, which says nothing of a priority.
const BUTTON_ICON_LEVEL: i64 = 2;
const BUTTON_ICON_LEVEL_COUNT: usize = 5;

const ROW_ID: &str = "priority-";

/// A priority a dialog asks about before it is deleted.
#[derive(Debug, Clone, PartialEq)]
struct PendingDelete {
    index: usize,
    label: String,
    count: usize,
}

/// Where the tasks of each old level go, for the levels that are another one now.
type Remap = IndexMap<i64, Number>;

fn level(index: usize) -> i64 {
    i64::try_from(index).unwrap_or(i64::MAX)
}

/// The tasks of a deleted level have none, and those above it go down with their levels.
fn remap_deleted(index: usize, level_count: usize) -> Remap {
    let above = (index + 1..level_count).map(|old| (level(old), Number::from(level(old) - 1)));
    [(level(index), Number::from(0))]
        .into_iter()
        .chain(above)
        .collect()
}

/// `order` has the old place of each level.
fn remap_reordered(order: &[usize]) -> Remap {
    let new_place = |old: usize| order.iter().position(|&place| place == old);
    let moved = (0..order.len()).filter_map(|old| {
        let new = new_place(old).filter(|&new| new != old)?;
        Some((level(old), Number::from(level(new))))
    });
    moved.collect()
}

/// What the menu changes.
#[derive(Clone)]
struct Priorities {
    stores: BacklogStores,
    core: Core,
    pending_delete: Signal<Option<PendingDelete>>,
}

impl Priorities {
    fn change(&self, change: impl FnOnce(&mut Vec<AppConfigBacklogPriority>)) {
        let configs = &self.stores.configs;
        let mut backlog = configs.get().config.backlog.clone();
        change(&mut backlog.priorities);
        drop(configs.update_config(backlog_patch(&backlog)));
    }

    fn change_one(&self, index: usize, change: impl FnOnce(&mut AppConfigBacklogPriority)) {
        self.change(|priorities| {
            if let Some(priority) = priorities.get_mut(index) {
                change(priority);
            }
        });
    }

    fn add(&self) {
        self.change(|priorities| {
            // Stored in English, whatever the language.
            let label = format!("Priority {}", priorities.len());
            priorities.push(AppConfigBacklogPriority {
                label,
                color: GRAY.to_owned(),
            });
        });
    }

    /// Moves the tasks first, and then saves the levels as they were changed before that.
    fn remap(
        &self,
        remap: Remap,
        change: impl FnOnce(&mut Vec<AppConfigBacklogPriority>),
        after: impl FnOnce(&Self) + 'static,
    ) {
        let priorities = self.clone();
        let mut backlog = self.stores.configs.get().config.backlog.clone();
        change(&mut backlog.priorities);
        drop(go_on(async move {
            // The core reports what it refused, and the original leaves it at that.
            if !remap.is_empty()
                && ask(&priorities.core, RemapPriorities { mapping: remap })
                    .await
                    .is_err()
            {
                return;
            }
            let stores = &priorities.stores;
            drop(stores.configs.update_config(backlog_patch(&backlog)));
            drop(stores.backlog.load_backlog());
            drop(stores.board.load_board());
            after(&priorities);
        }));
    }

    fn delete(&self, index: usize) {
        let level_count = self.stores.configs.get().config.backlog.priorities.len();
        self.remap(
            remap_deleted(index, level_count),
            |priorities| {
                if index < priorities.len() {
                    priorities.remove(index);
                }
            },
            |priorities| priorities.pending_delete.show(None),
        );
    }

    fn reorder(&self, active: &str, over: &str) {
        let level_count = self.stores.configs.get().config.backlog.priorities.len();
        let place = |id: &str| {
            let index: usize = id.strip_prefix(ROW_ID)?.parse().ok()?;
            // The first level stays the first.
            (1..level_count).contains(&index).then_some(index)
        };
        let Some((from, to)) = place(active).zip(place(over)) else {
            return;
        };
        let order: Vec<usize> = (0..level_count).collect();
        let order = array_move(&order, from, to);
        self.remap(
            remap_reordered(&order),
            |priorities| *priorities = array_move(priorities, from, to),
            |_| {},
        );
    }

    fn ask_to_delete(&self, index: usize, label: String) {
        if self.stores.configs.get().config.skip_delete_confirm {
            self.delete(index);
            return;
        }
        let items = self.stores.backlog.get().items.clone();
        let count = items
            .iter()
            .filter(|item| item.priority == Number::from(level(index)))
            .count();
        self.pending_delete.show(Some(PendingDelete {
            index,
            label,
            count,
        }));
    }
}

/// The toolbar button that opens the priorities of the project.
#[component]
pub fn PrioritiesPopover(
    collapse: Option<ToolbarControlCollapse>,
    /// The button shows no label, so its tooltip does.
    #[props(default)]
    label_hidden: bool,
) -> Element {
    let stores = use_backlog_stores();
    let core = use_core();
    let open = use_signal(|| false);
    let pending_delete = use_signal(|| None::<PendingDelete>);
    let button = use_element_ref();
    let popover = use_element_ref();
    let levels = use_store(stores.configs.store(), |state| {
        state.config.backlog.priorities.clone()
    });
    use_ways_out(open, &button, &popover);

    let priorities = Priorities {
        stores,
        core,
        pending_delete,
    };
    let level_count = levels.len();
    let at_max_levels = level_count >= MAX_PRIORITY_LEVELS;
    let dialog = pending_delete().map(|PendingDelete { index, label, count }| {
        let fallback = levels.first().map_or("None", |level| level.label.as_str());
        let priorities = priorities.clone();
        rsx! {
            ConfirmDialog {
                title: t!(
                    "Delete priority \"{pendingDeletePriorityLabel}\"",
                    pendingDeletePriorityLabel = display_priority_label(&label)
                ),
                message: t!(
                    "{pendingDeletePriorityCount, plural, one {# item} other {# items}} with this priority will be reset to \"{fallbackPriorityLabel}\".",
                    pendingDeletePriorityCount = count,
                    fallbackPriorityLabel = display_priority_label(fallback)
                ),
                confirm_label: t!("Delete", context: "button"),
                variant: ConfirmVariant::Danger,
                show_dont_ask_again: true,
                onconfirm: move |dont_ask_again| {
                    if dont_ask_again {
                        drop(priorities.stores.configs.update_config(skip_delete_confirm_patch()));
                    }
                    priorities.delete(index);
                },
                oncancel: move |()| pending_delete.show(None),
            }
        }
    });
    let drop_row = {
        let priorities = priorities.clone();
        move |event: DragEvent| {
            let over = event.over.filter(|over| over.id != event.active.id);
            if let Some(over) = over {
                priorities.reorder(&event.active.id, &over.id);
            }
        }
    };
    // The highest level stands first.
    let items: Vec<DragId> = (0..level_count)
        .rev()
        .map(|index| format!("{ROW_ID}{index}").into())
        .collect();
    let rows = levels.into_iter().enumerate().rev().map(|(index, level)| {
        let AppConfigBacklogPriority { label, color } = level;
        let deleted = label.clone();
        let (rename, recolor, delete) =
            (priorities.clone(), priorities.clone(), priorities.clone());
        rsx! {
            PriorityRow {
                key: "{ROW_ID}{index}",
                index,
                label,
                color,
                level_count,
                onrename: move |label| rename.change_one(index, |level| level.label = label),
                oncolorchange: move |color| recolor.change_one(index, |level| level.color = color),
                ondelete: move |()| delete.ask_to_delete(index, deleted.clone()),
            }
        }
    });
    let add_tip = if at_max_levels {
        t!(
            "{maxPriorityLevels, plural, one {Up to # level} other {Up to # levels}}",
            maxPriorityLevels = MAX_PRIORITY_LEVELS
        )
    } else {
        String::new()
    };
    rsx! {
        div { class: "relative shrink-0",
            MenuButton {
                open,
                button,
                label: t!("Priorities", context: "toolbar button"),
                label_hidden,
                collapse,
                test_id: "manage-priorities-btn",
                icon: rsx! {
                    PriorityMeter {
                        level: BUTTON_ICON_LEVEL,
                        level_count: BUTTON_ICON_LEVEL_COUNT,
                        color: "currentColor",
                    }
                },
            }
            PopoverShell { open: open(), popover,
                div {
                    div { class: "space-y-0.5 p-2",
                        DragArea {
                            collision: |input| closest_center(&input),
                            press_distance: DRAG_START_DISTANCE_PX,
                            auto_scroll: AutoScroll::off(),
                            on_end: drop_row,
                            SortableList { items, direction: Direction::Vertical, {rows} }
                        }
                    }
                    div { class: "border-t border-edge" }
                    Tooltip {
                        label: add_tip,
                        draw: move |tip: Vec<Attribute>| {
                            let priorities = priorities.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| priorities.add(),
                                    disabled: at_max_levels,
                                    class: "flex items-center gap-1.5 w-full px-3 py-2 text-sm text-fg-muted enabled:hover:text-fg enabled:hover:bg-surface-hover/40 disabled:opacity-50 disabled:cursor-default transition-colors",
                                    "data-testid": "add-priority",
                                    ..tip,
                                    Icon { icon: PLUS, size: 14.0 }
                                    {t!("Add Priority")}
                                }
                            }
                        },
                    }
                }
            }
            {dialog}
        }
    }
}

#[component]
fn PriorityRow(
    index: usize,
    label: String,
    color: String,
    level_count: usize,
    onrename: EventHandler<String>,
    oncolorchange: EventHandler<String>,
    ondelete: EventHandler<()>,
) -> Element {
    // The first level is what a task without a priority has, so it stays where it is.
    let is_locked = index == 0;
    let shown_label = display_priority_label(&label);
    let store_name = use_callback(move |name: String| onrename.call(stored_priority_label(&name)));
    let renaming = use_renaming(store_name);
    let item = use_drag_item(DragItemOptions {
        can_drag: !is_locked,
        can_drop: !is_locked,
        ..DragItemOptions::sortable(format!("{ROW_ID}{index}"))
    });
    rsx! {
        div {
            opacity: if item.is_dragging() { "0.5" } else { "1" },
            class: "flex items-center gap-2.5 h-9 px-1.5 rounded hover:bg-surface-hover/30",
            ..item.node(),
            if is_locked {
                div { class: "w-[13px] flex-shrink-0" }
            } else {
                div {
                    "data-no-dismiss": "true",
                    class: "cursor-grab text-fg-disabled hover:text-fg-muted flex-shrink-0",
                    ..item.handle(),
                    Icon { icon: GRIP_VERTICAL, size: 13.0 }
                }
            }
            ColorButton { color: color.clone(), onchange: oncolorchange,
                // The level stays in view while its name is typed.
                TintedPill { color: color.clone(), gap: "6px",
                    PriorityMeter { level: level(index), level_count, color }
                    if !renaming.is_editing() {
                        {shown_label.clone()}
                    }
                }
            }
            NameField { renaming: renaming.clone(), name: shown_label.clone() }
            RenameButton { renaming, name: shown_label }
            if is_locked {
                div { class: "w-[21px] flex-shrink-0" }
            } else {
                DeleteButton { label: t!("Delete priority"), ondelete }
            }
        }
    }
}
