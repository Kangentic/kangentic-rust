use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::local_artifacts::{latest_version, shown_pdf};
use kangentic_shared_content::artifacts::platforms::artifact_platform_of;
use kangentic_shared_types::{LocalArtifact, LocalArtifactOriginalKind, Number, ViewerVersionRef};
use kangentic_ui_common::brand_mark::BrandMark;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_common::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_hooks::format_bytes::format_bytes;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    FILE, FILE_HEADPHONE, FILE_PLAY, FILE_SPREADSHEET, FILE_TEXT, GLOBE, LOADER_CIRCLE, PLAY, PRESENTATION,
};
use kangentic_ui_stores::local_artifacts::artifact_still_key;

use super::artifact_picture_menu::ArtifactPictureMenu;
use super::artifact_publish_button::PublishedShareButton;
use super::artifacts_view_model::{ArtifactCardKind, ORIGINAL, artifact_card_kind};
use super::use_artifact_picture_menu::{ArtifactPictureTarget, use_artifact_picture_menu};
use crate::app::{ArtifactsApp, use_artifacts_app};
use crate::artifacts::version_tag::VersionTag;

/// Where an artifact comes from: the mark of its platform, a globe, or Kangentic's own mark for one made here.
#[component]
pub fn ArtifactSourceIcon(
    url: Option<String>,
    platform_id: Option<String>,
    #[props(default = 14.0)] size: f64,
) -> Element {
    let Some(url) = url.filter(|url| !url.is_empty()) else {
        return rsx! {
            BrandMark { mono: true, class: "flex-shrink-0", style: "width:{size}px;height:{size}px" }
        };
    };
    let platform_id =
        platform_id.or_else(|| artifact_platform_of(&url).map(|platform| platform.id.to_owned()));
    if platform_id.as_ref().is_some_and(|id| !id.is_empty()) {
        rsx! {
            ArtifactPlatformLogo { platform_id, size }
        }
    } else {
        rsx! {
            Icon { icon: GLOBE, size, class: "flex-shrink-0" }
        }
    }
}

const PREVIEW_ICON_SIZE: f64 = 30.0;

/// What stands in for the picture of an artifact that has none.
#[component]
fn PreviewIcon(artifact: Option<LocalArtifact>, url: Option<String>, platform_id: Option<String>) -> Element {
    let shows_pdf = |artifact: &LocalArtifact| {
        let latest = latest_version(artifact).map(ViewerVersionRef::Number);
        shown_pdf(artifact, latest.as_ref()).is_some()
    };
    let unversioned = artifact.as_ref().filter(|artifact| artifact.versions.is_empty());
    let original = unversioned.and_then(|artifact| artifact.original.as_ref());
    let file = original.and_then(|original| original.file.as_deref());
    let extension = file.and_then(|file| file.rsplit('.').next());
    let extension = extension.unwrap_or_default().to_lowercase();
    let icon = if artifact.as_ref().is_some_and(shows_pdf) {
        Some(FILE_TEXT)
    } else {
        match original.and_then(|original| original.kind.known()) {
            Some(LocalArtifactOriginalKind::Video) => Some(FILE_PLAY),
            Some(LocalArtifactOriginalKind::Audio) => Some(FILE_HEADPHONE),
            Some(LocalArtifactOriginalKind::Pdf | LocalArtifactOriginalKind::Text) => Some(FILE_TEXT),
            Some(LocalArtifactOriginalKind::Document) if extension.starts_with("xls") => {
                Some(FILE_SPREADSHEET)
            }
            Some(LocalArtifactOriginalKind::Document) if extension.starts_with("ppt") => Some(PRESENTATION),
            Some(LocalArtifactOriginalKind::Document) => Some(FILE_TEXT),
            Some(LocalArtifactOriginalKind::File) => Some(FILE),
            _ => None,
        }
    };
    match icon {
        Some(icon) => rsx! {
            Icon { icon, size: PREVIEW_ICON_SIZE }
        },
        None => rsx! {
            ArtifactSourceIcon { url, platform_id, size: PREVIEW_ICON_SIZE }
        },
    }
}

