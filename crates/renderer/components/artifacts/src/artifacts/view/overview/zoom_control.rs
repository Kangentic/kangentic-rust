use dioxus::prelude::*;
use kangentic_i18n::{format_percent, language, t};
use kangentic_shared_content::artifacts::viewer_protocol::ViewerZoomKey;
use kangentic_shared_types::ViewerFit;
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{IconData, MAXIMIZE, MAXIMIZE_2};

use crate::artifacts::view::agent::artifact_tool_choice::artifact_zoom_key;
use crate::artifacts::view::floating_pill_classes::FLOAT_SURFACE_CLASS;

/// The zoom of a canvas, and the fits.
#[component]
pub fn ZoomControl(
    /// `None` until the page says it.
    zoom: Option<f64>,
    fit: Option<ViewerFit>,
    onreset: EventHandler<()>,
    /// The overview has no boards to be as wide as.
    onfitwidth: Option<EventHandler<()>>,
    onfitview: EventHandler<()>,
) -> Element {
    let percent = |value: f64| format_percent(language(), value);
    let widest = percent(1.0);
    let value = zoom.map(percent).unwrap_or_default();
    let at_full = zoom.is_some_and(|zoom| (99.5..100.5).contains(&(zoom * 100.0)));
    let class = if at_full {
        "grid h-8 items-center justify-items-center px-2 text-xs leading-4 tabular-nums outline-none transition-colors hover:bg-surface-hover/50 focus-visible:bg-surface-hover/50 text-fg-muted"
    } else {
        "grid h-8 items-center justify-items-center px-2 text-xs leading-4 tabular-nums outline-none transition-colors hover:bg-surface-hover/50 focus-visible:bg-surface-hover/50 text-fg"
    };
    rsx! {
        div {
            class: "pointer-events-auto flex w-fit items-stretch justify-self-end overflow-hidden rounded-lg border border-transparent {FLOAT_SURFACE_CLASS} has-[:focus-visible]:border-accent",
            "data-testid": "artifact-zoom",
            Tooltip {
                label: t!("Reset zoom to 100%"),
                keys: artifact_zoom_key(ViewerZoomKey::Reset),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onmousedown: move |event| event.prevent_default(),
                        onclick: move |_| onreset.call(()),
                        "aria-label": t!("Reset zoom"),
                        class,
                        "data-testid": "artifact-zoom-percent",
                        ..tip,
                        // As wide as 100% at any zoom, so the control does not jump.
                        span { class: "invisible col-start-1 row-start-1", "aria-hidden": "true", {widest.clone()} }
                        span { class: "col-start-1 row-start-1", "data-testid": "artifact-zoom-value", {value.clone()} }
                    }
                },
            }
            if let Some(onfitwidth) = onfitwidth {
                FitButton {
                    icon: MAXIMIZE,
                    label: t!("Fit width"),
                    keys: artifact_zoom_key(ViewerZoomKey::Width),
                    lit: fit == Some(ViewerFit::Width),
                    onfit: onfitwidth,
                    onreset,
                    test_id: "artifact-fit-width",
                }
            }
            FitButton {
                icon: MAXIMIZE_2,
                label: t!("Fit view"),
                keys: artifact_zoom_key(ViewerZoomKey::View),
                lit: fit == Some(ViewerFit::View),
                onfit: onfitview,
                onreset,
                test_id: "artifact-fit-view",
            }
        }
    }
}

/// A fit. Pressing the lit one goes back to 100%.
#[component]
fn FitButton(
    icon: IconData,
    label: String,
    keys: &'static str,
    lit: bool,
    onfit: EventHandler<()>,
    onreset: EventHandler<()>,
    test_id: &'static str,
) -> Element {
    let class = if lit {
        "flex h-8 items-center px-[11px] outline-none transition-colors bg-surface-hover text-fg"
    } else {
        "flex h-8 items-center px-[11px] outline-none transition-colors text-fg-tertiary hover:bg-surface-hover/50 focus-visible:bg-surface-hover/50"
    };
    rsx! {
        span { class: "w-px bg-edge", "aria-hidden": "true" }
        Tooltip {
            label: label.clone(),
            keys,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onmousedown: move |event| event.prevent_default(),
                    onclick: move |_| if lit { onreset.call(()) } else { onfit.call(()) },
                    "aria-label": label.clone(),
                    "aria-pressed": lit.to_string(),
                    class,
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 14.0 }
                }
            },
        }
    }
}
