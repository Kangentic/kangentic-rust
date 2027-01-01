use dioxus::prelude::*;
use kangentic_i18n::{RelativeStyle, t};
use kangentic_shared_content::artifacts::viewer_protocol::ViewerViewKey;
use kangentic_shared_types::{
    ArtifactNoteSender, LocalArtifact, Number, OrUnknown, ViewerVersionRef,
};
use kangentic_ui_common::page::{self, SizeWatch, WebEvent, use_element_ref};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_UP};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::local_artifacts::artifact_still_key;
use kangentic_ui_stores_board::screen::use_effect_on;
use url::{Position, Url};
use wasm_bindgen::JsCast;
use web_sys::{
    HtmlButtonElement, HtmlTextAreaElement, KeyboardEvent as WebKey, PointerEvent as WebPointer,
};

use super::timeline_model::{
    TimelineStop, dot_shows, first_shown_card, stop_at, stops_to_draw, tick_at, timeline_layout,
};
use super::use_artifact_timeline::ArtifactTimelineState;
use crate::app::use_artifacts_app;
use crate::artifacts::view::artifact_picture_menu::ArtifactPictureMenu;
use crate::artifacts::view::floating_pill_classes::FLOAT_SURFACE_CLASS;
use crate::artifacts::view::overview::artifact_card::ArtifactSourceIcon;
use crate::artifacts::view::overview::overview_canvas::point;
use crate::artifacts::view::overview::use_artifact_stills::{
    ArtifactStillRequest, use_artifact_stills,
};
use crate::artifacts::view::use_artifact_picture_menu::{
    ArtifactPictureTarget, use_artifact_picture_menu,
};
use crate::page_state::is_key_taken;

const PROMPT_ROW_PX: f64 = 19.0;
const PROMPT_PADDING_PX: f64 = 12.0;
const PROMPT_CLOSED_PX: f64 = 30.0;
const MAX_PROMPT_ROWS: f64 = 10.0;
const MIN_PROMPT_ROWS: f64 = 3.0;
/// What the open prompt leaves of the view for everything else.
const AROUND_PROMPT_PX: f64 = 260.0;
/// The part of that which the cards take.
const PICTURES_PX: f64 = 107.0;

fn view_key(name: &str) -> Option<ViewerViewKey> {
    Some(match name {
        "ArrowLeft" => ViewerViewKey::Left,
        "ArrowRight" => ViewerViewKey::Right,
        "Enter" => ViewerViewKey::Enter,
        "Escape" => ViewerViewKey::Escape,
        _ => return None,
    })
}

/// A press leaves the focus where it is, unless a text field has it, which would keep the arrow keys.
fn take_keys(event: &MouseEvent) {
    event.prevent_default();
    let field = page::focused().and_then(|focused| focused.dyn_into::<HtmlTextAreaElement>().ok());
    if let Some(field) = field {
        // Cannot fail for an element in the page.
        let _ = field.blur();
    }
}

/// Where the Original is from.
fn origin_name(artifact: &LocalArtifact) -> String {
    let original = artifact.original.as_ref();
    let url = original
        .and_then(|original| original.url.as_ref())
        .filter(|url| !url.is_empty());
    if let Some(url) = url {
        return Url::parse(url).map_or_else(
            |_| url.clone(),
            |url| url[Position::BeforeHost..Position::AfterPort].to_owned(),
        );
    }
    original
        .and_then(|original| original.file.clone())
        .unwrap_or_else(|| artifact.name.clone())
}

fn stop_name(version: &ViewerVersionRef) -> String {
    match version {
        ViewerVersionRef::Original(_) => t!("Original"),
        ViewerVersionRef::Number(version) => format!("v{version}"),
    }
}

/// A version as an attribute holds it.
fn version_text(version: &ViewerVersionRef) -> String {
    match version {
        ViewerVersionRef::Original(_) => "original".to_owned(),
        ViewerVersionRef::Number(version) => version.to_string(),
    }
}

