use dioxus::prelude::*;
use kangentic_shared_types::{ProjectSearchEntry, ProjectSearchEntryKind};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FILE, FOLDER, LOADER_CIRCLE};
use kangentic_ui_utils_board::input::description_mentions::basename_of_mention_path;

use crate::page::{self, use_element_ref};

/// The files and folders that match what is typed after `@` in a description.
#[component]
pub fn DescriptionMentionMenu(
    items: Vec<ProjectSearchEntry>,
    is_loading: bool,
    active_index: usize,
    /// What it says while there is no item.
    #[props(into)]
    helper_text: String,
    onselect: EventHandler<ProjectSearchEntry>,
    onhover: EventHandler<usize>,
) -> Element {
    let list = use_element_ref();
    let shown = items.clone();
    use_effect({
        let list = list.clone();
        use_reactive!(|active_index, shown| {
            let _ = shown;
            let rows = list
                .get()
                .map(|list| page::all_in(&list, ":scope > button"))
                .unwrap_or_default();
            if let Some(active) = rows.get(active_index) {
                page::scroll_to_nearest(active);
            }
        })
    });
    rsx! {
        div {
            class: "absolute inset-x-3 bottom-3 z-10 flex flex-col max-h-[min(20rem,calc(100%-1.5rem))] overflow-hidden rounded-md border border-edge-input bg-surface-raised shadow-xl overlay-popover-in",
            style: "transform-origin:bottom center",
            "data-testid": "description-mention-menu",
            div { onmounted: move |event| list.keep(&event), class: "min-h-0 flex-1 overflow-y-auto py-1",
                if items.is_empty() {
                    div { class: "px-3 py-2 text-xs text-fg-faint",
                        div { class: "flex items-center gap-2",
                            if is_loading {
                                Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
                            }
                            span { {helper_text} }
                        }
                    }
                }
                for (index , item) in items.into_iter().enumerate() {
                    {
                        let icon = if item.kind == ProjectSearchEntryKind::Directory { FOLDER } else { FILE };
                        let look = if index == active_index { "bg-surface-hover" } else { "" };
                        let name = basename_of_mention_path(&item.path).to_owned();
                        let parent = item.parent_path.clone().unwrap_or_default();
                        rsx! {
                            button {
                                r#type: "button",
                                "data-testid": "description-mention-item",
                                onmousedown: move |event| event.prevent_default(),
                                onmouseenter: move |_| onhover.call(index),
                                onclick: move |_| onselect.call(item.clone()),
                                class: "flex w-full items-center gap-2 px-3 py-2 text-left transition-colors {look}",
                                Icon { icon, size: 14.0, class: "shrink-0 text-fg-faint" }
                                div { class: "min-w-0 flex-1",
                                    div { class: "truncate text-xs font-medium text-fg", {name} }
                                    div { class: "truncate text-[11px] text-fg-faint", {parent} }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
