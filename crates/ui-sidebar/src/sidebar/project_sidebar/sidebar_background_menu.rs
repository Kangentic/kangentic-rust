use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FOLDER_PLUS, FOLDER_TREE};

use super::menu::{ITEM_CLASS, MENU_CLASS, MenuPosition, use_menu_that_closes};

/// The menu of the empty part of the list.
#[component]
pub fn SidebarBackgroundMenu(
    position: MenuPosition,
    onaddproject: EventHandler<()>,
    onnewgroup: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let menu = use_menu_that_closes(onclose);
    let place = position.in_window(90.0);
    rsx! {
        div {
            onmounted: move |event| menu.keep(&event),
            role: "menu",
            "data-testid": "sidebar-background-menu",
            "data-dismissable-layer": "true",
            class: MENU_CLASS,
            left: "{place.x}px",
            top: "{place.y}px",
            transform_origin: "top left",
            button {
                r#type: "button",
                role: "menuitem",
                onclick: move |_| {
                    onclose.call(());
                    onaddproject.call(());
                },
                class: ITEM_CLASS,
                "data-testid": "sidebar-background-add-project",
                Icon { icon: FOLDER_PLUS, size: 14.0, class: "text-fg-faint" }
                {t!("Add project")}
            }
            button {
                r#type: "button",
                role: "menuitem",
                // Else the button takes the focus from the field that opens, which closes the field.
                onmousedown: move |event| event.prevent_default(),
                onclick: move |_| {
                    onclose.call(());
                    onnewgroup.call(());
                },
                class: ITEM_CLASS,
                "data-testid": "sidebar-background-new-group",
                Icon { icon: FOLDER_TREE, size: 14.0, class: "text-fg-faint" }
                {t!("New group")}
            }
        }
    }
}
