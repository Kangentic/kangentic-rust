use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, X};
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::wasm_bindgen;

use super::frame_loop::FrameLoop;
use super::use_walkthrough_activation::use_walkthrough_activation;
use super::walkthrough_place::{
    CALLOUT_WIDTH, Rect, place_callout, place_unanchored_callout, union_rects,
};
use super::walkthrough_steps::{
    ONBOARDING_STEP_COUNT, WALKTHROUGH_STEPS, resolve_next_step, step_of,
};
use crate::app::use_artifacts_app;

#[wasm_bindgen]
extern "C" {
    /// `Element.getAnimations`, which `web-sys` offers only behind a build flag.
    type Animated;
    #[wasm_bindgen(method, js_name = getAnimations)]
    fn animations(this: &Animated) -> Vec<Playing>;

    type Playing;
    #[wasm_bindgen(method, getter, js_name = playState)]
    fn play_state(this: &Playing) -> String;
}

/// Between what the hint points at and the dimmed page around it.
const STAGE_PADDING: f64 = 10.0;
const SCRIM_CLASS: &str = "fixed bg-surface/40 backdrop-blur-xs pointer-events-none";
/// What a step opens, but not the dimmed page of this layer.
const OPEN_DIALOGS: &str = "[data-dismissable-layer]:not([data-testid=\"walkthrough-layer\"]) > *";
const SETTINGS_PANEL: &str = "[data-testid=\"settings-panel\"]";

fn found(selector: &str) -> Vec<web_sys::Element> {
    let list = page::document().and_then(|document| document.query_selector_all(selector).ok());
    let nodes = list
        .into_iter()
        .flat_map(|list| (0..list.length()).filter_map(move |at| list.get(at)));
    nodes.filter_map(|node| node.dyn_into().ok()).collect()
}

/// The boxes of these elements, without those that take no room.
fn boxes(elements: impl IntoIterator<Item = web_sys::Element>) -> Vec<Rect> {
    let boxes = elements.into_iter().map(|element| {
        let place = element.get_bounding_client_rect();
        Rect {
            left: place.left(),
            top: place.top(),
            width: place.width(),
            height: place.height(),
        }
    });
    boxes
        .filter(|place| place.width > 0.0 && place.height > 0.0)
        .collect()
}

/// The boxes of the open dialogs, without one that still moves in or out.
fn open_dialog_rects() -> Vec<Rect> {
    let is_settled = |element: &web_sys::Element| {
        let animations = element.unchecked_ref::<Animated>().animations();
        animations
            .iter()
            .all(|animation| animation.play_state() != "running")
    };
    let shown = [OPEN_DIALOGS, SETTINGS_PANEL].into_iter().flat_map(found);
    boxes(shown.filter(is_settled))
}

/// Where a selector's elements are.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Target {
    rect: Option<Rect>,
    /// They were in the page once.
    ever_found: bool,
    /// The page was asked at least once.
    measured: bool,
}

/// Measures the elements before every frame, because they scroll and move.
fn use_target_rect(selector: Option<String>) -> Target {
    let mut measured = use_signal(|| None::<(String, Target)>);
    use_effect_on(selector.clone(), move |selector| {
        let selector = selector.clone()?;
        let mut last = Target::default();
        FrameLoop::new(move || {
            let rect = union_rects(&boxes(found(&selector)));
            if !last.measured || last.rect != rect {
                last = Target {
                    rect,
                    ever_found: last.ever_found || rect.is_some(),
                    measured: true,
                };
                measured.set(Some((selector.clone(), last)));
            }
        })
    });
    let Some(selector) = selector else {
        return Target {
            measured: true,
            ..Target::default()
        };
    };
    let of_it = measured().filter(|(of, _)| *of == selector);
    of_it.map(|(_, target)| target).unwrap_or_default()
}

