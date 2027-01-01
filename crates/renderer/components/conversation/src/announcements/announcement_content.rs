//! What an announcement says: `AnnouncementContent.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Announcement, AnnouncementLink};
use kangentic_ui_common::controls::external_link_button::ExternalLinkButton;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::qr_image::QrImage;
use kangentic_ui_common::text::markdown_renderer::MarkdownRenderer;

const QR_SIZE_PX: u32 = 180;

#[component]
fn AnnouncementLinkButton(link: AnnouncementLink) -> Element {
    rsx! {
        ExternalLinkButton { label: link.label, url: link.url, test_id: "announcement-link" }
    }
}

/// The links, those with a code to scan first.
#[component]
fn AnnouncementLinkList(links: Vec<AnnouncementLink>) -> Element {
    if links.is_empty() {
        return VNode::empty();
    }
    let (qr_links, plain_links): (Vec<_>, Vec<_>) =
        links.into_iter().partition(|link| link.qr == Some(true));
    let keys = |links: &[AnnouncementLink]| unique_keys(links.iter().map(|link| link.url.as_str()));
    let (qr_keys, plain_keys) = (keys(&qr_links), keys(&plain_links));
    rsx! {
        div { class: "space-y-3",
            if !qr_links.is_empty() {
                div { class: "flex flex-wrap gap-4",
                    for (link , key) in qr_links.into_iter().zip(qr_keys) {
                        div {
                            key: "{key}",
                            class: "flex flex-col items-start gap-2",
                            "data-testid": "announcement-qr-block",
                            QrImage {
                                value: link.url.clone(),
                                size: QR_SIZE_PX,
                                alt: t!("QR code: {linkLabel}", linkLabel = link.label.as_str()),
                                test_id: "announcement-qr",
                            }
                            AnnouncementLinkButton { link }
                        }
                    }
                }
            }
            if !plain_links.is_empty() {
                div { class: "flex flex-wrap gap-2",
                    for (link , key) in plain_links.into_iter().zip(plain_keys) {
                        AnnouncementLinkButton { key: "{key}", link }
                    }
                }
            }
        }
    }
}

/// The text of an announcement and its own links.
#[component]
pub fn AnnouncementLead(announcement: Announcement) -> Element {
    rsx! {
        div { class: "space-y-3", "data-testid": "announcement-lead",
            MarkdownRenderer { content: announcement.body, class: "max-w-[720px]" }
            AnnouncementLinkList { links: announcement.links }
        }
    }
}

/// The parts under it, two in a row where there is room.
#[component]
pub fn AnnouncementSections(announcement: Announcement) -> Element {
    let sections = announcement.sections.unwrap_or_default();
    if sections.is_empty() {
        return VNode::empty();
    }
    let given = |text: Option<String>| text.filter(|text| !text.is_empty());
    rsx! {
        div { class: "grid grid-cols-1 gap-px border-t border-edge bg-edge @[640px]:grid-cols-2",
            for (index, section) in sections.into_iter().enumerate() {
                div {
                    key: "{index}",
                    class: "space-y-2.5 bg-surface-raised px-8 py-5 @[640px]:last:odd:col-span-2",
                    "data-testid": "announcement-section",
                    if let Some(heading) = given(section.heading) {
                        h3 { class: "text-sm font-semibold text-fg", {heading} }
                    }
                    if let Some(body) = given(section.body) {
                        MarkdownRenderer { content: body }
                    }
                    if let Some(links) = section.links {
                        AnnouncementLinkList { links }
                    }
                }
            }
        }
    }
}
