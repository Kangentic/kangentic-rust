use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{RendererErrorContext, RendererErrorContextBoundary};
use kangentic_ui_helpers_board::chunk_load_error::is_chunk_load_error;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::REFRESH_CW;
use kangentic_ui_kit::link::use_core;

use crate::error_boundary::{message_of, use_caught_errors};
use crate::page;

/// The boundary around one part of the window, so the rest goes on when it fails.
#[component]
pub fn PanelErrorBoundary(
    children: Element,
    /// Its name in English, for a report. `label` stands in for it.
    panel: Option<String>,
    /// The whole line that says what failed.
    message: Option<String>,
    /// What failed, for the usual line.
    label: Option<String>,
    fallback_class: Option<String>,
    ondismiss: Option<EventHandler<()>>,
) -> Element {
    let context = RendererErrorContext {
        boundary: RendererErrorContextBoundary::Panel,
        panel: panel.or_else(|| label.clone()),
    };
    let errors = use_caught_errors(&use_core(), context, || {});
    let Some(error) = errors.error() else {
        return children;
    };
    let error_message = message_of(&error);
    let is_not_loaded = is_chunk_load_error(error_message.as_deref().unwrap_or_default());
    let given = |text: Option<String>| text.filter(|text| !text.is_empty());
    let failure_line = given(message).unwrap_or_else(|| match given(label) {
        Some(label) => t!("Failed to load the {panelLabel}", panelLabel = label),
        None => t!("Failed to load the panel"),
    });
    let class = fallback_class.unwrap_or_else(|| {
        "flex h-full w-full flex-col items-center justify-center gap-2 p-4 text-center".to_owned()
    });
    rsx! {
        div { "data-testid": "panel-error-boundary", class,
            span { class: "text-sm text-fg-secondary", {failure_line} }
            if let Some(message) = error_message {
                span { class: "text-xs text-fg-muted max-w-xs break-words", {message} }
            }
            button {
                onclick: move |_| {
                    if is_not_loaded {
                        page::reload();
                    } else {
                        errors.clear_errors();
                    }
                },
                "data-testid": "panel-error-retry",
                class: "flex items-center gap-1.5 text-xs px-3 py-1 rounded bg-surface-raised hover:bg-surface-raised/80 text-fg-secondary transition-colors",
                Icon { icon: REFRESH_CW, size: 12.0 }
                if is_not_loaded {
                    {t!("Reload", context: "Action")}
                } else {
                    {t!("Retry", context: "Action")}
                }
            }
            if let Some(ondismiss) = ondismiss {
                button {
                    onclick: move |_| ondismiss.call(()),
                    "data-testid": "panel-error-dismiss",
                    class: "text-xs px-3 py-1 rounded bg-surface-raised hover:bg-surface-raised/80 text-fg-secondary transition-colors",
                    {t!("Close", context: "Action")}
                }
            }
        }
    }
}
