use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::local_artifacts::{LinkCopies, pair_links_with_copies};
use kangentic_shared_content::artifacts::task_artifacts::list_artifacts;
use kangentic_shared_types::{LocalArtifactSummary, Number, Task, TaskArtifact};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::link_pill_classes::{
    CARD_PRESSED_CLASS, CARD_REST_CLASS, CARD_SLOT_CLASS, METRIC_CLASS,
};
use kangentic_ui_common::badges::pill::{Pill, PillShape, PillSize};
use kangentic_ui_common::badges::stack_chevron::StackChevron;
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_common::page::{self, SizeWatch, use_element_ref};
use kangentic_ui_common::pickers::link_list_menu::{LinkListEditItem, LinkListItem, LinkListMenu};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{SHARE_2, WALLPAPER};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;

use super::artifacts_focus::open_artifacts_view;
use super::use_artifact_account_names::use_artifact_account_names;
use super::version_tag::VersionTag;
use super::view::overview::artifact_card::ArtifactSourceIcon;
use crate::app::{ArtifactsApp, use_artifacts_app};

fn paired<'copies>(
    links: &[TaskArtifact],
    copies: &'copies [LocalArtifactSummary],
) -> LinkCopies<'copies, LocalArtifactSummary> {
    let links: Vec<&str> = links.iter().map(|link| link.url.as_str()).collect();
    pair_links_with_copies(&links, copies)
}

/// How many artifacts a task has. A link and its local copy are one.
#[must_use]
pub fn task_artifact_count(
    links: &[TaskArtifact],
    local_artifacts: &[LocalArtifactSummary],
) -> usize {
    paired(links, local_artifacts).own_cards.len() + links.len()
}

/// The local artifact the view opens on when a task has one artifact. `None` for a link with no copy.
#[must_use]
pub fn only_artifact_id(
    links: &[TaskArtifact],
    local_artifacts: &[LocalArtifactSummary],
) -> Option<String> {
    let pairs = paired(links, local_artifacts);
    let copy = || {
        links
            .first()
            .and_then(|link| pairs.copy_by_link.get(&link.url))
    };
    pairs
        .own_cards
        .first()
        .or_else(copy)
        .map(|artifact| artifact.id.clone())
}

pub fn local_of(task: &Task) -> &[LocalArtifactSummary] {
    task.local_artifacts.as_deref().unwrap_or_default()
}

/// The artifacts of a task as a number, among the numbers of its row.
#[component]
pub fn ArtifactsChip(task: Shared<Task>, #[props(into)] test_id: String) -> Element {
    let app = use_artifacts_app();
    let count = task_artifact_count(&task.artifacts, local_of(&task));
    if count == 0 {
        return VNode::empty();
    }
    rsx! {
        Tooltip {
            label: t!("Show artifacts"),
            draw: move |tip: Vec<Attribute>| {
                let (app, task) = (app.clone(), task.clone());
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |event| {
                            page::stop(&event);
                            let only = (count == 1).then(|| only_artifact_id(&task.artifacts, local_of(&task)));
                            open_artifacts_view(&app, &task.id, only.flatten().as_deref());
                        },
                        "aria-label": t!("Artifacts"),
                        class: METRIC_CLASS,
                        "data-testid": test_id.clone(),
                        ..tip,
                        Icon { icon: WALLPAPER, size: 14.0 }
                        "{count}"
                    }
                }
            },
        }
    }
}

/// A name with a tip that says all of it, when it is cut short.
#[component]
fn CutName(name: String) -> Element {
    let span = use_element_ref();
    let mut cut = use_signal(|| false);
    use_effect_on(name.clone(), {
        let span = span.clone();
        move |_| {
            let span = span.get()?;
            let measured = span.clone();
            let mut measure = move || cut.set(measured.scroll_width() > measured.client_width());
            measure();
            let watch = SizeWatch::new(measure)?;
            watch.watch(&span);
            Some(watch)
        }
    });
    rsx! {
        Tooltip {
            label: name.clone(),
            enabled: cut(),
            draw: move |tip: Vec<Attribute>| {
                let span = span.clone();
                rsx! {
                    span {
                        onmounted: move |event| span.keep(&event),
                        class: "min-w-0 truncate",
                        "data-testid": "artifact-menu-name",
                        ..tip,
                        {name.clone()}
                    }
                }
            },
        }
    }
}