/// A slider over the versions of an artifact, with their pictures and what was asked for each.
#[component]
pub fn ArtifactTimeline(
    project_id: String,
    artifact: LocalArtifact,
    timeline: ArtifactTimelineState,
    /// The arrow keys are for this one.
    owns_keys: bool,
    /// The view is too low for the pictures.
    short: bool,
) -> Element {
    let app = use_artifacts_app();
    let row = use_element_ref();
    let mut size = use_signal(|| (0.0, 0.0));
    let (width, view_height) = size();
    let (stops, index) = (timeline.stops.clone(), timeline.index);
    let picture_menu = use_artifact_picture_menu(&project_id, &artifact.task_id);
    use_effect_on((), {
        let row = row.clone();
        move |()| {
            let row = row.get()?;
            let view = row.closest("[data-artifact-detail]").ok().flatten()?;
            let (measured_row, measured_view) = (row.clone(), view.clone());
            let mut measure = move || {
                let now = (
                    f64::from(measured_row.client_width()),
                    f64::from(measured_view.client_height()),
                );
                if *size.peek() != now {
                    size.set(now);
                }
            };
            measure();
            let watch = SizeWatch::new(measure)?;
            watch.watch(&row);
            watch.watch(&view);
            Some(watch)
        }
    });
    page::use_document_capture(owns_keys, "keydown", {
        let (app, timeline) = (app.clone(), timeline.clone());
        move |event| {
            let Some(pressed) = event.dyn_ref::<WebKey>() else {
                return;
            };
            let has_modifier = pressed.ctrl_key()
                || pressed.meta_key()
                || pressed.alt_key()
                || pressed.shift_key();
            let Some(key) = view_key(&pressed.key()).filter(|_| !has_modifier) else {
                return;
            };
            if is_key_taken(&*app.elsewhere, &event) {
                return;
            }
            let on_button = event
                .target()
                .is_some_and(|target| target.is_instance_of::<HtmlButtonElement>());
            if key == ViewerViewKey::Enter && on_button {
                return;
            }
            event.prevent_default();
            event.stop_immediate_propagation();
            if !pressed.repeat() || matches!(key, ViewerViewKey::Left | ViewerViewKey::Right) {
                timeline.on_key(key);
            }
        }
    });

    let count = stops.len();
    let layout = timeline_layout(count, width);
    let first = first_shown_card(&layout, count, index);
    let place = |stop: usize| tick_at(&layout, count, width, stop);
    let last_index = count.saturating_sub(1);
    let requests = use_memo_with(
        (stops.clone(), index, width, artifact.clone()),
        |(stops, index, width, artifact)| {
            let layout = timeline_layout(stops.len(), *width);
            let wanted = stops_to_draw(&layout, stops, *index).iter();
            let wanted = wanted.map(|stop| ArtifactStillRequest {
                artifact: artifact.clone(),
                version: Some(stop.version.clone()),
            });
            (*width > 0.0).then(|| Shared::new(wanted.collect::<Vec<_>>()))
        },
    );
    use_artifact_stills(&project_id, requests);

    let step_to_pointer = {
        let timeline = timeline.clone();
        let row = row.clone();
        move |pointer: &WebPointer| {
            if let Some(row) = row.get() {
                let x = point(pointer).0 - row.get_bounding_client_rect().left();
                timeline.step_to(stop_at(&layout, count, width, x));
            }
        }
    };
    let pressed = {
        let (row, step) = (row.clone(), step_to_pointer.clone());
        move |event: Event<PointerData>| {
            let pointer = event
                .web()
                .and_then(|event| event.dyn_into::<WebPointer>().ok());
            let Some(pointer) = pointer.filter(|pointer| pointer.button() == 0) else {
                return;
            };
            if let Some(row) = row.get() {
                // Fails only for a pointer that is gone.
                let _ = row.set_pointer_capture(pointer.pointer_id());
            }
            step(&pointer);
        }
    };
    let moved = {
        let row = row.clone();
        move |event: Event<PointerData>| {
            let pointer = event
                .web()
                .and_then(|event| event.dyn_into::<WebPointer>().ok());
            let held = pointer.filter(|pointer| {
                row.get()
                    .is_some_and(|row| row.has_pointer_capture(pointer.pointer_id()))
            });
            if let Some(pointer) = held {
                step_to_pointer(&pointer);
            }
        }
    };

    let current = stops.get(index).cloned();
    let around_prompt = if short {
        AROUND_PROMPT_PX - PICTURES_PX
    } else {
        AROUND_PROMPT_PX
    };
    let prompt_rows = ((view_height - around_prompt) / PROMPT_ROW_PX)
        .floor()
        .clamp(MIN_PROMPT_ROWS, MAX_PROMPT_ROWS);
    let prompt_open = timeline.prompt_open;
    let prompt_height = if prompt_open {
        prompt_rows * PROMPT_ROW_PX + PROMPT_PADDING_PX
    } else {
        PROMPT_CLOSED_PX
    };
    let clock = app.elsewhere.local_time();
    let source_url = artifact
        .original
        .as_ref()
        .and_then(|original| original.url.clone());
    // A dot is as wide as the room between two of them, so a pointer is always on one.
    let dot_width = if count > 1 { place(1) - place(0) } else { 24.0 };
    let shift = 0.0 - f64::from(u32::try_from(first).unwrap_or(u32::MAX)) * layout.pitch;
    let toggles = timeline.clone();
    let shown_name = current.as_ref().map(|stop| stop_name(&stop.version));
    rsx! {
        div {
            class: "pointer-events-auto w-full min-w-0 max-w-[632px] justify-self-center rounded-[14px] border border-transparent {FLOAT_SURFACE_CLASS} px-[15px] pb-3.5 pt-2.5",
            // `KEEPS_PANE_FOCUS_ATTRIBUTE`
            "data-keeps-pane-focus": "",
            "data-testid": "artifact-timeline",
            div {
                onmounted: move |event| row.keep(&event),
                class: "group/slider relative h-6 cursor-pointer touch-none select-none outline-none",
                role: "slider",
                tabindex: "0",
                "aria-label": t!("Version"),
                "aria-valuemin": "0",
                "aria-valuemax": "{last_index}",
                "aria-valuenow": "{index}",
                "aria-valuetext": shown_name,
                onmousedown: move |event| take_keys(&event),
                onpointerdown: pressed,
                onpointermove: moved,
                "data-no-dismiss": "true",
                "data-testid": "artifact-timeline-slider",
                span {
                    class: "absolute top-2.5 h-1 rounded-full bg-surface-hover",
                    style: "left:{place(0)}px;width:{place(last_index) - place(0)}px",
                }
                if width > 0.0 {
                    span {
                        class: "absolute top-2.5 h-1 rounded-full bg-accent-emphasis transition-[width] duration-[120ms] motion-reduce:transition-none [.no-motion_&]:transition-none",
                        style: "left:{place(0)}px;width:{place(index) - place(0)}px",
                    }
                }
                for (stop_index , stop) in stops.iter().enumerate().filter(|(stop_index, _)| dot_shows(count, *stop_index)) {
                    span {
                        key: "{version_text(&stop.version)}",
                        class: "group/dot absolute top-0 flex h-6 -translate-x-1/2 items-center justify-center",
                        style: "left:{place(stop_index)}px;width:{dot_width}px",
                        span { class: "h-2 w-2 rounded-full bg-fg-faint group-hover/dot:bg-fg" }
                    }
                }
                if width > 0.0 {
                    span {
                        class: "pointer-events-none absolute top-1 -ml-2 h-4 w-4 rounded-full border-4 border-accent-emphasis bg-white ring-2 ring-surface-raised transition-[left] duration-[120ms] motion-reduce:transition-none [.no-motion_&]:transition-none group-focus-visible/slider:ring-[3px] group-focus-visible/slider:ring-accent",
                        style: "left:{place(index)}px",
                        "data-testid": "artifact-timeline-knob",
                    }
                }
            }
            if !short {
                div { class: "-mx-1 mt-2 overflow-hidden p-1",
                    div {
                        class: "flex gap-2 transition-transform duration-[120ms] motion-reduce:transition-none [.no-motion_&]:transition-none",
                        style: "transform:translateX({shift}px)",
                        if width > 0.0 {
                            for (stop_index , stop) in stops.iter().enumerate() {
                                StopCard {
                                    key: "{version_text(&stop.version)}",
                                    version: stop.version.clone(),
                                    age: clock.format_time_ago_as(stop.saved_at.as_str(), RelativeStyle::Narrow),
                                    still_key: artifact_still_key(&project_id, &artifact, Some(&stop.version)),
                                    source_url: source_url.clone(),
                                    width: layout.card_width,
                                    selected: stop_index == index,
                                    in_view: stop_index >= first && stop_index < first + layout.shown_cards,
                                    onpick: {
                                        let timeline = timeline.clone();
                                        move |()| timeline.step_to(stop_index)
                                    },
                                    onmenu: {
                                        let (menu, artifact, version) = (picture_menu.clone(), artifact.clone(), stop.version.clone());
                                        move |(x, y): (f64, f64)| {
                                            let label = t!(
                                                "{artifactName} {stopLabel}",
                                                artifactName = artifact.name.clone(),
                                                stopLabel = stop_name(&version)
                                            );
                                            menu.open(x, y, ArtifactPictureTarget {
                                                artifact_id: artifact.id.clone(),
                                                version: version.clone(),
                                                board: Number::ZERO,
                                                crop: None,
                                                label,
                                            });
                                        }
                                    },
                                }
                            }
                        }
                    }
                }
            }
            div {
                class: "mt-1.5 overflow-hidden rounded-md border border-edge bg-surface/50",
                "data-testid": "artifact-timeline-prompt",
                button {
                    r#type: "button",
                    onmousedown: move |event| take_keys(&event),
                    onclick: move |_| toggles.set_prompt_open(!prompt_open),
                    "aria-expanded": prompt_open.to_string(),
                    class: "flex h-[26px] w-full select-none items-center justify-between border-b border-edge px-2.5 text-[11px] text-fg-muted transition-colors hover:text-fg",
                    "data-testid": "artifact-timeline-prompt-toggle",
                    {t!("Prompt")}
                    Icon { icon: if prompt_open { CHEVRON_DOWN } else { CHEVRON_UP }, size: 13.0 }
                }
                div {
                    class: "overflow-hidden transition-[height] duration-200 ease-out motion-reduce:transition-none [.no-motion_&]:transition-none",
                    style: "height:{prompt_height}px",
                    "data-testid": "artifact-timeline-prompt-body",
                    StopPrompt { stop: current, origin: origin_name(&artifact), open: prompt_open }
                }
            }
            if let Some(menu) = picture_menu.menu() {
                ArtifactPictureMenu {
                    menu,
                    oncopy: {
                        let menu = picture_menu.clone();
                        move |()| menu.copy()
                    },
                    onclose: move |()| picture_menu.close(),
                }
            }
        }
    }
}

