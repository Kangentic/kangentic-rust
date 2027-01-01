use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::ProjectGroup;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::page::stop;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{DragItemOptions, use_drag_item};
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_RIGHT, ELLIPSIS};
use kangentic_ui_stores::Shared;

use super::rename_field::RenameField;
use super::sidebar_drop::group_header_id;

/// The row over a group's projects. A click opens or closes the group, and a project can be dropped on it.
#[component]
pub fn GroupHeader(
    group: Shared<ProjectGroup>,
    project_count: usize,
    is_renaming: bool,
    /// Gets the group's id.
    ontogglecollapsed: EventHandler<String>,
    /// Gets the group's id and its new name.
    onrename: EventHandler<(String, String)>,
    /// Where to open the menu is where the event was.
    onmenu: EventHandler<(MouseEvent, Shared<ProjectGroup>)>,
    oncancelrename: EventHandler<()>,
) -> Element {
    let item = use_drag_item(DragItemOptions::target(group_header_id(&group.id)));
    let look = if item.is_over() {
        "bg-accent/10 ring-1 ring-inset ring-accent/50 border-t-accent/50"
    } else {
        "bg-surface-hover/20 hover:bg-surface-hover/40 border-t-edge/50"
    };
    let chevron = if group.is_collapsed {
        CHEVRON_RIGHT
    } else {
        CHEVRON_DOWN
    };
    let (clicked, pressed, renamed) = (group.id.clone(), group.clone(), group.id.clone());
    let group_id = group.id.clone();
    rsx! {
        div {
            // A click on the button or in the field stops there.
            onclick: move |_| {
                if !is_renaming {
                    ontogglecollapsed.call(clicked.clone());
                }
            },
            oncontextmenu: move |event| onmenu.call((event, pressed.clone())),
            "data-testid": "project-group-{group_id}",
            class: "group flex items-center gap-1.5 px-3 py-2 border-t cursor-pointer transition-colors {look}",
            ..item.node(),
            span { class: "flex-shrink-0 p-0.5 text-fg-muted",
                Icon { icon: chevron, size: 14.0 }
            }
            div { class: "flex-1 min-w-0 flex items-center gap-1.5",
                if is_renaming {
                    RenameField {
                        name: group.name.clone(),
                        class: "flex-1 min-w-0 text-xs font-semibold uppercase tracking-wider bg-transparent border-b border-accent text-fg outline-none px-0.5",
                        onrename: move |name| onrename.call((renamed.clone(), name)),
                        oncancel: oncancelrename,
                    }
                } else {
                    span { class: "min-w-0 text-xs font-semibold uppercase tracking-wider text-fg-muted truncate select-none",
                        {group.name.clone()}
                    }
                }
                CountBadge {
                    count: project_count,
                    variant: CountBadgeVariant::Tinted,
                    size: CountBadgeSize::Pill,
                    class: "flex-shrink-0 text-fg-muted",
                    test_id: "group-count-{group_id}",
                }
            }
            Tooltip {
                label: t!("Group options (or right-click)"),
                draw: move |tip: Vec<Attribute>| {
                    let opened = group.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            "data-group-actions": "true",
                            onpointerdown: move |event| stop(&event),
                            onclick: move |event| {
                                stop(&event);
                                onmenu.call((event, opened.clone()));
                            },
                            class: "flex-shrink-0 p-1 rounded text-fg-disabled hover:text-fg-muted hover:bg-surface-hover/60 transition-[opacity,color,background-color] opacity-0 group-hover:opacity-100 focus-visible:opacity-100",
                            "data-testid": "group-menu-{group.id}",
                            "aria-label": t!("Open menu for group {groupName}", groupName = &group.name),
                            ..tip,
                            Icon { icon: ELLIPSIS, size: 14.0 }
                        }
                    }
                },
            }
        }
    }
}
