//! The releases before the one the Updates page is about.

use std::cmp::Ordering;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::release::{RELEASES_PAGE_URL, compare_versions, release_page_url};
use kangentic_shared_types::ReleaseHistoryEntry;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_RIGHT, EXTERNAL_LINK};
use kangentic_ui_stores::updater::ReleaseHistory;
use kangentic_ui_stores_board::Shared;

use crate::app::{WorkflowsApp, use_workflows_app};
use crate::updates::release_notes_sections::{
    ReleaseSectionKey, parse_release_sections, release_section_counts,
};
use crate::updates::release_sections::{ReleaseSections, section_label};

const EARLIER_RELEASES_LIMIT: usize = 10;

pub fn open_release_link(app: &WorkflowsApp, url: String) {
    let opening = app.board.ask(OpenExternal { url });
    let window = app.board.window.clone();
    drop(app.board.start(async move {
        if let Err(error) = opening.await {
            window.report_failure("updater", "open_release_link", &error);
        }
    }));
}

#[component]
pub fn FullNotesLink(version: String) -> Element {
    let app = use_workflows_app();
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| open_release_link(&app, release_page_url(Some(&version))),
            class: "flex items-center gap-1.5 text-sm text-fg-faint transition-colors hover:text-fg-secondary",
            "data-testid": "release-full-notes-link",
            {t!("Full notes on GitHub")}
            Icon { icon: EXTERNAL_LINK, size: 12.0, "aria-hidden": "true" }
        }
    }
}

const COUNT_ORDER: [ReleaseSectionKey; 5] = [
    ReleaseSectionKey::Breaking,
    ReleaseSectionKey::Features,
    ReleaseSectionKey::Fixes,
    ReleaseSectionKey::Other,
    ReleaseSectionKey::Unknown,
];

#[component]
fn ReleaseRow(
    release: ReleaseHistoryEntry,
    new_to_you: bool,
    expanded: bool,
    ontoggle: EventHandler<String>,
) -> Element {
    let time = use_workflows_app().board.others.local_time();
    let sections = use_memo_with(release.body, |body| Rc::new(parse_release_sections(body)));
    let counts = release_section_counts(&sections);
    let counts = COUNT_ORDER
        .into_iter()
        .filter_map(move |key| counts.iter().find(|(counted, _)| *counted == key).copied());
    let version = release.version.clone();
    rsx! {
        article {
            class: "overflow-hidden rounded-xl border border-edge bg-surface-raised",
            "data-testid": "earlier-release",
            "data-version": "{release.version}",
            "data-expanded": "{expanded}",
            button {
                r#type: "button",
                onclick: move |_| ontoggle.call(version.clone()),
                "aria-expanded": "{expanded}",
                class: "flex w-full cursor-pointer select-none items-center gap-3 px-5 py-3.5 text-left transition-colors hover:bg-surface-hover/40",
                "data-testid": "earlier-release-toggle",
                span { class: "flex text-fg-muted",
                    Icon {
                        icon: if expanded { CHEVRON_DOWN } else { CHEVRON_RIGHT },
                        size: 16.0,
                        "aria-hidden": "true",
                    }
                }
                span { class: "text-[15px] font-semibold text-fg", "{release.version}" }
                span { class: "text-[13px] text-fg-faint tabular-nums",
                    {time.format_month_day(&release.published_at)}
                }
                if new_to_you {
                    span {
                        class: "inline-flex h-[18px] items-center rounded-full bg-accent/15 px-2 text-[11px] font-semibold text-accent-fg",
                        "data-testid": "earlier-release-new-chip",
                        {t!("New to you")}
                    }
                }
                span { class: "flex-1" }
                span { class: "flex items-center gap-4",
                    for (key , count) in counts {
                        span {
                            key: "{key:?}",
                            class: "inline-flex items-center gap-1.5 text-[13px] text-fg-muted",
                            {section_label(key)}
                            CountBadge {
                                count,
                                variant: CountBadgeVariant::Tinted,
                                size: CountBadgeSize::Pill,
                                class: "text-fg-muted",
                            }
                        }
                    }
                }
            }
            if expanded {
                div { class: "border-t border-edge px-8 py-6", ReleaseSections { sections } }
                div { class: "flex justify-end border-t border-edge px-8 py-3.5",
                    FullNotesLink { version: release.version.clone() }
                }
            }
        }
    }
}

#[component]
pub fn EarlierReleases(
    history: ReleaseHistory,
    shown_version: String,
    new_since: String,
    expanded_versions: Shared<Vec<String>>,
    ontoggle: EventHandler<String>,
) -> Element {
    let app = use_workflows_app();
    let releases: Vec<ReleaseHistoryEntry> = match &history {
        ReleaseHistory::Ok { releases } => releases
            .iter()
            .filter(|release| compare_versions(&release.version, &shown_version) == Ordering::Less)
            .take(EARLIER_RELEASES_LIMIT)
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    rsx! {
        section { class: "mt-10", "data-testid": "earlier-releases",
            div { class: "mb-4 flex items-center gap-3",
                span { class: "text-xs font-semibold uppercase tracking-wider text-fg-faint",
                    {t!("Earlier releases")}
                }
                span { class: "h-px flex-1 bg-edge" }
            }
            if history == ReleaseHistory::Loading {
                p {
                    class: "text-sm text-fg-muted",
                    "data-testid": "earlier-releases-loading",
                    {t!("Loading earlier releases")}
                }
            }
            if history == ReleaseHistory::Error {
                p {
                    class: "text-sm text-fg-muted",
                    "data-testid": "earlier-releases-error",
                    {t!("Couldn't load earlier releases.")}
                }
            }
            if !releases.is_empty() {
                div { class: "flex flex-col gap-2.5",
                    for release in releases {
                        ReleaseRow {
                            key: "{release.version}",
                            new_to_you: compare_versions(&release.version, &new_since) == Ordering::Greater,
                            expanded: expanded_versions.contains(&release.version),
                            release,
                            ontoggle,
                        }
                    }
                }
            }
            div { class: "mt-5 flex justify-center",
                button {
                    r#type: "button",
                    onclick: move |_| open_release_link(&app, RELEASES_PAGE_URL.to_owned()),
                    class: "flex items-center gap-1.5 text-sm text-fg-faint transition-colors hover:text-fg-secondary",
                    "data-testid": "older-releases-link",
                    {t!("Older releases on GitHub")}
                    Icon { icon: EXTERNAL_LINK, size: 12.0, "aria-hidden": "true" }
                }
            }
        }
    }
}