/// The account a link was published from, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardAccount {
    pub name: String,
    pub time: String,
}

#[component]
fn KindTag(kind: ArtifactCardKind, label: String, test_id: Option<String>) -> Element {
    if matches!(
        kind,
        ArtifactCardKind::Version { .. } | ArtifactCardKind::Original
    ) {
        rsx! {
            VersionTag { test_id, {label} }
        }
    } else {
        rsx! {
            span { class: "flex-shrink-0 text-[11px] text-fg-faint", "data-testid": test_id, {label} }
        }
    }
}

/// An artifact on the overview: its picture, its name and what it is. A link with no copy has no `artifact`.
#[component]
pub fn ArtifactCard(
    project_id: String,
    task_id: String,
    artifact: Option<LocalArtifact>,
    name: String,
    url: Option<String>,
    platform_id: Option<String>,
    age: Option<String>,
    account: Option<CardAccount>,
    busy: bool,
    busy_test_id: String,
    onclick: EventHandler<MouseEvent>,
    /// Keeps the card's button.
    card: Option<ElementRef>,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
) -> Element {
    let app = use_artifacts_app();
    let still_key = artifact
        .as_ref()
        .map(|artifact| artifact_still_key(&project_id, artifact, None));
    let still = use_store(app.local_artifacts.store(), move |state| {
        let still = state.stills.get(still_key.as_ref()?)?;
        still.data_url.clone().filter(|url| !url.is_empty())
    });
    let kind = artifact
        .as_ref()
        .map_or(ArtifactCardKind::Original, artifact_card_kind);
    let label = match &kind {
        ArtifactCardKind::Version { version } => t!("v{version}", version = version.to_string()),
        ArtifactCardKind::Original => t!("Original"),
        ArtifactCardKind::Image => t!("Image"),
        ArtifactCardKind::Video => t!("Video"),
        ArtifactCardKind::Audio => t!("Audio"),
        ArtifactCardKind::Text => t!("Text"),
        ArtifactCardKind::Named { name } => name.clone(),
    };
    let unversioned = artifact.as_ref().filter(|artifact| artifact.versions.is_empty());
    let original = unversioned.and_then(|artifact| artifact.original.as_ref());
    let undrawn = original
        .filter(|original| original.kind.known() == Some(LocalArtifactOriginalKind::File) && still.is_none());
    let undrawn_size = undrawn.map(|original| format_bytes(original.bytes.get()));
    let age_label = age.map(|age| {
        if unversioned.is_some() {
            t!("Added {age}", age = age)
        } else {
            t!("Updated {age}", age = age)
        }
    });
    let age_label = age_label.filter(|label| !label.is_empty());
    let published = artifact.as_ref().and_then(|artifact| artifact.published.clone());
    let picture_menu = use_artifact_picture_menu(&project_id, &task_id);
    let artifact_id = artifact.as_ref().map(|artifact| artifact.id.clone());
    let picture = artifact
        .as_ref()
        .filter(|_| still.is_some())
        .map(|artifact| ArtifactPictureTarget {
            artifact_id: artifact.id.clone(),
            version: latest_version(artifact).map_or(ORIGINAL, ViewerVersionRef::Number),
            board: Number::ZERO,
            crop: None,
            label: if matches!(kind, ArtifactCardKind::Version { .. }) {
                t!("{name} {label}", name = name.clone(), label = label.clone())
            } else {
                name.clone()
            },
        });
    let opens = picture_menu.clone();
    rsx! {
        div { class: "grid min-w-0",
            button {
                onmounted: move |event| {
                    if let Some(card) = &card {
                        card.keep(&event);
                    }
                },
                r#type: "button",
                onclick: move |event| onclick.call(event),
                oncontextmenu: move |event| {
                    if let Some(picture) = &picture {
                        event.prevent_default();
                        let point = event.client_coordinates();
                        opens.open(point.x, point.y, picture.clone());
                    }
                },
                class: "col-start-1 row-start-1 flex min-w-0 flex-col overflow-hidden rounded-lg border border-edge bg-surface-raised text-left transition-colors hover:border-accent/50",
                "data-artifact-id": artifact_id,
                "aria-busy": busy.then_some("true"),
                ..attributes,
                span { class: "relative flex h-[136px] w-full flex-shrink-0 flex-col items-center justify-center gap-2 overflow-hidden border-b border-edge bg-surface text-fg-faint",
                    if let Some(still) = still.clone() {
                        img {
                            src: still,
                            alt: "",
                            draggable: "false",
                            class: "absolute inset-0 h-full w-full object-cover object-top",
                            "data-testid": "artifact-card-still",
                        }
                    } else {
                        PreviewIcon { artifact: artifact.clone(), url: url.clone(), platform_id: platform_id.clone() }
                    }
                    if let Some(size) = undrawn_size {
                        span { class: "text-[11px]", {size} }
                    }
                    if still.is_some() && kind == ArtifactCardKind::Video {
                        span { class: "relative flex h-9 w-9 items-center justify-center rounded-full bg-surface/85 text-fg", "aria-hidden": "true",
                            Icon { icon: PLAY, size: 16.0 }
                        }
                    }
                    if let Some(age) = age_label {
                        span { class: "absolute bottom-2 right-2 rounded-full border border-edge bg-surface/90 px-2 py-0.5 text-[11px] text-fg-secondary", "data-testid": "artifact-card-age", {age} }
                    }
                }
                span { class: "flex w-full min-w-0 flex-col justify-center px-3 py-1.5",
                    span { class: "flex h-5 min-w-0 items-center gap-2 text-fg-muted",
                        if busy {
                            Icon { icon: LOADER_CIRCLE, size: 14.0, class: "flex-shrink-0 animate-spin", "data-testid": busy_test_id }
                        } else {
                            ArtifactSourceIcon { url, platform_id }
                        }
                        span { class: "min-w-0 flex-1 truncate text-xs font-medium text-fg", {name} }
                        if published.is_some() {
                            span { class: "w-6 flex-shrink-0", "aria-hidden": "true" }
                        }
                        KindTag { kind: kind.clone(), label: label.clone(), test_id: "artifact-card-kind" }
                    }
                    if let Some(account) = account.clone() {
                        span { class: "flex min-w-0 items-baseline gap-2 text-[11px] text-fg-faint", "data-testid": "artifact-row-account",
                            span { class: "min-w-0 flex-1 truncate", {account.name} }
                            span { class: "whitespace-nowrap", {account.time} }
                        }
                    }
                }
            }
            if let Some(published) = published {
                // A button cannot stand in a button, so this one lies over the card, in the gap left for it.
                div { class: "pointer-events-none col-start-1 row-start-1 flex min-w-0 flex-col border border-transparent",
                    span { class: "h-[136px] flex-shrink-0 border-b border-transparent" }
                    span { class: "flex w-full min-w-0 flex-col justify-center px-3 py-1.5",
                        span { class: "flex h-5 min-w-0 items-center gap-2",
                            span { class: "min-w-0 flex-1" }
                            PublishedShareButton { task_id, published }
                            span { class: "invisible flex flex-shrink-0", "aria-hidden": "true",
                                KindTag { kind, label }
                            }
                        }
                        if let Some(account) = account {
                            span { class: "invisible block truncate text-[11px]", "aria-hidden": "true", {account.name} }
                        }
                    }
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

/// How long ago, in the words of a card.
#[must_use]
pub fn card_age(app: &ArtifactsApp, moment: &str) -> String {
    app.elsewhere.local_time().format_time_ago(moment)
}
