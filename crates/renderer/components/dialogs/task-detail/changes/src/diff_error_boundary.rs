//! `DiffErrorBoundary.tsx`

use dioxus::core::{ErrorContext, provide_context};
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::REFRESH_CW;

use crate::app::use_changes_app;

/// Keeps a diff that cannot be drawn from taking the whole window down.
#[component]
pub fn DiffErrorBoundary(children: Element) -> Element {
    let app = use_changes_app();
    // An error goes to the nearest one of these above the component that failed.
    let errors = use_hook(|| provide_context(ErrorContext::new(None)));
    let seen = errors.clone();
    use_effect(move || {
        if let Some(error) = seen.error() {
            tracing::error!(%error, "DiffViewer error:");
            app.elsewhere.diff_boundary_caught(&error);
        }
    });
    let Some(error) = errors.error() else {
        return children;
    };
    let message = Some(error.to_string()).filter(|message| !message.is_empty());
    rsx! {
        div { class: "flex flex-col items-center justify-center h-full gap-2 p-4",
            span { class: "text-xs text-red-400",
                {message.unwrap_or_else(|| t!("Failed to load diff viewer"))}
            }
            button {
                onclick: move |_| errors.clear_errors(),
                class: "flex items-center gap-1.5 text-xs px-3 py-1 rounded bg-surface-raised hover:bg-surface-raised/80 text-fg-secondary transition-colors",
                Icon { icon: REFRESH_CW, size: 12.0 }
                {t!("Retry")}
            }
        }
    }
}