/// The open dialogs, once they are at the same place for two frames.
fn use_dialog_rects(active: bool) -> Vec<Rect> {
    // What an earlier time found says nothing about this one.
    let mut seen = use_hook(|| CopyValue::new((active, 0_u32)));
    if seen().0 != active {
        let turn = seen().1 + u32::from(active);
        seen.set((active, turn));
    }
    let turn = seen().1;
    let mut measured = use_signal(|| (0_u32, Vec::<Rect>::new()));
    use_effect_on(active, move |active| {
        if !*active {
            return None;
        }
        let mut committed = Vec::new();
        let mut previous = None::<Vec<Rect>>;
        FrameLoop::new(move || {
            let next = open_dialog_rects();
            if previous.as_ref() == Some(&next) && committed != next {
                committed.clone_from(&next);
                measured.set((turn, next.clone()));
            }
            previous = Some(next);
        })
    });
    let (of, rects) = measured();
    if active && of == turn {
        rects
    } else {
        Vec::new()
    }
}

/// Pixels as React writes them in a style.
fn px(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        format!("{value}px")
    }
}

/// The hint of the step that was started, on the screen the step is about.
#[component]
pub fn WalkthroughLayer() -> Element {
    let app = use_artifacts_app();
    let (walkthrough_step, is_checklist_open, is_settings_open) =
        use_store(app.configs.store(), |configs| {
            (
                configs.walkthrough_step,
                configs.onboarding_checklist_open,
                configs.settings_open,
            )
        });
    let (is_board_manager_open, swimlanes) = use_store(&app.board, |board| {
        (board.board_manager_open, board.swimlanes.clone())
    });
    let project_id = use_store(app.projects.store(), |projects| {
        projects
            .current_project
            .as_ref()
            .map(|project| project.id.clone())
    });
    let activation = use_walkthrough_activation();
    let progress = app.elsewhere.use_onboarding_progress();
    let leave = use_callback({
        let configs = app.configs.clone();
        move |()| {
            configs.set(|configs| configs.set_walkthrough_step(None));
        }
    });

    let step = walkthrough_step.and_then(step_of);
    let lane = app.elsewhere.auto_spawn_lane(&swimlanes);
    let selector = step.and_then(|step| step.target_selector(&swimlanes, lane.as_deref()));
    let target = use_target_rect(selector);
    let dialogs = use_dialog_rects(step.is_some());

    // A dialog takes Escape itself.
    let hears_escape = step.is_some_and(|step| !step.opens_dialog) && target.rect.is_some();
    page::use_document_bubble(hears_escape, "keydown", move |event| {
        if page::is_key(&event, "Escape") {
            leave.call(());
        }
    });
    // What it pointed at is gone.
    use_effect_on((step, target), move |(step, target)| {
        if step.is_some() && target.ever_found && target.rect.is_none() {
            leave.call(());
        }
    });
    let mut is_dragging = use_signal(|| false);
    use_effect_on(step, move |step| {
        step.and_then(|_| {
            FrameLoop::new(move || {
                let is_now = !found(".drag-overlay").is_empty();
                if *is_dragging.peek() != is_now {
                    is_dragging.set(is_now);
                }
            })
        })
    });
    let mut previous_project = use_hook(|| CopyValue::new(project_id.clone()));
    use_effect_on(project_id.clone(), move |project_id| {
        if *previous_project.peek() != *project_id {
            previous_project.set(project_id.clone());
            leave.call(());
        }
    });

    let Some(step) = step else {
        return VNode::empty();
    };
    let is_done = progress.is_done(step.key);
    let is_panel_open = is_settings_open || is_board_manager_open;
    if is_checklist_open
        || is_dragging()
        || (is_done && !is_panel_open)
        || !target.measured
        || (step.opens_dialog && dialogs.is_empty())
    {
        return VNode::empty();
    }

    let next = resolve_next_step(
        |key| key == step.key || progress.is_done(key),
        Some(step.key),
    );
    let cutout = target
        .rect
        .filter(|_| !is_done)
        .map(|rect| rect.padded(STAGE_PADDING));
    let view = page::window_size();
    let place = match cutout {
        Some(cutout) if dialogs.is_empty() => place_callout(cutout, &dialogs, view),
        _ => place_unanchored_callout(&dialogs, view),
    };
    let number = WALKTHROUGH_STEPS
        .iter()
        .position(|each| each.key == step.key)
        .map_or(0, |at| at + 1);
    let title = step.callout_title(lane.as_deref());
    let callout = rsx! {
        div {
            class: "fixed rounded-lg bg-surface-raised ring-1 ring-edge shadow-lg p-3 pointer-events-auto",
            style: "left:{px(place.left)};top:{px(place.top)};width:{px(CALLOUT_WIDTH)}",
            role: "dialog",
            "aria-label": "{title}",
            "data-testid": "walkthrough-callout",
            div { class: "flex items-start gap-2",
                div { class: "flex-1 min-w-0",
                    p { class: "flex items-center gap-1.5 text-sm font-medium text-fg",
                        if is_done {
                            Icon { icon: CHECK, size: 14.0, class: "flex-shrink-0 text-accent" }
                        }
                        "{title}"
                    }
                    p { class: "text-sm text-fg-muted mt-1 leading-relaxed",
                        {step.callout_body(lane.as_deref())}
                    }
                }
                button {
                    r#type: "button",
                    onclick: move |_| leave.call(()),
                    class: "flex-shrink-0 p-1 rounded text-fg-faint hover:text-fg hover:bg-surface-hover cursor-pointer transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                    "aria-label": t!("Stop showing me this step"),
                    "data-testid": "walkthrough-skip",
                    Icon { icon: X, size: 14.0 }
                }
            }
            div { class: "flex items-center justify-between gap-2 mt-3 pt-2.5 border-t border-edge/50",
                span { class: "text-xs text-fg-faint",
                    {
                        t!(
                            "Step {stepNumber} of {stepCount}", stepNumber = number, stepCount =
                            ONBOARDING_STEP_COUNT
                        )
                    }
                }
                button {
                    r#type: "button",
                    onclick: move |_| {
                        if let Some(project_id) = &project_id {
                            app.configs
                                .set(|configs| {
                                    configs.mark_onboarding_step_completed(project_id, step.key);
                                });
                        }
                        if let Some(next) = next {
                            activation.start_step(next);
                        } else {
                            activation.close_step_surfaces();
                            leave.call(());
                        }
                    },
                    class: "px-3 py-1 text-xs font-medium rounded bg-accent-emphasis hover:bg-accent text-accent-on cursor-pointer transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                    "data-testid": "walkthrough-next-step",
                    if next.is_some() {
                        {t!("Next step", context: "onboarding button")}
                    } else {
                        {t!("Finish", context: "onboarding button")}
                    }
                }
            }
        }
    };
    let Some(cutout) = cutout else {
        return rsx! {
            div { class: "fixed inset-0 z-[70] pointer-events-none", {callout} }
        };
    };
    let (left, top) = (px(cutout.left), px(cutout.top));
    let (width, height) = (px(cutout.width), px(cutout.height));
    let above = px(cutout.top.max(0.0));
    let before = px(cutout.left.max(0.0));
    rsx! {
        div {
            class: "fixed inset-0 z-[46] pointer-events-none",
            "data-testid": "walkthrough-layer",
            "data-dismissable-layer": "true",
            div { class: SCRIM_CLASS, style: "left:0;top:0;width:100vw;height:{above}" }
            div { class: SCRIM_CLASS, style: "left:0;top:{px(cutout.bottom())};width:100vw;bottom:0" }
            div { class: SCRIM_CLASS, style: "left:0;top:{top};width:{before};height:{height}" }
            div { class: SCRIM_CLASS, style: "left:{px(cutout.right())};top:{top};right:0;height:{height}" }
        }
        div { class: "fixed inset-0 z-[70] pointer-events-none",
            div {
                class: "fixed rounded-lg outline-2 outline-accent pointer-events-none",
                style: "left:{left};top:{top};width:{width};height:{height}",
                "data-testid": "walkthrough-ring",
            }
            {callout}
        }
    }
}
