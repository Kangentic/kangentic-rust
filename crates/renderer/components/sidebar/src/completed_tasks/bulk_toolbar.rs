use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Swimlane;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ROTATE_CCW, TRASH_2};
use kangentic_ui_stores_board::Rows;

use crate::completed_tasks::restore_popover::RestorePopover;

/// What can be done with the selected tasks, over the foot of the list.
#[component]
pub fn BulkToolbar(
    selected_count: usize,
    swimlanes: Rows<Swimlane>,
    /// Hears the id of the column.
    onrestore: EventHandler<String>,
    ondelete: EventHandler<()>,
) -> Element {
    let mut shows_restore_picker = use_signal(|| false);
    let toolbar = use_element_ref();
    let trigger = toolbar.clone();
    rsx! {
        div {
            onmounted: move |event| toolbar.keep(&event),
            class: "absolute bottom-4 left-1/2 -translate-x-1/2 z-30 bg-surface-raised border border-edge rounded-lg shadow-xl px-4 py-2.5 flex items-center gap-4",
            span { class: "text-sm text-fg-muted font-medium tabular-nums",
                {t!("{selectedCount} selected", selectedCount = selected_count)}
            }
            div { class: "w-px h-5 bg-edge" }
            button {
                r#type: "button",
                onclick: move |_| shows_restore_picker.toggle(),
                class: "flex items-center gap-1.5 text-sm text-fg-secondary hover:text-fg px-2 py-1 rounded hover:bg-surface-hover/40 transition-colors",
                "data-testid": "bulk-restore-btn",
                Icon { icon: ROTATE_CCW, size: 14.0 }
                {t!("Restore", context: "task action")}
            }
            button {
                r#type: "button",
                onclick: move |_| ondelete.call(()),
                class: "flex items-center gap-1.5 text-sm text-red-400 hover:text-red-300 px-2 py-1 rounded hover:bg-surface-hover/40 transition-colors",
                "data-testid": "bulk-delete-btn",
                Icon { icon: TRASH_2, size: 14.0 }
                {t!("Delete")}
            }
            if shows_restore_picker() {
                RestorePopover {
                    trigger,
                    swimlanes,
                    onselect: move |swimlane_id| {
                        shows_restore_picker.set(false);
                        onrestore.call(swimlane_id);
                    },
                    onclose: move |()| shows_restore_picker.set(false),
                }
            }
        }
    }
}
