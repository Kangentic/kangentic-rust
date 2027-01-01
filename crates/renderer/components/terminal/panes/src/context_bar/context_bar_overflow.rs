//! The button at the end of the bar that shows the pills that folded away.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::use_popover_position;
use kangentic_ui_common::page::{ElementRef, use_element_ref, use_escape, use_outside_press};

use crate::context_bar::context_bar_fold::ContextBarFoldId;
use crate::context_bar::context_bar_pill::PILL;
use crate::context_bar::context_bar_popover::ABOVE;

#[derive(Clone, PartialEq)]
pub struct ContextBarOverflowItem {
    pub id: ContextBarFoldId,
    pub node: Element,
}

#[component]
pub fn ContextBarOverflow(
    button: ElementRef,
    items: Vec<ContextBarOverflowItem>,
    open: bool,
    onopenchange: EventHandler<bool>,
) -> Element {
    let list = use_element_ref();
    let count = items.len();
    let list_open = open && count > 0;
    let origin = use_popover_position(&button, &list, list_open, ABOVE).corner_origin();
    use_outside_press(list_open, [&list, &button], move || {
        onopenchange.call(false)
    });
    use_escape(list_open, move |event| {
        event.stop_propagation();
        onopenchange.call(false);
    });

    let idle = count == 0;
    // It stays in the page while nothing is folded, because the fold needs its width.
    let idle_class = if idle {
        "absolute invisible pointer-events-none"
    } else {
        ""
    };
    rsx! {
        button {
            onmounted: move |event| button.keep(&event),
            r#type: "button",
            onclick: move |_| onopenchange.call(!open),
            class: "{PILL} text-fg-secondary font-semibold tabular-nums cursor-pointer hover:bg-surface-hover {idle_class}",
            "aria-label": t!("{count, plural, one {Show # more} other {Show # more}}", count = count),
            "aria-expanded": "{list_open}",
            "aria-hidden": idle.then_some("true"),
            "inert": idle.then_some(kangentic_ui_kit::INERT),
            "data-fold-more": "",
            "data-testid": "context-bar-overflow",
            {t!("+{count}", count = count.to_string())}
        }
        if list_open {
            OverlayPopover {
                open: true,
                popover: list,
                portal: true,
                transform_origin: origin,
                class: "fixed z-[2147483646] flex flex-col items-start gap-1.5 rounded-lg border border-edge bg-surface p-1.5 text-xs shadow-xl max-h-[min(340px,var(--popover-available-height,340px))] overflow-y-auto",
                "data-testid": "context-bar-overflow-list",
                for item in items {
                    div { key: "{item.id.as_str()}", class: "flex", "data-overflow-item": item.id.as_str(), {item.node} }
                }
            }
        }
    }
}
