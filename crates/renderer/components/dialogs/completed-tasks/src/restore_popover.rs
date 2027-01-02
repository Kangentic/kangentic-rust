use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Swimlane;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::page::{ElementRef, use_element_ref, use_escape, use_outside_press};
use kangentic_ui_stores_board::Rows;
use kangentic_ui_stores_board::board::is_move_destination;

/// The menu with the columns a finished task can go back to: every one but Done. It is open for as long as it is
/// drawn.
#[component]
pub fn RestorePopover(
    trigger: ElementRef,
    swimlanes: Rows<Swimlane>,
    /// Hears the id of the column.
    onselect: EventHandler<String>,
    onclose: EventHandler<()>,
) -> Element {
    let popover = use_element_ref();
    use_popover_position(&trigger, &popover, true, PopoverOptions::FIXED);
    use_outside_press(true, [&popover, &trigger], move || onclose.call(()));
    // The list under the menu stays open.
    use_escape(true, move |event| {
        event.stop_propagation();
        onclose.call(());
    });
    rsx! {
        OverlayPopover {
            open: true,
            popover,
            portal: true,
            transform_origin: "top center",
            class: "fixed z-[2147483646] bg-surface-raised border border-edge rounded-lg shadow-xl py-1 min-w-[160px]",
            "data-testid": "restore-popover",
            div { class: "px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-faint",
                {t!("Restore to")}
            }
            for lane in swimlanes.iter().filter(|lane| is_move_destination(lane)) {
                button {
                    key: "{lane.id}",
                    r#type: "button",
                    onclick: {
                        let id = lane.id.clone();
                        move |_| onselect.call(id.clone())
                    },
                    class: "w-full px-3 py-1.5 text-sm text-fg-secondary text-left hover:bg-surface-hover/40 flex items-center gap-2",
                    div {
                        class: "w-2 h-2 rounded-full flex-shrink-0",
                        background_color: lane.color.clone(),
                    }
                    {lane.name.clone()}
                }
            }
        }
    }
}
