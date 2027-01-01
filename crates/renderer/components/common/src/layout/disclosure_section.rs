use dioxus::core::current_scope_id;
use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_RIGHT};

/// A box that opens under its title. With `open` the caller says whether it is open, and without it the
/// section keeps that itself.
#[component]
pub fn DisclosureSection(
    title: Element,
    open: Option<bool>,
    onopenchange: Option<EventHandler<bool>>,
    #[props(default)] default_open: bool,
    #[props(default)] disabled: bool,
    test_id: Option<String>,
    children: Element,
) -> Element {
    let mut is_open_inside = use_signal(|| default_open);
    let own_id = use_hook(|| format!("disclosure-{}", current_scope_id().0));
    let inside = is_open_inside();
    let is_open = open.unwrap_or(inside);
    let panel_id = format!("{}-panel", test_id.as_ref().unwrap_or(&own_id));
    let panel_test_id = test_id.as_ref().map(|test_id| format!("{test_id}-panel"));
    let toggle = move |_| {
        if disabled {
            return;
        }
        if open.is_none() {
            is_open_inside.set(!is_open);
        }
        if let Some(onopenchange) = onopenchange {
            onopenchange.call(!is_open);
        }
    };
    let cursor = if disabled {
        "cursor-not-allowed opacity-50"
    } else {
        "cursor-pointer hover:bg-surface-hover/60"
    };
    let corners = if is_open {
        "rounded-t border-b border-edge-input"
    } else {
        "rounded"
    };
    rsx! {
        div { class: "rounded border border-edge-input bg-surface-raised/40",
            button {
                r#type: "button",
                onclick: toggle,
                disabled,
                "aria-expanded": "{is_open}",
                "aria-controls": panel_id.clone(),
                "data-testid": test_id,
                "data-state": if is_open { "open" } else { "closed" },
                class: "w-full flex items-center gap-2 px-3 py-2 text-xs text-fg-secondary transition-colors {cursor} focus-visible:outline focus-visible:outline-2 focus-visible:outline-fg-faint {corners}",
                Icon {
                    icon: if is_open { CHEVRON_DOWN } else { CHEVRON_RIGHT },
                    size: 12.0,
                    class: "text-fg-faint shrink-0",
                }
                span { class: "font-medium", {title} }
            }
            if is_open {
                div { id: panel_id.clone(), "data-testid": panel_test_id, "data-state": "open", class: "p-3", {children} }
            }
        }
    }
}