/// A version's picture on the Timeline.
#[component]
fn StopCard(
    version: ViewerVersionRef,
    age: String,
    /// Where its picture is in the store. Each card reads its own, so a new one draws that card alone.
    still_key: String,
    source_url: Option<String>,
    width: f64,
    selected: bool,
    in_view: bool,
    onpick: EventHandler<()>,
    /// Right-clicked, at this point.
    onmenu: EventHandler<(f64, f64)>,
) -> Element {
    let app = use_artifacts_app();
    let still = use_store(app.local_artifacts.store(), move |state| {
        let url = state.stills.get(&still_key)?.data_url.clone();
        url.filter(|url| !url.is_empty())
    });
    let has_still = still.is_some();
    rsx! {
        button {
            r#type: "button",
            onmousedown: move |event| take_keys(&event),
            onclick: move |_| onpick.call(()),
            oncontextmenu: move |event| {
                if has_still {
                    event.prevent_default();
                    let point = event.client_coordinates();
                    onmenu.call((point.x, point.y));
                }
            },
            "aria-pressed": selected.to_string(),
            tabindex: if in_view { "0" } else { "-1" },
            class: if selected { "flex min-w-0 flex-shrink-0 flex-col overflow-hidden rounded-lg border border-edge bg-surface-raised text-left transition-colors hover:border-accent/50 outline outline-2 outline-offset-1 outline-accent" } else { "flex min-w-0 flex-shrink-0 flex-col overflow-hidden rounded-lg border border-edge bg-surface-raised text-left transition-colors hover:border-accent/50" },
            style: "width:{width}px",
            "data-testid": "artifact-timeline-card",
            "data-version": version_text(&version),
            span { class: "relative flex h-[65px] w-full flex-shrink-0 items-center justify-center overflow-hidden border-b border-edge bg-surface text-fg-faint",
                if let Some(still) = still {
                    img { src: still, alt: "", draggable: "false", class: "absolute inset-0 h-full w-full object-cover object-top" }
                } else {
                    ArtifactSourceIcon { url: source_url, size: 20.0 }
                }
            }
            span { class: "flex h-6 w-full min-w-0 items-center justify-between gap-1 px-2",
                span { class: "truncate text-xs font-medium text-fg", {stop_name(&version)} }
                span { class: "flex-shrink-0 text-[11px] text-fg-faint", {age} }
            }
        }
    }
}

