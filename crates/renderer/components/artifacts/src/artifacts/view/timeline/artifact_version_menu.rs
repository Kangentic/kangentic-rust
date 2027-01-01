use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::local_artifacts::versions_before;
use kangentic_shared_types::{LocalArtifact, LocalArtifactVersion, Number, ViewerVersionRef};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::page::{self, ElementRef, Frame, SizeWatch, use_element_ref};
use kangentic_ui_hooks::format::format_bytes::format_bytes;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN, EXTERNAL_LINK, SHARE_2, TRASH_2};
use kangentic_ui_kit::{INERT, Icon};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::input::keybindings::format_combo;
use kangentic_ui_utils_text::links::link_open::MODIFIED_CLICK_COMBO;
use url::Url;

use crate::app::use_artifacts_app;
use crate::artifacts::view::artifacts_view_model::{ORIGINAL, versions_newest_first};
use crate::artifacts::view::overview::artifact_card::ArtifactSourceIcon;

/// What a menu asks to delete.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArtifactDeleteRequest {
    Version {
        version: Number,
    },
    /// Every version before this one.
    Previous {
        version: Number,
    },
    /// The artifact with all of its versions.
    Artifact,
}

const ROW_CLASS: &str = "flex min-w-0 flex-1 items-center gap-2 px-3 py-1.5 text-left text-xs focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent";
const DANGER_ROW_CLASS: &str = "flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs text-danger transition-colors hover:bg-danger/10 focus:outline-none focus-visible:bg-danger/10 focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent";

const fn row_fill_class(current: bool) -> &'static str {
    if current {
        "flex items-center transition-colors bg-surface-hover text-fg"
    } else {
        "flex items-center transition-colors text-fg-tertiary hover:bg-surface-hover/50 hover:text-fg-secondary"
    }
}

/// The layer of an open menu. A dialog that asks about a row covers it.
const fn layer_class(confirming: bool) -> &'static str {
    if confirming {
        "z-[49]"
    } else {
        "z-[2147483646]"
    }
}

/// The room of the tick, so every name starts at one edge.
#[component]
fn TickSlot(current: bool) -> Element {
    rsx! {
        span {
            class: "flex w-3 flex-shrink-0 justify-center",
            "data-testid": current.then_some("artifact-version-tick"),
            if current {
                Icon { icon: CHECK, size: 12.0 }
            }
        }
    }
}

/// Closes a menu on a press outside it and on Escape, but not while a dialog asks about one of its rows.
fn use_menu_dismissal(
    mut open: Signal<bool>,
    confirming: bool,
    anchor: &ElementRef,
    menu: &ElementRef,
) {
    let active = open() && !confirming;
    page::use_outside_press(active, [menu, anchor], move || open.set(false));
    let anchor = anchor.clone();
    page::use_escape(active, move |event| {
        event.prevent_default();
        event.stop_immediate_propagation();
        open.set(false);
        if let Some(anchor) = anchor.get() {
            page::focus(&anchor);
        }
    });
}

