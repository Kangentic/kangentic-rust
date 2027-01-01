//! The page that lists what was announced: `AnnouncementsPage.tsx`.

use std::sync::LazyLock;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::AnnouncementArchiveEntry;
use kangentic_ui_common::layout::app_chrome::{BESIDE_RAIL_CLASS, PAGE_HEADER_CLASS};
use kangentic_ui_common::page::{is_key, use_document_bubble};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::MEGAPHONE;
use kangentic_ui_stores_board::screen::use_effect_on;
use regex::Regex;

use super::announcement_content::{AnnouncementLead, AnnouncementSections};
use crate::app::{LayoutApp, use_layout_app};

const SECTION_HEADING_CLASS: &str =
    "mb-2.5 text-xs font-semibold uppercase tracking-wider text-fg-faint";

fn entry_date(app: &LayoutApp, entry: &AnnouncementArchiveEntry) -> String {
    let published_at = entry.announcement.published_at.as_ref();
    app.local_time()
        .format_relative_time(published_at.unwrap_or(&entry.first_seen_at).as_str())
}

/// The first paragraph of an announcement, without its Markdown.
#[must_use]
pub fn announcement_excerpt(body: &str) -> String {
    let first_paragraph = first_paragraph(body);
    let plain = without_links(first_paragraph);
    let plain = plain.replace(['*', '_', '`'], "");
    let words: Vec<&str> = plain
        .split(js::is_space)
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

/// What comes before the first blank line.
fn first_paragraph(body: &str) -> &str {
    let mut from = 0;
    while let Some(end) = body[from..].find('\n').map(|at| from + at) {
        let after = &body[end + 1..];
        let blank = &after[..after.len() - after.trim_start_matches(js::is_space).len()];
        if blank.contains('\n') {
            return &body[..end];
        }
        from = end + 1;
    }
    body
}

/// Each link as its label: `/\[([^\]]+)\]\([^)]+\)/`.
fn without_links(text: &str) -> String {
    static LINK: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\([^)]+\)").ok());
    LINK.as_ref().map_or_else(
        || text.to_owned(),
        |link| link.replace_all(text, "$1").into_owned(),
    )
}

#[component]
fn NewChip() -> Element {
    rsx! {
        span {
            class: "inline-flex h-[18px] items-center rounded-full bg-accent/15 px-2 text-[11px] font-semibold text-accent-fg",
            "data-testid": "announcement-new-chip",
            {t!("New")}
        }
    }
}

/// The newest one, with its whole text.
#[component]
fn LatestCard(entry: AnnouncementArchiveEntry) -> Element {
    let date = entry_date(&use_layout_app(), &entry);
    let announcement = entry.announcement;
    rsx! {
        article {
            class: "@container overflow-hidden rounded-xl border border-edge border-t-2 border-t-accent bg-surface-raised",
            "data-testid": "announcement-latest",
            "data-announcement-id": announcement.id.clone(),
            div { class: "px-8 pb-6 pt-6",
                div { class: "text-xs text-fg-faint tabular-nums", {date} }
                h2 { class: "mb-3 mt-2.5 text-[28px] font-semibold leading-tight tracking-tight text-fg",
                    {announcement.title.clone()}
                }
                AnnouncementLead { announcement: announcement.clone() }
            }
            AnnouncementSections { announcement: announcement.clone() }
        }
    }
}

