use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{OnboardingBaseline, OnboardingStepKey};
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, use_close_ref};
use kangentic_ui_common::layout::app_chrome::BESIDE_RAIL_CLASS;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHECK;
use kangentic_ui_stores_board::screen::use_effect_on;

use super::overseer_mascot::{OverseerMascot, OverseerSequence};
use super::use_walkthrough_activation::use_walkthrough_activation;
use super::walkthrough_steps::{
    ONBOARDING_STEP_COUNT, WALKTHROUGH_STEPS, resolve_next_step, step_of,
};
use crate::app::use_artifacts_app;

/// The welcome screen of a new project: five steps, each of which opens the screen it is about.
#[component]
pub fn WelcomeChecklistDialog() -> Element {
    let app = use_artifacts_app();
    let project = use_store(app.projects.store(), |projects| {
        projects.current_project.clone()
    });
    let swimlanes = use_store(&app.board, |board| board.swimlanes.clone());
    let permission_mode = use_store(app.configs.store(), |configs| {
        configs.config.agent.permission_mode.clone()
    });
    let progress = app.elsewhere.use_onboarding_progress();
    let activation = use_walkthrough_activation();
    let close_ref = use_close_ref();
    let mut dismisses_on_close = use_hook(|| CopyValue::new(true));

    // How the project was set up when it was new, so that the first two steps see what changed.
    let set_up = project
        .as_ref()
        .filter(|project| !project.id.is_empty())
        .map(|project| {
            let defaults = (
                project.default_agent.clone(),
                project.default_model.clone(),
                project.default_effort.clone(),
            );
            (project.id.clone(), defaults)
        });
    use_effect_on((set_up.clone(), permission_mode, swimlanes.clone()), {
        let app = app.clone();
        move |(set_up, permission_mode, swimlanes)| {
            let Some((project_id, defaults)) = set_up.clone().filter(|_| !swimlanes.is_empty())
            else {
                return;
            };
            let (default_agent, default_model, default_effort) = defaults;
            app.configs.capture_onboarding_baseline(
                &project_id,
                OnboardingBaseline {
                    default_agent,
                    default_model,
                    default_effort,
                    permission_mode: permission_mode.clone(),
                    swimlane_signature: app.elsewhere.swimlane_signature(swimlanes),
                },
            );
        }
    });
    let Some((project_id, _)) = set_up else {
        return VNode::empty();
    };

    let start = use_callback({
        let close_ref = close_ref.clone();
        move |key: OnboardingStepKey| {
            let Some(step) = step_of(key) else { return };
            activation.start_step(step);
            dismisses_on_close.set(false);
            close_ref.close();
        }
    });
    let lane = app.elsewhere.auto_spawn_lane(&swimlanes);
    let (done_count, is_complete) = (progress.done_count(), progress.is_complete());
    let primary_label = if is_complete {
        t!("Done", context: "onboarding button")
    } else if done_count == 0 {
        t!("Start", context: "onboarding button")
    } else {
        t!("Next step", context: "onboarding button")
    };
    rsx! {
        BaseDialog {
            onclose: move |()| {
                if dismisses_on_close() {
                    app.configs.mark_project_onboarded(&project_id);
                    app.configs.set(|configs| configs.set_walkthrough_step(None));
                }
                app.configs.set(|configs| configs.set_onboarding_checklist_open(false));
            },
            close_ref: close_ref.clone(),
            class: "w-[420px]",
            backdrop_position_class: "{BESIDE_RAIL_CLASS} right-0 top-10 bottom-9",
            test_id: "onboarding-checklist",
            trap_focus: true,
            raw_body: true,
            div { class: "px-5 pt-5 pb-4",
                div { class: "flex justify-center mb-4",
                    OverseerMascot {
                        scale: 5,
                        intro: OverseerSequence::WaveOnce,
                        sequence: OverseerSequence::BlinkLoop,
                    }
                }
                div { class: "text-center mb-5",
                    h2 { class: "text-base font-medium text-fg", {t!("Welcome to Kangentic")} }
                    p { class: "text-sm text-fg-muted mt-1",
                        {t!("Five steps to your first agent run. Take them in any order.")}
                    }
                }
                ul { class: "space-y-1",
                    for (index , step) in WALKTHROUGH_STEPS.into_iter().enumerate() {
                        li { key: "{step.key}",
                            button {
                                r#type: "button",
                                onclick: move |_| start.call(step.key),
                                class: "w-full flex items-start gap-3 px-2 py-2 rounded-lg text-left hover:bg-surface-hover cursor-pointer transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent",
                                "data-testid": "onboarding-step-{step.key}",
                                "data-done": "{progress.is_done(step.key)}",
                                span {
                                    class: if progress.is_done(step.key) { "flex-shrink-0 w-5 h-5 rounded-full flex items-center justify-center mt-0.5 bg-accent/15 text-accent" } else { "flex-shrink-0 w-5 h-5 rounded-full flex items-center justify-center mt-0.5 bg-surface-hover text-fg-faint" },
                                    "aria-hidden": "true",
                                    if progress.is_done(step.key) {
                                        Icon { icon: CHECK, size: 12.0 }
                                    } else {
                                        span { class: "text-[11px] font-medium", "{index + 1}" }
                                    }
                                }
                                span { class: "flex-1 min-w-0",
                                    span {
                                        class: if progress.is_done(step.key) { "block text-sm font-medium text-fg-muted" } else { "block text-sm font-medium text-fg" },
                                        {step.shown_label(lane.as_deref())}
                                    }
                                    span { class: "block text-sm text-fg-muted mt-0.5 leading-relaxed",
                                        {step.description.show()}
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "flex items-center justify-between gap-3 mt-5 pt-4 border-t border-edge/50",
                    span {
                        class: "text-xs text-fg-faint",
                        "data-testid": "onboarding-progress",
                        {
                            t!(
                                "{doneCount} of {stepCount} done", doneCount = done_count, stepCount =
                                ONBOARDING_STEP_COUNT
                            )
                        }
                    }
                    div { class: "flex items-center gap-2",
                        if !is_complete {
                            button {
                                r#type: "button",
                                onclick: {
                                    let close_ref = close_ref.clone();
                                    move |_| close_ref.close()
                                },
                                class: "px-3 py-1.5 text-sm font-medium rounded text-fg-muted hover:text-fg hover:bg-surface-hover cursor-pointer transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                                "data-testid": "onboarding-skip",
                                {t!("Skip for now")}
                            }
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| match resolve_next_step(|key| progress.is_done(key), None) {
                                Some(next) => start.call(next.key),
                                None => close_ref.close(),
                            },
                            class: "px-3 py-1.5 text-sm font-medium rounded bg-accent-emphasis hover:bg-accent text-accent-on cursor-pointer transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                            "data-testid": "onboarding-primary",
                            {primary_label}
                        }
                    }
                }
            }
        }
    }
}
