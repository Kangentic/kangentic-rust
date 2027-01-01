//! The list of commands under the header's button for them: `CommandPalettePopover.tsx`.

use dioxus::prelude::*;
use kangentic_shared_types::AgentCommand;
use kangentic_ui_common::Portal;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::page::{ElementRef, use_element_ref, use_outside_press};

use crate::task_detail_header::command_search_list::CommandSearchList;

/// A press outside closes it. As in the original, its own button is outside too.
#[component]
pub fn CommandPalettePopover(
    trigger: ElementRef,
    cwd: Option<String>,
    onselect: EventHandler<AgentCommand>,
    onclose: EventHandler<()>,
) -> Element {
    let popover = use_element_ref();
    use_popover_position(&trigger, &popover, true, PopoverOptions::FIXED);
    use_outside_press(true, [&popover], move || onclose.call(()));
    rsx! {
        Portal {
            onplaced: move |element| popover.set(Some(element)),
            draw: move |portal: Vec<Attribute>| rsx! {
                div {
                    transform_origin: "top center",
                    class: "fixed w-[280px] max-h-[min(300px,var(--popover-available-height,300px))] bg-surface-raised border border-edge-input rounded-md shadow-xl z-[2147483646] flex flex-col overflow-hidden overlay-popover-in",
                    // A click on the board closes this, and not the window under it.
                    "data-dismissable-layer": "true",
                    "data-testid": "command-palette-popover",
                    ..portal,
                    CommandSearchList { cwd: cwd.clone(), onselect, onclose }
                }
            },
        }
    }
}
