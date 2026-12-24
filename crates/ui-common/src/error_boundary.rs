//! What the window shows when a component fails.
//!
//! In the original a component fails by throwing. Here it gives back an error: `?` in a component, or
//! `dioxus::prelude::bail!`. A panic ends the page's program, so no boundary sees it.

use dioxus::core::{CapturedError, ErrorContext, provide_context};
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{RendererErrorContext, RendererErrorContextBoundary};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{POWER, REFRESH_CW, ROTATE_CCW};
use kangentic_ui_kit::link::{Core, use_core};

use crate::messages::{Restart, SetFocused, TrackRendererError, caught, send};
use crate::outside::use_outside;
use crate::page;
use crate::root_restart_failure::RootRestartFailure;

/// Catches the errors of the components below, and calls `report` for each one.
pub(crate) fn use_caught_errors(
    core: &Core,
    context: RendererErrorContext,
    mut before: impl FnMut() + 'static,
) -> ErrorContext {
    // An error goes to the nearest one of these above the component that failed.
    let errors = use_hook(|| provide_context(ErrorContext::new(None)));
    let outside = use_outside();
    let core = core.clone();
    let seen = errors.clone();
    // It runs once more only when another error came or the last one was cleared.
    use_effect(move || {
        let Some(error) = seen.error() else {
            return;
        };
        before();
        tracing::error!(%error, boundary = ?context.boundary, "a component failed");
        let message = error.to_string();
        send(
            &core,
            TrackRendererError {
                message,
                context: Some(context.clone()),
            },
        );
        outside.report_boundary_error(&error, &context);
    });
    errors
}

/// The text of an error, or `None` when it has none.
pub(crate) fn message_of(error: &CapturedError) -> Option<String> {
    Some(error.to_string()).filter(|message| !message.is_empty())
}

/// The boundary around the whole window.
#[component]
pub fn ErrorBoundary(children: Element) -> Element {
    let core = use_core();
    let outside = use_outside();
    let mut restart_failure = use_signal(|| None::<CaughtError>);
    let context = RendererErrorContext {
        boundary: RendererErrorContextBoundary::Root,
        panel: None,
    };
    let errors = use_caught_errors(&core, context, {
        let core = core.clone();
        let outside = outside.clone();
        move || {
            restart_failure.set(None);
            // No terminal is in view any more, so main stops sending their output.
            send(&core, SetFocused::default());
            outside.no_terminal_is_focused();
        }
    });
    let Some(error) = errors.error() else {
        return children;
    };
    let restart = move |_| {
        let core = core.clone();
        restart_failure.set(None);
        spawn(async move {
            if let Err(failure) = core.request(&Restart {}).await {
                restart_failure.set(Some(caught(&failure)));
            }
        });
    };
    rsx! {
        div { class: "flex flex-col items-center justify-center h-screen bg-surface text-fg-tertiary gap-4 p-8",
            h1 { class: "text-xl font-semibold text-fg", {t!("Something went wrong")} }
            p { class: "text-sm text-fg-muted max-w-md text-center",
                {message_of(&error).unwrap_or_else(|| t!("An unexpected error occurred."))}
            }
            div { class: "flex items-center gap-2",
                button {
                    onclick: |_| page::reload(),
                    "data-testid": "root-error-reload",
                    class: "flex items-center gap-2 px-4 py-2 bg-accent-emphasis hover:bg-accent rounded-md text-sm text-accent-on transition-colors",
                    Icon { icon: REFRESH_CW, class: "w-4 h-4" }
                    {t!("Reload", context: "Action")}
                }
                button {
                    onclick: move |_| {
                        restart_failure.set(None);
                        errors.clear_errors();
                    },
                    "data-testid": "root-error-retry",
                    class: "flex items-center gap-2 px-4 py-2 bg-surface-hover hover:bg-edge-input rounded-md text-sm text-fg-secondary transition-colors",
                    Icon { icon: ROTATE_CCW, class: "w-4 h-4" }
                    {t!("Try again")}
                }
                if outside.can_restart_app() {
                    button {
                        onclick: restart,
                        "data-testid": "root-error-restart",
                        class: "flex items-center gap-2 px-4 py-2 bg-surface-hover hover:bg-edge-input rounded-md text-sm text-fg-secondary transition-colors",
                        Icon { icon: POWER, class: "w-4 h-4" }
                        {t!("Restart", context: "Action")}
                    }
                }
            }
            if let Some(error) = restart_failure() {
                RootRestartFailure { error }
            }
        }
    }
}
