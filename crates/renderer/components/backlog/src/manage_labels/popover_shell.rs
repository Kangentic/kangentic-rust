use dioxus::prelude::*;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::page::ElementRef;

/// The popover under a button that edits the labels or the priorities.
#[component]
pub fn PopoverShell(open: bool, popover: ElementRef, children: Element) -> Element {
    rsx! {
        OverlayPopover {
            open,
            popover,
            transform_origin: "top left",
            class: "absolute left-0 top-full mt-1 z-50 bg-surface-raised border border-edge rounded-lg shadow-xl w-[320px] max-h-[420px] overflow-y-auto",
            {children}
        }
    }
}
