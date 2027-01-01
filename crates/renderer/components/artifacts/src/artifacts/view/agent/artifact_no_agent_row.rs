use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::SETTINGS;

use super::open_artifacts_agent_settings::open_artifacts_agent_settings;
use crate::app::use_artifacts_app;
use crate::artifacts::view::floating_pill_classes::FLOAT_SURFACE_CLASS;

/// In place of the message box while no agent takes messages.
#[component]
pub fn ArtifactNoAgentRow() -> Element {
    let app = use_artifacts_app();
    rsx! {
        div {
            class: "pointer-events-auto flex h-10 min-w-0 items-center gap-1.5 rounded-[20px] border border-transparent {FLOAT_SURFACE_CLASS} pl-3.5 pr-[5px]",
            "data-testid": "artifact-no-agent",
            span { class: "min-w-0 flex-1 truncate text-xs text-fg-tertiary", {t!("Set up an agent to draw or send notes")} }
            button {
                r#type: "button",
                onclick: move |_| open_artifacts_agent_settings(&app),
                class: "flex h-7 flex-shrink-0 items-center gap-1.5 rounded-full bg-accent-emphasis px-3 text-xs font-medium text-accent-on transition-colors hover:bg-accent",
                "data-testid": "artifact-choose-agent",
                Icon { icon: SETTINGS, size: 14.0 }
                {t!("Choose agent")}
            }
        }
    }
}
