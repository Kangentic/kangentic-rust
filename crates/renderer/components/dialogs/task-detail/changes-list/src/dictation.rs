//! Push-to-talk of one window and its chip: the five files of `components/dictation`.
//!
//! The components take nothing, as in the original. The page they run in is `Page`, and the root of the window
//! gives a `DictationPage<Page>` and a `ChipPositionPage<Page>` as contexts.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{DictationModelProgress, DictationModelProgressStatus};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::overlay_phase::{OverlayVariant, use_overlay_phase};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::dictation::use_dictation::{DictationPage, DictationPlace, use_dictation};
use kangentic_ui_hooks::dictation::use_dictation_chip_position::use_dictation_chip_position;
use kangentic_ui_hooks::input::use_browser_mouse_navigation::{
    MouseNavigation, use_browser_mouse_navigation,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{DOWNLOAD, MIC, ROTATE_CCW};
use kangentic_ui_stores::dictation::{
    DictationBusyReason, DictationRefusal, DictationState, DictationStatus,
};
use kangentic_ui_utils_board::dictation::dictation_anchor::ChipSide;

use crate::styles::{pixels, styles};

const CHIP: &str = "[data-testid=\"dictation-live-chip\"]";

/// All of dictation that a window has.
#[component]
pub fn WindowDictation<Page: DictationPlace>() -> Element {
    rsx! {
        DictationHost::<Page> {}
        DictationSurface::<Page> {}
        BrowserMouseNavigation::<Page> {}
    }
}

/// Hears the key that is held to talk.
#[component]
pub fn DictationHost<Page: DictationPlace>() -> Element {
    use_dictation::<Page>();
    rsx! {}
}

#[component]
pub fn DictationSurface<Page: DictationPlace>() -> Element {
    rsx! {
        LiveDictationChip::<Page> {}
    }
}

/// Hears the back and forward buttons of the mouse.
#[component]
pub fn BrowserMouseNavigation<Page: DictationPlace>() -> Element {
    let parts = use_context::<DictationPage<Page>>();
    let core = parts.core;
    use_browser_mouse_navigation(
        || MouseNavigation {
            config: parts.shortcuts.config,
            rebind: parts.shortcuts.rebind,
            panes: parts.panes,
            pages: parts.pages,
            page: parts.shortcuts.page,
        },
        || Box::new(move |run| core.on_guest_mouse_button(run)),
    );
    rsx! {}
}

fn is_downloading(state: &DictationState) -> bool {
    let progress = state.model_progress.as_ref();
    progress.is_some_and(|progress| progress.status == DictationModelProgressStatus::Downloading)
}

/// How much of the model is here, in whole percent.
fn download_percent(progress: &DictationModelProgress) -> f64 {
    let (done, total) = (progress.downloaded_bytes.get(), progress.total_bytes.get());
    if total > 0.0 {
        js::round(done / total * 100.0).min(100.0)
    } else {
        0.0
    }
}

/// Says what dictation does, beside the place the text goes to.
#[component]
pub fn LiveDictationChip<Page: DictationPlace>() -> Element {
    let dictation = use_context::<DictationPage<Page>>().dictation;
    let is_shown = use_store(&dictation, |state| {
        (state.status != DictationStatus::Idle || is_downloading(state)) && !state.concealed
    });
    rsx! {
        if is_shown {
            LiveDictationChipContent::<Page> {}
        }
    }
}

/// What the chip reads of the state.
#[derive(Clone, PartialEq)]
struct Shown {
    status: DictationStatus,
    /// Recorded text has nowhere to go.
    has_no_target: bool,
    will_submit: bool,
    refusal: Option<DictationRefusal>,
    busy_reason: Option<DictationBusyReason>,
    error: Option<String>,
    /// How much of a model is here, while one is on its way.
    download: Option<f64>,
}

impl Shown {
    fn read(state: &DictationState) -> Self {
        let has_text_to_come = matches!(
            state.status,
            DictationStatus::Recording | DictationStatus::Finalizing
        );
        let progress = state
            .model_progress
            .as_ref()
            .filter(|_| is_downloading(state));
        Self {
            status: state.status,
            has_no_target: state.target_kind.is_none() && has_text_to_come,
            will_submit: state.will_submit,
            refusal: state.refusal,
            busy_reason: state.busy_reason,
            error: state.error.clone().filter(|error| !error.is_empty()),
            download: progress.map(|progress| download_percent(progress)),
        }
    }
}

/// What the chip says, and after it what letting go of the key does.
fn texts(state: &Shown) -> (String, Option<String>) {
    let is_recording = state.status == DictationStatus::Recording;
    let hint = (is_recording && !state.has_no_target).then(|| {
        if state.will_submit {
            t!("Release to send")
        } else {
            t!("Release to insert")
        }
    });
    let label = if let Some(error) = &state.error {
        error.clone()
    } else if state.status == DictationStatus::Busy {
        match state.busy_reason {
            Some(DictationBusyReason::OtherWindow) => t!("Finishing in another window"),
            _ => t!("Still sending the last one"),
        }
    } else if let Some(percent) = state.download {
        t!(
            "Preparing model... {downloadPercent}%",
            downloadPercent = percent
        )
    } else if state.has_no_target {
        match state.refusal {
            Some(DictationRefusal::Password) => t!("Dictation is off in password fields"),
            None => t!("No terminal or input focused"),
        }
    } else if is_recording {
        t!("Listening")
    } else if state.will_submit {
        t!("Sending...")
    } else {
        t!("Inserting...")
    };
    (label, hint)
}

#[component]
fn LiveDictationChipContent<Page: DictationPlace>() -> Element {
    let DictationPage {
        page,
        dictation,
        actions,
        ..
    } = use_context::<DictationPage<Page>>();
    let state = use_store(&dictation, Shown::read);
    let phase = use_overlay_phase(OverlayVariant::Popover, false, || {});
    let own = use_element_ref();
    // The window has one chip, and its page knows it as an element of its own kind once it is drawn.
    let mut is_drawn = use_signal(|| false);
    let chip = is_drawn().then(|| page.query(CHIP)).flatten();
    let placement = use_dictation_chip_position::<Page>(chip);

    let is_downloading = state.download.is_some();
    let needs_attention = state.has_no_target || state.status == DictationStatus::Busy;
    let (label, hint) = texts(&state);
    let place = styles([
        ("position", placement.map(|_| "fixed".to_owned())),
        ("left", placement.map(|place| pixels(place.left))),
        ("top", placement.map(|place| pixels(place.top))),
        ("max-width", placement.map(|_| "92vw".to_owned())),
    ]);
    let content_class = phase.content_class();
    rsx! {
        div {
            class: if placement.is_some() { "fixed z-[2147483647]" } else { "fixed bottom-8 left-8 z-[2147483647]" },
            "data-testid": "dictation-live-chip",
            "data-placement": match placement.map(|place| place.placement) {
                Some(ChipSide::Below) => "below",
                Some(ChipSide::Above) => "above",
                None => "fallback",
            },
            onmounted: move |_| is_drawn.set(true),
            ..place,
            div {
                class: "flex min-w-[min(17rem,80vw)] items-center gap-2 rounded-full border border-edge bg-surface px-3 py-1.5 shadow-lg {content_class}",
                onmounted: {
                    let own = own.clone();
                    move |event: MountedEvent| own.keep(&event)
                },
                onanimationend: move |event| phase.animation_ended(&event, &own),
                span { class: "relative flex items-center justify-center",
                    if is_downloading {
                        Icon { icon: DOWNLOAD, size: 14.0, class: "text-accent" }
                    } else {
                        Icon {
                            icon: MIC,
                            size: 14.0,
                            class: if state.status == DictationStatus::Error { "text-danger" } else { "text-fg-muted" },
                        }
                    }
                    if state.status == DictationStatus::Recording {
                        span {
                            class: if needs_attention { "absolute -right-1 -top-1 h-2 w-2 rounded-full animate-pulse bg-attention" } else { "absolute -right-1 -top-1 h-2 w-2 rounded-full animate-pulse bg-active" },
                            "data-testid": "dictation-recording-dot",
                            "data-tone": if needs_attention { "attention" } else { "active" },
                        }
                    }
                }
                span { class: "max-w-[280px] truncate text-xs text-fg-secondary", {label} }
                if let Some(hint) = hint {
                    span { class: "truncate text-xs text-fg-faint", {hint} }
                }
                if !is_downloading {
                    span { class: "flex-1", aria_hidden: "true" }
                    div { class: "w-px h-4 bg-edge mx-1", aria_hidden: "true" }
                    Tooltip {
                        label: t!("Clear and start over"),
                        draw: move |tip: Vec<Attribute>| {
                            let actions = actions.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    class: "inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-xs text-fg-muted hover:bg-surface-hover hover:text-fg",
                                    "data-testid": "dictation-live-clear",
                                    onclick: move |_| actions.clear(),
                                    ..tip,
                                    Icon { icon: ROTATE_CCW, size: 12.0 }
                                    " "
                                    {t!("Clear", context: "Action")}
                                }
                            }
                        },
                    }
                }
            }
        }
    }
}