#[component]
fn ArtifactRowText(name: String, version: Option<Number>, published: bool, age: String) -> Element {
    rsx! {
        span { class: "flex min-w-0 items-center gap-2",
            CutName { name }
            if let Some(version) = version {
                VersionTag { test_id: "artifact-menu-version", {t!("v{version}", version = version.to_string())} }
            }
            span { class: "ml-auto flex flex-shrink-0 items-center gap-2 pl-3 text-fg-faint",
                if published {
                    span { class: "flex text-fg-muted", "data-testid": "artifact-menu-published",
                        Icon { icon: SHARE_2, size: 12.0 }
                        span { class: "sr-only", {t!("Published")} }
                    }
                }
                {age}
            }
        }
    }
}

fn open_link_in_default_browser(app: &ArtifactsApp, url: &str) {
    drop(app.ask(OpenExternal {
        url: url.to_owned(),
    }));
}

/// A row of the chip's menu, before it is sorted.
struct MenuRow {
    sort_time: String,
    item: LinkListItem,
}

struct RowText<'row> {
    url: Option<&'row str>,
    platform_id: Option<&'static str>,
    name: &'row str,
    copy: Option<&'row LocalArtifactSummary>,
    time: &'row str,
}

fn row_content(clock: &LocalTime, row: &RowText<'_>) -> Element {
    let url = row.url.map(str::to_owned);
    let platform_id = row.platform_id.map(str::to_owned);
    let version = row.copy.and_then(|copy| copy.latest_version);
    let published = row.copy.is_some_and(|copy| copy.published.is_some());
    let age = clock.format_time_ago(row.time);
    rsx! {
        span { class: "flex text-fg-muted",
            ArtifactSourceIcon { url, platform_id }
        }
        ArtifactRowText { name: row.name, version, published, age }
    }
}

