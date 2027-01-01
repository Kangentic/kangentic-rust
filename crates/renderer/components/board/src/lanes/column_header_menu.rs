//! The menu behind the three dots of a column's header.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::controls::kebab_menu::{KebabMenu, KebabMenuItem};
use kangentic_ui_common::page::stop;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRONS_LEFT, ELLIPSIS, SETTINGS_2};

use crate::board_page::use_board_page;

const TRIGGER_CLASS: &str = "flex-shrink-0 p-0.5 rounded text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover transition-colors";

#[component]
pub fn ColumnHeaderMenu(swimlane_id: String) -> Element {
    let page = use_board_page();
    let project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    rsx! {
        div {
            class: "flex-shrink-0 flex",
            onclick: move |event: MouseEvent| stop(&event),
            KebabMenu {
                label: t!("Column actions"),
                icon: rsx! {
                    Icon { icon: ELLIPSIS, size: 14.0 }
                },
                trigger_class: TRIGGER_CLASS,
                trigger_test_id: "column-menu-btn",
                menu_test_id: "column-menu",
                draw: move |close: Callback<()>| {
                    let edited = (page.clone(), swimlane_id.clone());
                    let collapsed = project_id.clone().map(|id| (page.clone(), id, swimlane_id.clone()));
                    rsx! {
                        KebabMenuItem {
                            icon: rsx! {
                                Icon { icon: SETTINGS_2, size: 14.0 }
                            },
                            label: t!("Edit column"),
                            test_id: "column-menu-edit",
                            onclick: move |_| {
                                close.call(());
                                let (page, swimlane_id) = &edited;
                                page.board.set(|state| state.open_board_manager(Some(swimlane_id)));
                            },
                        }
                        if let Some((page, project_id, swimlane_id)) = collapsed {
                            KebabMenuItem {
                                icon: rsx! {
                                    Icon { icon: CHEVRONS_LEFT, size: 14.0 }
                                },
                                label: t!("Collapse column"),
                                test_id: "column-menu-collapse",
                                onclick: move |_| {
                                    close.call(());
                                    page.configs.set_column_collapsed(&project_id, &swimlane_id, true);
                                },
                            }
                        }
                    }
                },
            }
        }
    }
}
