use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ELLIPSIS_VERTICAL;

/// The width and the height of the menu button.
pub const ROW_MENU_BUTTON_SIZE_PX: u32 = 28;

/// The button in a row that opens the row's menu. It acts on this row alone, and never selects it.
#[component]
pub fn BacklogRowActions(
    item_id: String,
    menu_open: bool,
    /// The row's menu opens under the button, or closes when it is this row's.
    onopenmenu: EventHandler<(String, web_sys::Element)>,
) -> Element {
    let button = use_element_ref();
    let look = if menu_open {
        "text-fg bg-surface-hover/60"
    } else {
        "text-fg-muted hover:text-fg hover:bg-surface-hover/40"
    };
    rsx! {
        div { class: "flex items-center justify-end",
            Tooltip {
                label: t!("Edit, move or delete"),
                enabled: !menu_open,
                draw: move |tip: Vec<Attribute>| {
                    let (kept, pressed, item_id) = (button.clone(), button.clone(), item_id.clone());
                    rsx! {
                        button {
                            onmounted: move |event| kept.keep(&event),
                            r#type: "button",
                            onclick: move |event| {
                                page::stop(&event);
                                if let Some(button) = pressed.get() {
                                    onopenmenu.call((item_id.clone(), button));
                                }
                            },
                            ondoubleclick: move |event| page::stop(&event),
                            style: "width:{ROW_MENU_BUTTON_SIZE_PX}px;height:{ROW_MENU_BUTTON_SIZE_PX}px",
                            class: "flex items-center justify-center rounded transition-colors {look}",
                            "aria-label": t!("Item actions"),
                            "aria-haspopup": "menu",
                            "aria-expanded": if menu_open { "true" } else { "false" },
                            "data-testid": "backlog-row-menu-btn",
                            ..tip,
                            Icon { icon: ELLIPSIS_VERTICAL, size: 16.0 }
                        }
                    }
                },
            }
        }
    }
}