/// One from before, which shows its whole text after a click.
#[component]
fn EarlierCard(
    entry: AnnouncementArchiveEntry,
    expanded: bool,
    ontoggle: Callback<String>,
) -> Element {
    let date = entry_date(&use_layout_app(), &entry);
    let unread = entry.read_at.is_none();
    let announcement = entry.announcement;
    let look = if unread {
        "border-accent/45 bg-surface-raised"
    } else if expanded {
        "border-edge bg-surface-raised"
    } else {
        "border-edge"
    };
    let span = if expanded { "col-span-full" } else { "" };
    let room = if expanded {
        "px-8 pb-4 pt-5"
    } else {
        "px-5 py-4"
    };
    let title_look = match (expanded, unread) {
        (true, _) => "text-xl text-fg",
        (false, true) => "text-[15px] text-fg",
        (false, false) => "text-[15px] text-fg-tertiary",
    };
    let id = announcement.id.clone();
    rsx! {
        article {
            class: "@container overflow-hidden rounded-lg border {look} {span}",
            "data-testid": "announcement-card",
            "data-announcement-id": announcement.id.clone(),
            "data-unread": if unread { "true" } else { "false" },
            "data-expanded": if expanded { "true" } else { "false" },
            button {
                r#type: "button",
                onclick: move |_| ontoggle(id.clone()),
                "aria-expanded": expanded.to_string(),
                class: "block w-full cursor-pointer text-left transition-colors hover:bg-surface-hover/40 {room}",
                "data-testid": "announcement-card-toggle",
                div { class: "mb-2 flex items-center gap-2.5 text-xs text-fg-faint",
                    span { class: "tabular-nums", {date} }
                    if unread {
                        NewChip {}
                    } else {
                        span { "data-testid": "announcement-read-mark", {t!("Read")} }
                    }
                }
                div { class: "font-semibold leading-snug {title_look}", {announcement.title.clone()} }
                if !expanded {
                    div { class: "mt-1.5 line-clamp-2 text-[13px] leading-normal text-fg-muted",
                        {announcement_excerpt(&announcement.body)}
                    }
                }
            }
            if expanded {
                div { class: "px-8 pb-6",
                    AnnouncementLead { announcement: announcement.clone() }
                }
                AnnouncementSections { announcement: announcement.clone() }
            }
        }
    }
}

#[component]
pub fn AnnouncementsPage() -> Element {
    let app = use_layout_app();
    let history = use_store(app.announcements.store(), |state| state.history.clone());
    let expanded_id = use_store(app.announcements.store(), |state| state.expanded_id.clone());
    let status_bar_visible =
        use_store(app.configs.store(), |state| state.config.status_bar_visible);
    use_document_bubble(true, "keydown", {
        let app = app.clone();
        move |event| {
            if is_key(&event, "Escape") && !app.configs.get().settings_open {
                app.announcements.set(|state| state.close_page());
            }
        }
    });
    let latest = history.first();
    let latest_id = latest.map(|entry| entry.announcement.id.clone());
    use_effect_on(latest_id, {
        let app = app.clone();
        move |latest_id| {
            if let Some(id) = latest_id {
                app.announcements.mark_read(id);
            }
        }
    });
    let toggle = use_callback(move |id: String| app.announcements.toggle_expanded(&id));
    let bottom = if status_bar_visible {
        "bottom-9"
    } else {
        "bottom-0"
    };
    rsx! {
        div {
            class: "fixed {BESIDE_RAIL_CLASS} right-0 top-10 {bottom} z-[42]",
            "data-testid": "announcements-page",
            div { class: "flex h-full flex-col bg-surface",
                div {
                    class: "flex flex-shrink-0 items-center gap-1.5 border-b border-edge {PAGE_HEADER_CLASS}",
                    "data-testid": "announcements-header",
                    Icon {
                        icon: MEGAPHONE,
                        size: 18.0,
                        class: "flex-shrink-0 text-fg-muted",
                        "aria-hidden": "true",
                    }
                    h1 { class: "min-w-0 flex-1 text-sm font-semibold text-fg", {t!("Announcements")} }
                }
                div {
                    class: "min-h-0 flex-1 overflow-y-auto",
                    "data-testid": "announcements-scroll",
                    if let Some((latest, earlier)) = history.split_first() {
                        div { class: "mx-auto w-full max-w-[984px] px-8 pb-10 pt-6",
                            div { class: SECTION_HEADING_CLASS, {t!("Latest", context: "announcements heading")} }
                            LatestCard { entry: latest.clone() }
                            if !earlier.is_empty() {
                                div { class: "{SECTION_HEADING_CLASS} mt-7",
                                    {t!("Earlier", context: "announcements heading")}
                                }
                                div {
                                    class: "grid grid-cols-2 items-start gap-4",
                                    "data-testid": "announcements-earlier",
                                    for entry in earlier {
                                        EarlierCard {
                                            key: "{entry.announcement.id}",
                                            entry: entry.clone(),
                                            expanded: expanded_id.as_ref() == Some(&entry.announcement.id),
                                            ontoggle: toggle,
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        div {
                            class: "flex h-full items-center justify-center px-8 text-center text-sm text-fg-muted",
                            "data-testid": "announcements-empty",
                            {t!("No announcements yet. Product news shows up here as it is published.")}
                        }
                    }
                }
            }
        }
    }
}
