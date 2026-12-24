use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::ProjectGroup;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_DOWN, ARROW_UP, PENCIL, TRASH_2};
use kangentic_ui_stores::Shared;

use super::menu::{DELETE_CLASS, ITEM_CLASS, MENU_CLASS, MenuPosition, use_menu_that_closes};

const MOVE_CLASS: &str = "flex items-center gap-2 w-full px-3 py-1.5 text-sm text-fg-secondary hover:bg-surface-hover transition-colors text-left disabled:opacity-40 disabled:cursor-not-allowed disabled:hover:bg-transparent";

/// What can be done with a group. Each handler gets the group's id, or the group.
#[component]
pub fn GroupContextMenu(
    position: MenuPosition,
    group: Shared<ProjectGroup>,
    is_first: bool,
    is_last: bool,
    onrename: EventHandler<Shared<ProjectGroup>>,
    onmoveup: EventHandler<Shared<ProjectGroup>>,
    onmovedown: EventHandler<Shared<ProjectGroup>>,
    ondelete: EventHandler<Shared<ProjectGroup>>,
    onclose: EventHandler<()>,
) -> Element {
    let menu = use_menu_that_closes(onclose);
    let place = position.in_window(220.0);
    let choose = move |chosen: EventHandler<Shared<ProjectGroup>>| {
        let group = group.clone();
        move |_: MouseEvent| {
            chosen.call(group.clone());
            onclose.call(());
        }
    };
    rsx! {
        div {
            onmounted: move |event| menu.keep(&event),
            "data-dismissable-layer": "true",
            class: MENU_CLASS,
            left: "{place.x}px",
            top: "{place.y}px",
            transform_origin: "top left",
            button { onclick: choose(onrename), class: ITEM_CLASS,
                Icon { icon: PENCIL, size: 14.0, class: "text-fg-faint" }
                {t!("Rename")}
            }
            button { onclick: choose(onmoveup), disabled: is_first, class: MOVE_CLASS,
                Icon { icon: ARROW_UP, size: 14.0, class: "text-fg-faint" }
                {t!("Move up")}
            }
            button { onclick: choose(onmovedown), disabled: is_last, class: MOVE_CLASS,
                Icon { icon: ARROW_DOWN, size: 14.0, class: "text-fg-faint" }
                {t!("Move down")}
            }
            div { class: "border-t border-edge my-1" }
            button { onclick: choose(ondelete), class: DELETE_CLASS,
                Icon { icon: TRASH_2, size: 14.0 }
                {t!("Delete")}
            }
        }
    }
}
