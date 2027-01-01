use dioxus::prelude::*;
use kangentic_i18n::{format_percent, language, t};
use kangentic_ui_board::browser_page::BrowserPage;
use kangentic_ui_common::backdrop_press::is_press_on_toast;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_RIGHT, ARROW_UP, CHECK, MAXIMIZE, MAXIMIZE_2};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::focus_is_in_typing_surface;

use super::artifact_card::ArtifactSourceIcon;

#[component]
fn FeatureTile(title: String, line: String, children: Element) -> Element {
    rsx! {
        li { class: "flex min-w-0 flex-col overflow-hidden rounded-lg border border-edge bg-surface",
            div {
                class: "flex h-[92px] items-center justify-center gap-2 border-b border-edge bg-surface-inset px-3",
                "aria-hidden": "true",
                {children}
            }
            div { class: "text-balance px-3 py-2",
                div { class: "text-sm font-medium text-fg", {title} }
                div { class: "text-xs text-fg-muted", {line} }
            }
        }
    }
}

/// A line of text in a drawing. `class` is its width.
#[component]
fn TextBar(class: &'static str) -> Element {
    rsx! {
        span { class: "block h-[3px] rounded-full bg-fg-faint/60 {class}" }
    }
}

#[component]
fn MiniWindow(terminal: bool) -> Element {
    rsx! {
        div { class: "flex h-[52px] w-[78px] flex-col overflow-hidden rounded border border-edge-input bg-surface",
            div { class: "flex min-h-0 flex-1 items-center justify-center",
                span { class: "h-[12px] w-[20px] rounded-sm bg-fg-tertiary" }
            }
            div { class: "flex h-[9px] flex-shrink-0 items-center gap-1 border-t border-edge-input bg-surface-raised px-1",
                span { class: "h-[4px] w-[4px] rounded-full bg-active" }
                TextBar { class: "w-[20px]" }
            }
            if terminal {
                div { class: "flex h-[22px] flex-shrink-0 flex-col gap-1 border-t border-edge-input bg-surface-raised p-1",
                    TextBar { class: "w-[34px]" }
                    TextBar { class: "w-[48px]" }
                    TextBar { class: "w-[24px]" }
                }
            }
        }
    }
}

