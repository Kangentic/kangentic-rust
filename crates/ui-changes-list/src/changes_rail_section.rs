//! A section under the file list that opens and closes: `ChangesRailSection.tsx`.

use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHEVRON_RIGHT;

/// The height of a section's header, and of a closed section.
pub const RAIL_SECTION_HEADER_PX: f64 = 28.0;

/// How tall an open section is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyHeight {
    Pixels(f64),
    /// As tall as what is in it, up to `max_body_height`.
    Content,
}

/// A length as React writes it: no unit after a zero.
fn pixels(length: f64) -> String {
    if length == 0.0 {
        "0".to_owned()
    } else {
        format!("{length}px")
    }
}

#[component]
pub fn ChangesRailSection(
    open: bool,
    on_toggle: EventHandler<()>,
    label: Element,
    trailing: Option<Element>,
    /// Beside the header's button, because a button cannot hold another one.
    actions: Option<Element>,
    /// Without it only the header is there, and it is no button.
    #[props(default = true)]
    collapsible: bool,
    #[props(into)] test_id_prefix: String,
    body_height: BodyHeight,
    max_body_height: Option<f64>,
    #[props(default)] animate_height: bool,
    children: Element,
) -> Element {
    let layout = if actions.is_some() {
        "flex h-full min-w-0 flex-1 items-center gap-1.5 pl-2 pr-1 text-fg-secondary"
    } else {
        "flex h-full min-w-0 flex-1 items-center gap-1.5 pl-2 pr-2 text-fg-secondary"
    };
    let header_label = rsx! {
        span { class: "min-w-0 truncate text-xs font-medium", {label} }
    };
    let body_class = match body_height {
        BodyHeight::Content if open => "min-h-0 overflow-y-auto",
        BodyHeight::Pixels(_) if animate_height => {
            "min-h-0 overflow-hidden transition-[height] duration-200 ease-out motion-reduce:transition-none [.no-motion_&]:transition-none"
        }
        _ => "min-h-0 overflow-hidden",
    };
    let body_style = match body_height {
        BodyHeight::Content if open => max_body_height.map(|height| format!("max-height:{}", pixels(height))),
        BodyHeight::Pixels(height) if open => Some(format!("height:{}", pixels(height))),
        _ => Some("height:0".to_owned()),
    };
    rsx! {
        div {
            class: "flex flex-col min-h-0 flex-shrink border-t border-edge",
            "data-testid": "{test_id_prefix}-section",
            div {
                class: "flex flex-shrink-0 items-center",
                style: "height:{RAIL_SECTION_HEADER_PX}px",
                if collapsible {
                    button {
                        r#type: "button",
                        onclick: move |_| on_toggle.call(()),
                        "aria-expanded": if open { "true" } else { "false" },
                        class: "{layout} text-left hover:bg-surface-hover hover:text-fg transition-colors",
                        "data-testid": "{test_id_prefix}-toggle",
                        Icon {
                            icon: CHEVRON_RIGHT,
                            size: 14.0,
                            class: if open { "flex-shrink-0 text-fg-muted transition-transform rotate-90" } else { "flex-shrink-0 text-fg-muted transition-transform" },
                        }
                        {header_label}
                        {trailing}
                    }
                } else {
                    div { class: layout, "data-testid": "{test_id_prefix}-header",
                        span { class: "w-[14px] flex-shrink-0", "aria-hidden": "true" }
                        {header_label}
                        {trailing}
                    }
                }
                {actions}
            }
            if collapsible {
                div {
                    class: body_class,
                    style: body_style,
                    "aria-hidden": (!open).then_some("true"),
                    {children}
                }
            }
        }
    }
}
