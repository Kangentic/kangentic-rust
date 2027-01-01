use dioxus::prelude::*;

use crate::outside::SuggestionMenuState;
use crate::overlays::overlay_popover::OverlayPopover;

/// The list under a text field that suggests what to type.
#[component]
pub fn SuggestionMenu(
    menu: SuggestionMenuState,
    open: bool,
    id: Option<String>,
    #[props(into)] test_id: String,
    children: Element,
) -> Element {
    rsx! {
        OverlayPopover {
            open,
            popover: menu.popover,
            portal: true,
            transform_origin: menu.placement.center_origin(),
            class: "fixed z-[2147483646] max-h-44 overflow-y-auto rounded border border-edge-input bg-surface-raised py-1 text-sm shadow-xl",
            role: "listbox",
            id,
            "data-testid": test_id,
            {children}
        }
    }
}

#[component]
pub fn SuggestionOption(
    selected: bool,
    onchoose: EventHandler<()>,
    #[props(into)] test_id: String,
    children: Element,
) -> Element {
    let look = if selected { "bg-surface-hover" } else { "" };
    rsx! {
        button {
            r#type: "button",
            role: "option",
            "aria-selected": "{selected}",
            // The field keeps the focus.
            onmousedown: move |event| event.prevent_default(),
            onclick: move |_| onchoose.call(()),
            class: "flex w-full items-center justify-between gap-3 px-3 py-1.5 text-left font-mono text-fg-tertiary hover:bg-surface-hover {look}",
            "data-testid": test_id,
            {children}
        }
    }
}