/// The versions of an artifact, from the newest, with the Original last.
#[component]
pub fn ArtifactVersionMenu(
    artifact: LocalArtifact,
    /// The version on the canvas.
    shown: Option<ViewerVersionRef>,
    onpick: EventHandler<ViewerVersionRef>,
    ondelete: EventHandler<ArtifactDeleteRequest>,
    /// A dialog asks about a delete.
    confirming: bool,
    /// The version an agent works on.
    building: Option<Number>,
) -> Element {
    let app = use_artifacts_app();
    let mut open = use_signal(|| false);
    let (anchor, menu) = (use_element_ref(), use_element_ref());
    let placement = use_popover_position(&anchor, &menu, open(), PopoverOptions::FIXED);
    let versions = versions_newest_first(&artifact);
    let shown_number = match shown {
        Some(ViewerVersionRef::Number(number)) => Some(number),
        _ => None,
    };
    let shows_original = shown == Some(ORIGINAL);
    let older = shown_number.map(|number| versions_before(&artifact, number));
    let older: Vec<LocalArtifactVersion> = older.into_iter().flatten().cloned().collect();
    let version_label =
        |version: Number| t!("v{versionNumber}", versionNumber = version.to_string());
    let chip_label = match (building, shown_number) {
        (Some(version), _) | (None, Some(version)) => version_label(version),
        (None, None) if shows_original => t!("Original"),
        (None, None) => t!("No versions"),
    };
    use_menu_dismissal(open, confirming, &anchor, &menu);
    use_effect_on(open(), {
        let menu = menu.clone();
        move |open| {
            // The box around a version's row carries the mark too and comes first, so only the Original's row
            // ever takes the keyboard. The original does the same.
            open.then(|| {
                Frame::new(move || {
                    let current = menu.get().and_then(|menu| {
                        menu.query_selector("[data-current=\"true\"]")
                            .ok()
                            .flatten()
                    });
                    if let Some(current) = current {
                        page::scroll_to_nearest(&current);
                        page::focus(&current);
                    }
                })
            })
        }
    });
    let pick = use_callback(move |version: ViewerVersionRef| {
        onpick.call(version);
        open.set(false);
    });
    let published = artifact
        .published
        .as_ref()
        .map(|published| published.version);
    let clock = app.elsewhere.local_time();
    let original = artifact.original.clone();
    let layer = layer_class(confirming);
    let tip_label =
        building.map(|building| t!("Building v{building}", building = building.to_string()));
    rsx! {
        Tooltip {
            label: tip_label.unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| {
                let anchor = anchor.clone();
                rsx! {
                    button {
                        onmounted: move |event| anchor.keep(&event),
                        r#type: "button",
                        onclick: move |_| open.toggle(),
                        "aria-haspopup": "menu",
                        "aria-expanded": open().to_string(),
                        class: if open() { "flex items-center gap-1 rounded px-2 py-1 text-xs font-medium transition-colors bg-surface-hover text-fg" } else { "flex items-center gap-1 rounded px-2 py-1 text-xs font-medium transition-colors text-fg-secondary hover:bg-surface-hover/50 hover:text-fg-tertiary" },
                        "data-testid": "artifact-version-chip",
                        "data-building": building.is_some().then_some("true"),
                        ..tip,
                        {chip_label.clone()}
                        Icon { icon: CHEVRON_DOWN, size: 12.0 }
                    }
                }
            },
        }
        OverlayPopover {
            open: open(),
            popover: menu,
            portal: true,
            role: "menu",
            transform_origin: placement.center_origin(),
            inert: confirming.then_some(INERT),
            class: "fixed {layer} flex w-[280px] max-w-[calc(100vw-16px)] flex-col rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl",
            "data-testid": "artifact-version-menu",
            div {
                class: "flex min-h-0 flex-col",
                onclick: move |event| page::stop(&event),
                onmousedown: move |event| page::stop(&event),
                onpointerdown: move |event| page::stop(&event),
                onkeydown: move |event| page::stop(&event),
                div { class: "flex max-h-[min(320px,var(--popover-available-height,320px))] flex-col overflow-y-auto",
                    for version in versions {
                        VersionRow {
                            key: "{version.number}",
                            version: version.number,
                            age: clock.format_time_ago(version.saved_at.as_str()),
                            current: shown_number == Some(version.number),
                            published: published == Some(version.number),
                            onpick: pick,
                            ondelete,
                        }
                    }
                }
                if let Some(original) = original {
                    div { class: "{row_fill_class(shows_original)} border-t border-edge",
                        button {
                            r#type: "button",
                            role: "menuitem",
                            onclick: move |_| pick.call(ORIGINAL),
                            "data-current": shows_original.then_some("true"),
                            class: if shows_original { "{ROW_CLASS} font-semibold" } else { "{ROW_CLASS}" },
                            "data-testid": "artifact-version-original",
                            TickSlot { current: shows_original }
                            span { class: "flex min-w-0 flex-1 items-center gap-2",
                                ArtifactSourceIcon { url: original.url.clone(), size: 12.0 }
                                span { class: "flex-shrink-0", {t!("Original")} }
                                span { class: "min-w-0 truncate font-normal text-fg-muted",
                                    {original_source(original.url.as_deref(), original.file.as_deref())}
                                }
                            }
                        }
                    }
                }
                if let Some(version) = shown_number.filter(|_| !older.is_empty()) {
                    div { class: "mt-1 border-t border-edge pt-1",
                        button {
                            r#type: "button",
                            role: "menuitem",
                            onclick: move |_| ondelete.call(ArtifactDeleteRequest::Previous { version }),
                            class: DANGER_ROW_CLASS,
                            "data-testid": "artifact-delete-previous",
                            Icon { icon: TRASH_2, size: 12.0 }
                            span { class: "min-w-0 flex-1 truncate", {t!("Delete previous versions")} }
                            span { class: "flex-shrink-0", {format_bytes(crate::artifacts::view::artifacts_view_model::versions_bytes(&older))} }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn VersionRow(
    version: Number,
    age: String,
    current: bool,
    published: bool,
    onpick: Callback<ViewerVersionRef>,
    ondelete: EventHandler<ArtifactDeleteRequest>,
) -> Element {
    let delete_label = t!(
        "Delete v{versionNumber}",
        versionNumber = version.to_string()
    );
    rsx! {
        div {
            class: row_fill_class(current),
            "data-testid": "artifact-version-row",
            "data-current": current.then_some("true"),
            button {
                r#type: "button",
                role: "menuitem",
                onclick: move |_| onpick.call(ViewerVersionRef::Number(version)),
                "data-current": current.then_some("true"),
                class: if current { "{ROW_CLASS} font-semibold" } else { "{ROW_CLASS}" },
                TickSlot { current }
                span { class: "flex-shrink-0 font-mono",
                    {t!("v{versionNumber}", versionNumber = version.to_string())}
                }
                span { class: "min-w-0 flex-1" }
                if published {
                    span {
                        class: "flex flex-shrink-0 text-fg-muted",
                        "data-testid": "artifact-version-published",
                        Icon { icon: SHARE_2, size: 12.0 }
                        span { class: "sr-only", {t!("Published")} }
                    }
                }
                span {
                    class: "flex-shrink-0 font-normal text-fg-muted",
                    "data-testid": "artifact-version-age",
                    {age}
                }
            }
            Tooltip {
                label: delete_label.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| ondelete.call(ArtifactDeleteRequest::Version { version }),
                        "aria-label": delete_label.clone(),
                        class: "mr-1 rounded p-1 text-fg-faint transition-colors hover:bg-danger/10 hover:text-danger",
                        "data-testid": "artifact-version-delete",
                        ..tip,
                        Icon { icon: TRASH_2, size: 12.0 }
                    }
                },
            }
        }
    }
}

/// Where the Original is from: the site of a link, or the name of a file.
fn original_source(url: Option<&str>, file: Option<&str>) -> String {
    let Some(url) = url.filter(|url| !url.is_empty()) else {
        return file.unwrap_or_default().to_owned();
    };
    let url = Url::parse(url).ok();
    let host = url.as_ref().and_then(Url::host_str).unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

/// The name of the open artifact, and what can be done with all of it.
#[component]
pub fn ArtifactNameMenu(
    name: String,
    icon: Element,
    onopeninbrowser: EventHandler<()>,
    ondelete: EventHandler<()>,
    /// A dialog asks about the delete.
    confirming: bool,
) -> Element {
    let mut open = use_signal(|| false);
    let (anchor, menu, label) = (use_element_ref(), use_element_ref(), use_element_ref());
    let placement = use_popover_position(&anchor, &menu, open(), PopoverOptions::FIXED);
    use_menu_dismissal(open, confirming, &anchor, &menu);
    let mut cut = use_signal(|| false);
    use_effect_on(name.clone(), {
        let label = label.clone();
        move |_| {
            let label = label.get()?;
            let measured = label.clone();
            let mut measure = move || {
                let is_cut = measured.scroll_width() > measured.client_width();
                if *cut.peek() != is_cut {
                    cut.set(is_cut);
                }
            };
            measure();
            let watch = SizeWatch::new(measure)?;
            watch.watch(&label);
            Some(watch)
        }
    });
    let is_mac = use_outside().is_mac();
    let layer = layer_class(confirming);
    rsx! {
        Tooltip {
            label: name.clone(),
            enabled: cut() && !open(),
            draw: move |tip: Vec<Attribute>| {
                let (anchor, label) = (anchor.clone(), label.clone());
                rsx! {
                    button {
                        onmounted: move |event| anchor.keep(&event),
                        r#type: "button",
                        onclick: move |event: MouseEvent| {
                            let held = event.modifiers();
                            if held.ctrl() || held.meta() {
                                onopeninbrowser.call(());
                                return;
                            }
                            open.toggle();
                        },
                        "aria-haspopup": "menu",
                        "aria-expanded": open().to_string(),
                        class: if open() { "flex min-w-0 items-center gap-1.5 rounded px-1.5 py-1 text-xs font-medium transition-colors bg-surface-hover text-fg" } else { "flex min-w-0 items-center gap-1.5 rounded px-1.5 py-1 text-xs font-medium transition-colors text-fg hover:bg-surface-hover/50" },
                        "data-testid": "artifacts-view-name",
                        ..tip,
                        span { class: "flex flex-shrink-0 text-fg-muted", {icon.clone()} }
                        span { onmounted: move |event| label.keep(&event), class: "min-w-0 truncate", {name.clone()} }
                        Icon { icon: CHEVRON_DOWN, size: 12.0, class: "flex-shrink-0 text-fg-faint" }
                    }
                }
            },
        }
        OverlayPopover {
            open: open(),
            popover: menu,
            portal: true,
            role: "menu",
            transform_origin: placement.center_origin(),
            inert: confirming.then_some(INERT),
            class: "fixed {layer} flex w-max min-w-[240px] max-w-[calc(100vw-16px)] flex-col rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl",
            "data-testid": "artifact-name-menu",
            div {
                class: "flex flex-col",
                onclick: move |event| page::stop(&event),
                onmousedown: move |event| page::stop(&event),
                onpointerdown: move |event| page::stop(&event),
                onkeydown: move |event| page::stop(&event),
                button {
                    r#type: "button",
                    role: "menuitem",
                    onclick: move |_| {
                        open.set(false);
                        onopeninbrowser.call(());
                    },
                    class: "{ROW_CLASS} transition-colors hover:bg-surface-hover focus-visible:bg-surface-hover text-fg-secondary",
                    "data-testid": "artifact-open-in-browser",
                    Icon { icon: EXTERNAL_LINK, size: 12.0, class: "flex-shrink-0" }
                    span { class: "min-w-0 flex-1 truncate", {t!("Open in default browser")} }
                    span { class: "flex-shrink-0 text-fg-faint", {format_combo(MODIFIED_CLICK_COMBO, is_mac)} }
                }
                div { class: "mt-1 border-t border-edge pt-1",
                    button {
                        r#type: "button",
                        role: "menuitem",
                        onclick: move |_| ondelete.call(()),
                        class: DANGER_ROW_CLASS,
                        "data-testid": "artifact-delete",
                        Icon { icon: TRASH_2, size: 12.0 }
                        {t!("Delete")}
                    }
                }
            }
        }
    }
}
