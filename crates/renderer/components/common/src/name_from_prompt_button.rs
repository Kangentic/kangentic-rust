use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::retrieval::answer_agent::naming_agent_ready;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{AgentSummarizeInput, AgentSummarizeResult};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{LOADER_CIRCLE, SPARKLES};
use kangentic_ui_kit::link::use_core;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant};
use kangentic_ui_utils_text::tooltip::tip_label;

use crate::Tooltip;
use crate::messages::{Summarize, caught};
use crate::outside::use_outside;

/// Whether an agent can name a task from this description: `useNameFromPromptAvailable`.
#[must_use]
pub fn use_name_from_prompt_available(description: &str) -> bool {
    let outside = use_outside();
    let automation = outside.automation_config();
    naming_agent_ready(&outside.agent_list(), automation.as_ref(), true)
        && !trim(description).is_empty()
}

/// `String(error)`
fn error_text(error: &CaughtError) -> String {
    let name = error.name.as_deref().unwrap_or("Error");
    if error.message.is_empty() {
        name.to_owned()
    } else {
        format!("{name}: {}", error.message)
    }
}

/// Has an agent write a title from the description. It shows only when one can.
#[component]
pub fn NameFromPromptButton(
    #[props(into)] description: String,
    ontitle: EventHandler<String>,
) -> Element {
    let core = use_core();
    let outside = use_outside();
    let available = use_name_from_prompt_available(&description);
    let mut is_pending = use_signal(|| false);
    let ask = use_callback(move |()| {
        let prompt = trim(&description).to_owned();
        if prompt.is_empty() || is_pending() {
            return;
        }
        is_pending.set(true);
        let (core, outside) = (core.clone(), outside.clone());
        // It ends with the component, so nothing is said once the dialog is closed.
        spawn(async move {
            let input = AgentSummarizeInput {
                prompt,
                project_id: Some(outside.current_project_id()),
                task_id: None,
            };
            match core.request(&Summarize { input }).await {
                Ok(AgentSummarizeResult::Ok { title, .. }) => ontitle.call(title),
                Ok(AgentSummarizeResult::Failed { reason, .. }) => {
                    outside.add_toast(TimedToastInput {
                        title: t!("Couldn't generate title"),
                        message: Some(outside.as_sentence(&reason)),
                        variant: ToastVariant::Warning,
                        reported: None,
                    })
                }
                Err(failure) => {
                    let error = caught(&failure);
                    let fields = outside.failure_toast_fields(&error, &error_text(&error));
                    outside.add_toast(fields.into_toast(t!("Couldn't generate title")));
                }
            }
            is_pending.set(false);
        });
    });
    if !available {
        return VNode::empty();
    }
    let is_pending = is_pending();
    rsx! {
        Tooltip {
            label: tip_label(
                is_pending,
                Some(&t!("Generating a title")),
                Some(&t!("Generate a title from the description")),
            ),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| ask.call(()),
                    disabled: is_pending,
                    "data-testid": "name-from-prompt-button",
                    "aria-label": t!("Generate a title from the description"),
                    class: "flex-shrink-0 inline-flex items-center justify-center w-9 h-9 text-fg-muted hover:text-accent-fg bg-surface-control border border-edge-input hover:border-accent rounded transition-colors disabled:opacity-50 disabled:cursor-not-allowed",
                    ..tip,
                    if is_pending {
                        Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                    } else {
                        Icon { icon: SPARKLES, size: 14.0 }
                    }
                }
            },
        }
    }
}