/// The artifacts of a task as a pill on its card: the first one's name, and a menu when there are more.
#[component]
pub fn ArtifactsCardChip(task: Shared<Task>, #[props(into)] test_id: String) -> Element {
    let app = use_artifacts_app();
    let mut menu_open = use_signal(|| false);
    let anchor = use_element_ref();
    let account_names = use_artifact_account_names(&task.artifacts);
    // The ages are those of the last time the board sent the task, as in the original.
    let (names, lone_link_url, menu_items) = use_memo_with((task.clone(), account_names), {
        let app = app.clone();
        move |(task, account_names)| {
            let (task_id, links) = (&task.id, &task.artifacts);
            let clock = app.elsewhere.local_time();
            let name_of = account_names
                .as_ref()
                .map(|names| move |account_id: &str| names.get(account_id));
            let link_items = list_artifacts(links, name_of.as_ref().map(|name_of| name_of as _));
            let pairs = paired(links, local_of(task));
            let own = pairs.own_cards.iter().map(|artifact| {
                let (app, task_id, artifact_id) =
                    (app.clone(), task_id.clone(), artifact.id.clone());
                MenuRow {
                    sort_time: artifact.updated_at.clone(),
                    item: LinkListItem {
                        url: format!("artifact:{}", artifact.id),
                        tip_label: None,
                        onselect: Some(Callback::new(move |()| {
                            open_artifacts_view(&app, &task_id, Some(&artifact_id));
                        })),
                        content: row_content(
                            &clock,
                            &RowText {
                                url: artifact.original_url.as_deref(),
                                platform_id: None,
                                name: &artifact.name,
                                copy: Some(artifact),
                                time: &artifact.updated_at,
                            },
                        ),
                        data_attributes: vec![("data-artifact-id", artifact.id.clone())],
                    },
                }
            });
            let links = link_items.iter().map(|link| {
                let url = &link.artifact.url;
                let copy = pairs.copy_by_link.get(url).copied();
                let time = copy.map_or(&link.artifact.added_at, |copy| &copy.updated_at);
                let (app, opens) = (app.clone(), url.clone());
                MenuRow {
                    sort_time: time.clone(),
                    item: LinkListItem {
                        url: url.clone(),
                        tip_label: None,
                        onselect: Some(Callback::new(move |()| {
                            open_link_in_default_browser(&app, &opens)
                        })),
                        content: row_content(
                            &clock,
                            &RowText {
                                url: Some(url),
                                platform_id: link.platform_id,
                                name: &link.name,
                                copy,
                                time,
                            },
                        ),
                        data_attributes: vec![("data-artifact-url", url.clone())],
                    },
                }
            });
            let mut rows: Vec<MenuRow> = own.chain(links).collect();
            rows.sort_by(|left, right| right.sort_time.cmp(&left.sort_time));
            let own_names = pairs.own_cards.iter().map(|artifact| artifact.name.clone());
            let names: Vec<String> = own_names
                .chain(link_items.iter().map(|item| item.name.clone()))
                .collect();
            let lone_link = link_items
                .first()
                .filter(|_| names.len() == 1 && pairs.own_cards.is_empty());
            let lone_link_url = lone_link.map(|link| link.artifact.url.clone());
            let items: Vec<LinkListItem> = rows.into_iter().map(|row| row.item).collect();
            (names, lone_link_url, items)
        }
    });
    let edit = use_callback({
        let (app, task_id) = (app.clone(), task.id.clone());
        move |()| open_artifacts_view(&app, &task_id, None)
    });
    let count = names.len();
    let Some(first_name) = names.into_iter().next() else {
        return VNode::empty();
    };
    let chip_tip = if count > 1 {
        t!(
            "{count, plural, one {# artifact} other {# artifacts}}",
            count = count
        )
    } else if lone_link_url.is_some() {
        String::new()
    } else {
        t!("Show artifacts")
    };
    let is_open = menu_open();
    let class = if is_open {
        format!("w-full min-w-0 transition-colors {CARD_PRESSED_CLASS}")
    } else {
        format!("w-full min-w-0 transition-colors {CARD_REST_CLASS}")
    };
    let onclick = use_callback(move |event: MouseEvent| {
        page::stop(&event);
        if count > 1 {
            menu_open.toggle();
        } else if let Some(url) = &lone_link_url {
            open_link_in_default_browser(&app, url);
        } else {
            let only = only_artifact_id(&task.artifacts, local_of(&task));
            open_artifacts_view(&app, &task.id, only.as_deref());
        }
    });
    let keep = anchor.clone();
    let chip_test_id = test_id.clone();
    rsx! {
        span { onmounted: move |event| keep.keep(&event), class: CARD_SLOT_CLASS,
            Tooltip {
                label: chip_tip,
                enabled: !is_open,
                draw: move |tip: Vec<Attribute>| rsx! {
                    Pill {
                        shape: PillShape::Square,
                        size: PillSize::Card,
                        onclick: move |event| onclick.call(event),
                        "aria-expanded": (count > 1).then(|| is_open.to_string()),
                        "aria-haspopup": (count > 1).then_some("menu"),
                        class: class.clone(),
                        "data-testid": chip_test_id.clone(),
                        "data-artifact-count": "{count}",
                        attributes: tip,
                        Icon { icon: WALLPAPER, size: 13.0, class: "flex-shrink-0" }
                        span { class: "min-w-0 truncate", {first_name.clone()} }
                        if count > 1 {
                            StackChevron {}
                        }
                    }
                },
            }
            if count > 1 {
                LinkListMenu {
                    open: is_open,
                    onclose: move |()| menu_open.set(false),
                    anchor,
                    items: menu_items,
                    edit_item: LinkListEditItem {
                        icon: rsx! {
                            Icon { icon: WALLPAPER, size: 14.0 }
                        },
                        label: rsx! {
                            {t!("Edit artifacts")}
                        },
                        onselect: edit,
                    },
                    wide: true,
                    test_id: "{test_id}-menu",
                }
            }
        }
    }
}
