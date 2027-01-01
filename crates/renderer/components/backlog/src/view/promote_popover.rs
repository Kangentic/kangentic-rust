use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{OrUnknown, Swimlane, SwimlaneRole};
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_stores_board::{Rows, Shared};

/// The columns a backlog task can go to: every one but Done, and none that is hidden.
#[must_use]
pub fn move_targets(swimlanes: &[Shared<Swimlane>]) -> Vec<Shared<Swimlane>> {
    let is_target = |lane: &&Shared<Swimlane>| {
        lane.role != Some(OrUnknown::Known(SwimlaneRole::Done))
            && !lane.is_archived
            && !lane.is_ghost
    };
    swimlanes.iter().filter(is_target).cloned().collect()
}

/// The menu with the columns of the board. It is open for as long as it is drawn.
#[component]
pub fn PromotePopover(
    trigger: ElementRef,
    swimlanes: Rows<Swimlane>,
    onselect: EventHandler<String>,
    onclose: EventHandler<()>,
) -> Element {
    let popover = use_element_ref();
    use_popover_position(&trigger, &popover, true, PopoverOptions::FIXED);
    page::use_outside_press(true, [&popover, &trigger], move || onclose.call(()));
    page::use_escape(true, move |event| {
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
            "data-testid": "promote-popover",
            div { class: "px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-faint",
                {t!("Move to")}
            }
            for lane in move_targets(&swimlanes) {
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
