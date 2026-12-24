use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::PopOutDescriptor;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::SQUARE_ARROW_UP_RIGHT_EXIT;

use super::app::use_pop_out_app;
use super::use_pop_out::use_pop_out;

/// Opens something in a window of its own, or brings that window to the front.
#[component]
pub fn PopOutButton(
    descriptor: PopOutDescriptor,
    /// Its name instead of the usual one.
    label: Option<String>,
    /// Shows the name beside the icon.
    #[props(default)]
    labeled: bool,
    /// Fainter, beside other quiet buttons.
    #[props(default)]
    subtle: bool,
    /// Opens the window instead of the plain open.
    on_open: Option<Callback>,
) -> Element {
    let app = use_pop_out_app();
    let window = use_pop_out(&descriptor);
    let name = label.unwrap_or_else(|| {
        if window.is_open {
            t!("Focus detached window")
        } else {
            t!("Open in new window")
        }
    });
    let click = use_callback(move |()| {
        if window.is_open {
            window.focus();
        } else if let Some(on_open) = on_open {
            on_open(());
        } else {
            window.open();
        }
    });
    let test_id = format!("pop-out-button-{}", descriptor.kind().as_str());
    if labeled {
        return rsx! {
            button {
                r#type: "button",
                onclick: move |_| click(()),
                class: "flex items-center gap-1.5 rounded-full border border-edge py-1 pl-2 pr-2.5 text-xs font-medium text-fg-muted hover:text-fg hover:bg-surface-hover/50 transition-colors",
                "data-testid": test_id,
                Icon { icon: SQUARE_ARROW_UP_RIGHT_EXIT, size: 16.0 }
                span { class: "whitespace-nowrap", "{name}" }
            }
        };
    }
    let tone = if subtle {
        "text-fg-faint hover:text-fg-tertiary"
    } else {
        "text-fg-muted hover:text-fg"
    };
    let label = name.clone();
    let button = Box::new(move |tip: Vec<Attribute>| {
        rsx! {
            button {
                r#type: "button",
                onclick: move |_| click(()),
                class: "p-1.5 hover:bg-surface-hover rounded transition-colors flex-shrink-0 {tone}",
                "aria-label": label.clone(),
                "data-testid": test_id.clone(),
                ..tip,
                Icon { icon: SQUARE_ARROW_UP_RIGHT_EXIT, size: 16.0 }
            }
        }
    });
    app.screens.tooltip(name, button)
}