/// What was asked for this version: one line of it while it is closed, and all of it while it is open.
#[component]
fn StopPrompt(stop: Option<TimelineStop>, origin: String, open: bool) -> Element {
    let is_original = matches!(
        stop.as_ref().map(|stop| &stop.version),
        Some(ViewerVersionRef::Original(_))
    );
    let no_prompt = if is_original {
        t!("Added from {origin}", origin = origin)
    } else {
        t!("No prompt")
    };
    let version = stop
        .as_ref()
        .map(|stop| version_text(&stop.version))
        .unwrap_or_default();
    let (prompt, senders) = stop
        .map(|stop| (stop.prompt, stop.prompt_from))
        .unwrap_or_default();
    let relayed = |note: usize| {
        senders.get(note).and_then(OrUnknown::known) == Some(ArtifactNoteSender::TaskAgent)
    };
    let tone = if prompt.is_empty() {
        "text-fg-muted"
    } else {
        "text-fg"
    };
    if !open {
        return rsx! {
            p {
                class: "h-[30px] select-text truncate px-2.5 pb-[7px] pt-1.5 text-[13px] leading-[17px] {tone}",
                "data-testid": "artifact-timeline-prompt-text",
                if prompt.is_empty() {
                    {no_prompt}
                } else {
                    {prompt.join(" ")}
                }
            }
        };
    }
    rsx! {
        div { class: "h-full py-2 pb-1 pr-1",
            // A list of one, so another version starts at its first line.
            for version in [version] {
                div {
                    key: "{version}",
                    class: "h-full select-text overflow-y-auto pl-2.5 pr-1.5 text-[13px] leading-[19px] [overflow-wrap:anywhere] {tone}",
                    "data-testid": "artifact-timeline-prompt-text",
                    match prompt.as_slice() {
                        [] => rsx! {
                            {no_prompt.clone()}
                        },
                        [only] => rsx! {
                            p { class: "whitespace-pre-wrap", {only.clone()} }
                            if relayed(0) {
                                RelayedLine {}
                            }
                        },
                        notes => rsx! {
                            ol { class: "flex flex-col gap-1.5",
                                for (index , note) in notes.iter().enumerate() {
                                    li { key: "{index}", class: "flex gap-2.5",
                                        span { class: "w-2.5 flex-shrink-0 text-right tabular-nums text-fg-muted", "{index + 1}" }
                                        span { class: "min-w-0 flex-1",
                                            span { class: "block whitespace-pre-wrap", {note.clone()} }
                                            if relayed(index) {
                                                RelayedLine {}
                                            }
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
            }
        }
    }
}

#[component]
fn RelayedLine() -> Element {
    rsx! {
        span { class: "block text-xs text-fg-muted", "data-testid": "artifact-timeline-prompt-relayed",
            {t!("Sent by the task's agent")}
        }
    }
}
