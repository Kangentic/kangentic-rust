use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::overlays::menu_flyout::use_press_outside_menu;
use kangentic_ui_common::overlays::move_to_rows::{MOVE_HEADER_CLASS, MoveToRows};
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_stores_board::MoveTargets;

/// The menu with the columns of the open board, and the other boards. It is open for as long as it is drawn.
#[component]
pub fn PromotePopover(
    trigger: ElementRef,
    targets: MoveTargets,
    /// Hears the id of the column.
    onselect: EventHandler<String>,
    onclose: EventHandler<()>,
) -> Element {
    let popover = use_element_ref();
    use_popover_position(&trigger, &popover, true, PopoverOptions::FIXED);
    use_press_outside_menu(true, [&popover, &trigger], move || onclose.call(()));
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
            div { class: MOVE_HEADER_CLASS, {t!("Move to")} }
            MoveToRows { targets, onpick: onselect, row_test_id: "promote-move-to" }
        }
    }
}
