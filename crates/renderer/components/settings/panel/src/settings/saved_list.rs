//! A list in the settings whose items open to be edited, and are dragged into another order.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::marks::swimlane_icons::use_icon_registry;
use kangentic_ui_common::{Tooltip, page};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{DragItem, DragItemOptions, use_drag_item};
use kangentic_ui_kit::icon::{COPY_PLUS, GRIP_VERTICAL, TRASH_2};

use super::settings_card::CardTile;
use crate::app::use_stats_accounts_app;

/// Whose an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedItemTag {
    BuiltIn,
    Team,
    Personal,
}

impl SavedItemTag {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BuiltIn => "built-in",
            Self::Team => "team",
            Self::Personal => "personal",
        }
    }
}

const ROW_ACTION_CLASS: &str = "rounded p-1.5 text-fg-faint hover:text-fg hover:bg-surface-hover transition-colors disabled:cursor-default disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-fg-faint";
const ROW_REMOVE_CLASS: &str = "rounded p-1.5 text-fg-faint hover:text-danger hover:bg-danger/10 transition-colors disabled:cursor-default disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-fg-faint";

#[component]
fn ScopeTag(tag: SavedItemTag, test_id: String) -> Element {
    let (label, tip) = match tag {
        SavedItemTag::BuiltIn => (
            t!("Built in", context: "saved item scope"),
            t!("Ships with Kangentic. Edit it to save your own copy."),
        ),
        SavedItemTag::Team => (
            t!("Team", context: "saved item scope"),
            t!("Shared with the team in kangentic.json"),
        ),
        SavedItemTag::Personal => (
            t!("Personal", context: "saved item scope"),
            t!("Only yours, in kangentic.local.json"),
        ),
    };
    let look = if tag == SavedItemTag::BuiltIn {
        "border-fg-disabled/40"
    } else {
        "bg-fg-disabled/15 border-fg-disabled/25"
    };
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    "data-testid": test_id.clone(),
                    "data-tag": tag.as_str(),
                    class: "shrink-0 rounded px-1.5 py-0.5 text-[11px] font-medium text-fg-muted border {look}",
                    ..tip,
                    {label.clone()}
                }
            },
        }
    }
}

/// What the drag puts on a row, and how it looks meanwhile. In the order of the names.
fn row_attributes(item: &DragItem) -> Vec<Attribute> {
    let style =
        |name: &'static str, value: &'static str| Attribute::new(name, value, Some("style"), false);
    let is_dragging = item.is_dragging();
    let mut attributes = item.node();
    attributes.push(style("opacity", if is_dragging { "0.4" } else { "1" }));
    attributes.push(style("position", "relative"));
    if is_dragging {
        attributes.push(style("z-index", "10"));
    }
    attributes.sort_by_key(|attribute| attribute.name);
    attributes
}

/// An item of the list. It has to be in a `SortableList` with its `sortable_id`.
#[component]
pub fn SavedItemRow(
    #[props(into)] sortable_id: String,
    #[props(into)] name: String,
    /// Shown while it has no name.
    #[props(into, default)]
    name_placeholder: String,
    glyph: Element,
    tag: SavedItemTag,
    open: bool,
    #[props(default)] disabled: bool,
    /// A new one, which cannot be moved or copied yet.
    #[props(default)]
    unsaved: bool,
    ontoggle: EventHandler<()>,
    onduplicate: EventHandler<()>,
    onremove: EventHandler<()>,
    #[props(into)] test_id_prefix: String,
    #[props(into)] test_id_suffix: String,
    children: Element,
) -> Element {
    let can_move = !(disabled || unsaved);
    let item = use_drag_item(DragItemOptions {
        can_drag: can_move,
        can_drop: can_move,
        ..DragItemOptions::sortable(sortable_id)
    });
    let test_id = |part: &str| format!("{test_id_prefix}-{part}-{test_id_suffix}");
    let (duplicate_id, delete_id) = (test_id("duplicate"), test_id("delete"));
    let shown_name = if name.is_empty() {
        &name_placeholder
    } else {
        &name
    };
    let reorder_label = t!("Reorder {name}", name = shown_name);
    rsx! {
        CardTile {
            test_id: test_id("row"),
            class: "flex flex-col",
            attributes: row_attributes(&item),
            div {
                class: "flex cursor-pointer select-none items-center gap-2",
                "data-testid": test_id("summary"),
                onclick: move |_| ontoggle.call(()),
                // A click on the grip opens nothing.
                div {
                    class: "flex shrink-0 cursor-grab active:cursor-grabbing text-fg-disabled hover:text-fg-muted",
                    aria_label: reorder_label,
                    "data-testid": test_id("grip"),
                    onclick: move |event| page::stop(&event),
                    ..item.handle(),
                    Icon { icon: GRIP_VERTICAL, size: 14.0 }
                }
                {glyph}
                button {
                    r#type: "button",
                    aria_expanded: if open { "true" } else { "false" },
                    "data-testid": test_id("name"),
                    class: "min-w-0 flex-1 truncate rounded text-left text-sm text-fg outline-none focus-visible:ring-1 focus-visible:ring-accent",
                    if name.is_empty() {
                        span { class: "text-fg-faint", {name_placeholder} }
                    } else {
                        {name}
                    }
                }
                ScopeTag { tag, test_id: test_id("tag") }
                div { class: "flex shrink-0 items-center gap-0.5",
                    Tooltip {
                        label: t!("Duplicate"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                "data-testid": duplicate_id.clone(),
                                aria_label: t!("Duplicate"),
                                class: ROW_ACTION_CLASS,
                                disabled: !can_move,
                                onclick: move |event| {
                                    page::stop(&event);
                                    onduplicate.call(());
                                },
                                ..tip,
                                Icon { icon: COPY_PLUS, size: 14.0 }
                            }
                        },
                    }
                    Tooltip {
                        label: t!("Remove"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                "data-testid": delete_id.clone(),
                                aria_label: t!("Remove"),
                                class: ROW_REMOVE_CLASS,
                                disabled,
                                onclick: move |event| {
                                    page::stop(&event);
                                    onremove.call(());
                                },
                                ..tip,
                                Icon { icon: TRASH_2, size: 14.0 }
                            }
                        },
                    }
                }
            }
            if open {
                div { class: "mt-3 space-y-3 border-t border-edge-input/50 pt-3", {children} }
            }
        }
    }
}

