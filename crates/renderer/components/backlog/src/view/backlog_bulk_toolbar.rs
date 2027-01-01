use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Swimlane;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{SQUARE_ARROW_RIGHT, TRASH_2};
use kangentic_ui_stores_board::Rows;

use crate::view::promote_popover::PromotePopover;

/// What can be done with the selected tasks, over the foot of the list.
#[component]
pub fn BacklogBulkToolbar(
    selected_count: usize,
    swimlanes: Rows<Swimlane>,
    onmovetoboard: EventHandler<String>,
    ondelete: EventHandler<()>,
) -> Element {
    let mut show_column_picker = use_signal(|| false);
    let toolbar = use_element_ref();
    let trigger = toolbar.clone();
    rsx! {
        div {
            onmounted: move |event| toolbar.keep(&event),
            class: "absolute bottom-4 left-1/2 -translate-x-1/2 z-30 bg-surface-raised border border-edge rounded-lg shadow-xl px-4 py-2.5 flex items-center gap-4",
            "data-testid": "backlog-bulk-toolbar",
            span { class: "text-sm text-fg-muted font-medium tabular-nums",
                {t!("{selectedCount} selected", selectedCount = selected_count)}
            }
            div { class: "w-px h-5 bg-edge" }
            button {
                r#type: "button",
                onclick: move |_| show_column_picker.toggle(),
                class: "flex items-center gap-1.5 text-sm text-fg-secondary hover:text-fg px-2 py-1 rounded hover:bg-surface-hover/40 transition-colors",
                "data-testid": "bulk-move-to-board-btn",
                Icon { icon: SQUARE_ARROW_RIGHT, size: 14.0 }
                {t!("Move to Board")}
            }
            button {
                r#type: "button",
                onclick: move |_| ondelete.call(()),
                class: "flex items-center gap-1.5 text-sm text-fg-secondary hover:text-danger px-2 py-1 rounded hover:bg-surface-hover/40 transition-colors",
                "data-testid": "bulk-delete-btn",
                Icon { icon: TRASH_2, size: 14.0 }
                {t!("Delete", context: "button")}
            }
            if show_column_picker() {
                PromotePopover {
                    trigger,
                    swimlanes,
                    onselect: move |swimlane_id| {
                        show_column_picker.set(false);
                        onmovetoboard.call(swimlane_id);
                    },
                    onclose: move |()| show_column_picker.set(false),
                }
            }
        }
    }
}
