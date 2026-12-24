use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;

use super::attachment_utils::{file_type_icon, is_image_media_type};
use crate::Tooltip;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentChipItem {
    pub id: String,
    pub filename: String,
    pub media_type: String,
    pub preview_url: Option<String>,
}

/// The files attached to a task, as chips. `onopen` and `onremove` hear the file's id.
#[component]
pub fn AttachmentChipStrip(
    attachments: Vec<AttachmentChipItem>,
    onopen: EventHandler<String>,
    onremove: Option<EventHandler<String>>,
    #[props(into, default = "attachment-thumbnails".to_owned())] test_id: String,
) -> Element {
    if attachments.is_empty() {
        return VNode::empty();
    }
    rsx! {
        div { class: "flex flex-wrap items-center gap-1.5", "data-testid": test_id,
            for attachment in attachments {
                AttachmentChip { key: "{attachment.id}", attachment, onopen, onremove }
            }
        }
    }
}

#[component]
fn AttachmentChip(
    attachment: AttachmentChipItem,
    onopen: EventHandler<String>,
    onremove: Option<EventHandler<String>>,
) -> Element {
    let AttachmentChipItem {
        id,
        filename,
        media_type,
        preview_url,
    } = attachment;
    let removed_id = id.clone();
    let remove_label = t!("Remove {filename}", filename = filename.as_str());
    let preview = preview_url.filter(|url| !url.is_empty() && is_image_media_type(&media_type));
    let file_icon = file_type_icon(&media_type);
    rsx! {
        span {
            class: "inline-flex max-w-[220px] items-center gap-1.5 rounded border border-edge-input bg-surface-input py-0.5 pl-1 pr-0.5 text-[11px] text-fg-tertiary",
            "data-testid": "attachment-chip",
            Tooltip {
                label: filename.clone(),
                describe: false,
                draw: move |tip: Vec<Attribute>| {
                    let id = id.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onopen.call(id.clone()),
                            class: "flex min-w-0 items-center gap-1.5 rounded-sm text-left hover:text-fg",
                            "data-testid": "attachment-open",
                            ..tip,
                            if let Some(url) = preview.clone() {
                                img { src: url, alt: filename.clone(), class: "h-5 w-5 flex-shrink-0 rounded-sm object-cover" }
                            } else {
                                span { class: "flex h-5 w-5 flex-shrink-0 items-center justify-center rounded-sm bg-surface-secondary",
                                    Icon { icon: file_icon.clone(), size: 12.0, class: "text-fg-muted" }
                                }
                            }
                            span { class: "truncate", {filename.clone()} }
                        }
                    }
                },
            }
            if let Some(onremove) = onremove {
                Tooltip {
                    label: remove_label.clone(),
                    draw: move |tip: Vec<Attribute>| {
                        let id = removed_id.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| onremove.call(id.clone()),
                                class: "flex-shrink-0 rounded p-0.5 text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg",
                                "aria-label": remove_label.clone(),
                                "data-testid": "attachment-remove",
                                ..tip,
                                Icon { icon: X, size: 12.0 }
                            }
                        }
                    },
                }
            }
        }
    }
}