/// The square with an item's icon, which opens the picker.
#[component]
pub fn IconSquareButton(
    glyph: Element,
    #[props(into)] selected_icon: String,
    onselect: EventHandler<String>,
    #[props(into)] test_id: String,
) -> Element {
    let app = use_stats_accounts_app();
    let icons = use_icon_registry();
    let mut is_picking = use_signal(|| false);
    rsx! {
        Tooltip {
            label: t!("Choose icon"),
            draw: move |tip: Vec<Attribute>| {
                let (entered, focused) = (icons.clone(), icons.clone());
                rsx! {
                    button {
                        r#type: "button",
                        "data-testid": test_id.clone(),
                        aria_label: t!("Choose icon"),
                        onpointerenter: move |_| entered.warm_catalog(),
                        onfocusin: move |_| focused.warm_catalog(),
                        onclick: move |_| is_picking.set(true),
                        class: "flex h-[34px] w-[34px] shrink-0 cursor-pointer items-center justify-center rounded border border-edge-input bg-surface-control text-fg-secondary transition-colors hover:border-accent/50 hover:text-fg",
                        ..tip,
                        {glyph.clone()}
                    }
                }
            },
        }
        if is_picking() {
            {
                app.open.icon_picker(
                    selected_icon,
                    Callback::new(move |icon: Option<String>| {
                        if let Some(icon) = icon.filter(|icon| !icon.is_empty()) {
                            onselect.call(icon);
                        }
                        is_picking.set(false);
                    }),
                    Callback::new(move |()| is_picking.set(false)),
                )
            }
        }
    }
}

const FOOTER_PRIMARY_CLASS: &str = "flex flex-1 cursor-pointer select-none items-center justify-center gap-1.5 rounded border border-accent/25 bg-accent/15 py-1.5 text-xs font-medium text-accent transition-colors hover:bg-accent/25 disabled:cursor-default disabled:opacity-50";

/// The button under a list that adds to it, with room for one more.
#[component]
pub fn SavedListFooter(
    #[props(into)] add_label: String,
    add_icon: Element,
    onadd: EventHandler<()>,
    #[props(into)] add_test_id: String,
    #[props(default)] disabled: bool,
    secondary: Option<Element>,
) -> Element {
    rsx! {
        CardTile { class: "flex items-stretch gap-2",
            button {
                r#type: "button",
                "data-testid": add_test_id,
                disabled,
                onclick: move |_| onadd.call(()),
                class: FOOTER_PRIMARY_CLASS,
                {add_icon}
                {add_label}
            }
            if let Some(secondary) = secondary {
                div { class: "flex flex-1", {secondary} }
            }
        }
    }
}

/// For the button that a [`SavedListFooter`] gets as `secondary`.
pub const FOOTER_SECONDARY_CLASS: &str = "flex flex-1 cursor-pointer select-none items-center justify-center gap-1.5 rounded border border-edge-input bg-surface-control py-1.5 text-xs text-fg-secondary transition-colors hover:border-accent/50 hover:text-fg disabled:cursor-default disabled:opacity-50";