/// What the Artifacts view is, the first time it opens.
#[component]
pub fn ArtifactsIntroCard(ondismiss: EventHandler<()>) -> Element {
    let card = use_element_ref();
    page::use_escape(true, move |event| {
        event.prevent_default();
        event.stop_immediate_propagation();
        ondismiss.call(());
    });
    page::use_document_capture(true, "mousedown", {
        let card = card.clone();
        move |event| {
            let is_inside = card.contains(page::target_node(&event).as_ref());
            if !is_inside && !is_press_on_toast(&event) {
                ondismiss.call(());
            }
        }
    });
    rsx! {
        div {
            class: "@container absolute inset-0 z-30 flex items-center justify-center bg-black/50 p-4",
            "data-testid": "artifacts-intro",
            "data-dismissable-layer": "true",
            div {
                onmounted: move |event| card.keep(&event),
                role: "dialog",
                "aria-labelledby": "artifacts-intro-title",
                class: "flex max-h-full w-full max-w-[860px] flex-col gap-3 overflow-y-auto rounded-xl border border-edge bg-surface-raised p-4 shadow-xl",
                "data-testid": "artifacts-intro-card",
                div {
                    h2 { id: "artifacts-intro-title", class: "text-base font-semibold text-fg", {t!("The Artifacts view")} }
                    p { class: "text-sm text-fg-muted", {t!("It fills the task window, so your artifacts get the whole screen.")} }
                }
                ul { class: "grid grid-cols-2 gap-2.5 @[640px]:grid-cols-3",
                    FeatureTile {
                        title: t!("Comment on anything"),
                        line: t!("Click or circle it, then type or speak."),
                        span { class: "relative flex h-[30px] w-[70px] items-center justify-center rounded border-2 border-dashed border-accent",
                            TextBar { class: "w-[40px]" }
                            span { class: "absolute -left-2 -top-2 h-4 w-4 rounded-full bg-accent-emphasis" }
                        }
                        span { class: "flex h-[26px] w-[84px] items-center gap-1.5 rounded-md border border-edge-input bg-surface-raised px-1.5",
                            span { class: "h-3 w-3 flex-shrink-0 rounded-full bg-accent-emphasis" }
                            TextBar { class: "w-[46px]" }
                        }
                    }
                    FeatureTile {
                        title: t!("Bring in anything"),
                        line: t!("Drop a file or paste a link."),
                        for platform_id in [Some("figma"), Some("claude"), None] {
                            span {
                                key: "{platform_id.unwrap_or(\"web\")}",
                                class: "flex h-[40px] w-[40px] items-center justify-center rounded-lg border border-edge-input bg-surface-raised text-fg-tertiary",
                                ArtifactSourceIcon {
                                    url: "https://example.com/".to_owned(),
                                    platform_id: platform_id.map(str::to_owned),
                                    size: 18.0,
                                }
                            }
                        }
                    }
                    FeatureTile {
                        title: t!("Talk to the agent"),
                        line: t!("Without leaving the canvas."),
                        span { class: "flex h-[32px] w-[170px] items-center justify-between rounded-full border border-edge-input bg-surface-raised pl-3 pr-1",
                            TextBar { class: "w-[96px]" }
                            span { class: "flex h-6 w-6 items-center justify-center rounded-full bg-accent-emphasis text-accent-on",
                                Icon { icon: ARROW_UP, size: 13.0 }
                            }
                        }
                    }
                    FeatureTile {
                        title: t!("Terminal one click away"),
                        line: t!("The agent's bar slides it up."),
                        MiniWindow { terminal: false }
                        Icon { icon: ARROW_RIGHT, size: 12.0, class: "text-fg-muted" }
                        MiniWindow { terminal: true }
                    }
                    FeatureTile {
                        title: t!("Zoom and pan"),
                        line: t!("Ctrl+wheel zooms. The wheel pans."),
                        span { class: "flex h-8 items-center overflow-hidden rounded-lg border border-edge bg-surface-raised text-xs text-fg-tertiary shadow",
                            span { class: "px-2 tabular-nums", {format_percent(language(), 0.8)} }
                            span { class: "h-full w-px bg-edge" }
                            span { class: "flex h-full items-center px-2.5",
                                Icon { icon: MAXIMIZE, size: 13.0 }
                            }
                            span { class: "h-full w-px bg-edge" }
                            span { class: "flex h-full items-center bg-surface-hover px-2.5 text-fg",
                                Icon { icon: MAXIMIZE_2, size: 13.0 }
                            }
                        }
                    }
                    FeatureTile {
                        title: t!("All local, every version kept"),
                        line: t!("Ask your agent to publish one."),
                        span { class: "flex w-[130px] flex-col rounded-md border border-edge-input bg-surface-raised p-1 text-xs",
                            for version in [5, 4] {
                                span {
                                    key: "{version}",
                                    class: if version == 5 { "flex items-center gap-2 rounded px-1.5 py-0.5 bg-surface-hover font-semibold text-fg" } else { "flex items-center gap-2 rounded px-1.5 py-0.5 text-fg-muted" },
                                    span { class: "flex w-[11px] flex-shrink-0 justify-center",
                                        if version == 5 {
                                            Icon { icon: CHECK, size: 11.0 }
                                        }
                                    }
                                    {t!("v{version}", version = version)}
                                    TextBar { class: "ml-auto w-[36px]" }
                                }
                            }
                        }
                    }
                }
                div { class: "flex justify-end",
                    button {
                        onmounted: move |event| {
                            // Somebody who types goes on typing.
                            let button = page::mounted(&event);
                            if let Some(button) = button.filter(|_| !focus_is_in_typing_surface(&BrowserPage)) {
                                page::focus(&button);
                            }
                        },
                        r#type: "button",
                        onclick: move |_| ondismiss.call(()),
                        class: "rounded bg-accent-emphasis px-3 py-1.5 text-xs font-medium text-accent-on hover:bg-accent",
                        "data-testid": "artifacts-intro-dismiss",
                        {t!("Got it")}
                    }
                }
            }
        }
    }
}
