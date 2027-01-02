use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::layout::app_chrome::PANEL_FOOTER_HEIGHT_PX;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PopoverVertical, PreferRight, use_popover_position,
};
use kangentic_ui_common::page::{is_key, use_document_bubble, use_element_ref, use_outside_press};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_UP, FOLDER_PLUS, FOLDER_TREE, IconData, SQUARE_KANBAN};
use kangentic_ui_utils_text::look::tooltip::tip_label;

use super::add_board_label::AddBoardLabel;

const MENU_OPTIONS: PopoverOptions = PopoverOptions {
    prefer_vertical: PopoverVertical::Above,
    prefer_right: PreferRight::Yes,
    ..PopoverOptions::FIXED
};

/// The button that adds a project, and beside it a menu with all that can be added.
#[component]
pub fn SidebarFooterActions(
    onaddproject: EventHandler<()>,
    onaddgroup: EventHandler<()>,
    onaddboard: EventHandler<()>,
    /// The open project, which a new board goes to.
    open_project_name: Option<String>,
) -> Element {
    let mut menu_open = use_signal(|| false);
    let container = use_element_ref();
    let caret = use_element_ref();
    let menu = use_element_ref();
    let is_open = menu_open();
    let placement = use_popover_position(&caret, &menu, is_open, MENU_OPTIONS);
    use_outside_press(is_open, [&menu, &container], move || menu_open.set(false));
    use_document_bubble(is_open, "keydown", move |event| {
        if is_key(&event, "Escape") {
            menu_open.set(false);
        }
    });
    rsx! {
        div {
            class: "px-3 py-2 border-t border-edge",
            height: "{PANEL_FOOTER_HEIGHT_PX}px",
            "data-testid": "sidebar-footer",
            div {
                onmounted: move |event| container.keep(&event),
                class: "flex items-stretch rounded-md border border-edge/60 overflow-hidden focus-within:border-edge",
                button {
                    r#type: "button",
                    onclick: move |_| {
                        menu_open.set(false);
                        onaddproject.call(());
                    },
                    class: "flex-1 inline-flex items-center justify-center gap-1.5 px-3 py-1.5 text-xs font-medium cursor-pointer text-fg-muted hover:text-fg hover:bg-surface-hover/40 transition-colors",
                    "data-testid": "sidebar-new-project-button",
                    Icon { icon: FOLDER_PLUS, size: 14.0 }
                    {t!("Add project")}
                }
                Tooltip {
                    label: t!("More project actions"),
                    enabled: !is_open,
                    draw: move |tip: Vec<Attribute>| {
                        let caret = caret.clone();
                        rsx! {
                            button {
                                onmounted: move |event| caret.keep(&event),
                                r#type: "button",
                                onmousedown: move |event| event.prevent_default(),
                                onclick: move |_| menu_open.toggle(),
                                class: "flex-shrink-0 inline-flex items-center justify-center w-7 border-l border-edge/60 cursor-pointer text-fg-muted hover:text-fg hover:bg-surface-hover/40 transition-colors",
                                "aria-label": t!("More project actions"),
                                "aria-haspopup": "menu",
                                "aria-expanded": "{is_open}",
                                "data-testid": "sidebar-footer-more-button",
                                ..tip,
                                Icon { icon: CHEVRON_UP, size: 14.0 }
                            }
                        }
                    },
                }
            }
            OverlayPopover {
                open: is_open,
                popover: menu,
                portal: true,
                transform_origin: placement.center_origin(),
                role: "menu",
                "data-testid": "sidebar-footer-menu",
                class: "fixed z-[2147483646] min-w-[170px] max-w-[288px] bg-surface-raised border border-edge-input rounded-md shadow-xl py-1",
                FooterMenuItem {
                    icon: FOLDER_TREE,
                    label: t!("Add group"),
                    test_id: "sidebar-new-group-button",
                    onselect: move |()| {
                        menu_open.set(false);
                        onaddgroup.call(());
                    },
                }
                FooterMenuItem {
                    icon: FOLDER_PLUS,
                    label: t!("Add project"),
                    test_id: "sidebar-menu-add-project",
                    onselect: move |()| {
                        menu_open.set(false);
                        onaddproject.call(());
                    },
                }
                FooterMenuItem {
                    icon: SQUARE_KANBAN,
                    disabled: open_project_name.is_none(),
                    disabled_reason: t!("Open a project first"),
                    test_id: "sidebar-add-board-button",
                    onselect: move |()| {
                        menu_open.set(false);
                        onaddboard.call(());
                    },
                    AddBoardLabel { project_name: open_project_name }
                }
            }
        }
    }
}

#[component]
fn FooterMenuItem(
    icon: IconData,
    #[props(default)] label: String,
    test_id: &'static str,
    onselect: EventHandler<()>,
    #[props(default)] disabled: bool,
    /// Its tip while it is disabled.
    disabled_reason: Option<String>,
    /// What it says when that is more than a `label`.
    children: Element,
) -> Element {
    rsx! {
        Tooltip {
            label: tip_label(disabled, disabled_reason.as_deref(), None),
            prefers_right: true,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    role: "menuitem",
                    disabled,
                    onmousedown: move |event| event.prevent_default(),
                    onclick: move |_| onselect.call(()),
                    class: "w-full text-left px-3 py-1.5 text-xs transition-colors flex items-center gap-2 text-fg-tertiary enabled:hover:bg-surface-hover enabled:hover:text-fg disabled:opacity-40",
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 14.0, class: "flex-shrink-0 text-fg-faint" }
                    span { class: "truncate", {label.clone()} {children.clone()} }
                }
            },
        }
    }
}
