use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::TaskIssueLink;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::PENCIL;

use crate::Tooltip;
use crate::badges::link_pill_classes::{
    CARD_PRESSED_CLASS, CARD_REST_CLASS, CARD_SLOT_CLASS, METRIC_CLASS,
};
use crate::badges::pill::{Pill, PillShape, PillSize};
use crate::badges::stack_chevron::StackChevron;
use crate::controls::header_action_button::{HeaderActionButton, LinkTip, SizedIcon};
use crate::marks::vendor_mark::ArtifactPlatformLogo;
use crate::outside::use_outside;
use crate::page::{self, use_element_ref};
use crate::pickers::link_list_menu::{LinkListEditItem, LinkListItem, LinkListMenu};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueChipVariant {
    /// On a board card.
    Card,
    /// In the header of a task.
    Header,
    /// In a task's row of numbers.
    Metric,
}

fn title_of(link: &TaskIssueLink) -> Option<&str> {
    link.title.as_deref().filter(|title| !title.is_empty())
}

fn issue_tip_label(link: &TaskIssueLink) -> String {
    let id = &link.display_id;
    title_of(link).map_or_else(|| id.clone(), |title| format!("{id} {title}"))
}

/// An issue in a list: its tracker, its number and its title.
#[component]
pub fn IssueRowContent(link: TaskIssueLink) -> Element {
    let title = title_of(&link)
        .map(|title| format!(" {title}"))
        .unwrap_or_default();
    rsx! {
        span { class: "flex text-fg-muted",
            ArtifactPlatformLogo { platform_id: link.tracker.as_str().to_owned(), size: 14.0 }
        }
        span { class: "truncate",
            span { class: "text-fg-muted", {link.display_id.clone()} }
            {title}
        }
    }
}

/// The issues of a task. One opens at a click, and more open a list.
#[component]
pub fn IssueChip(
    #[props(into)] task_id: String,
    issue_links: Vec<TaskIssueLink>,
    variant: IssueChipVariant,
    onedit: Option<EventHandler<()>>,
    #[props(into)] test_id: String,
) -> Element {
    let opener = use_outside().use_link_opener(Some(&task_id));
    let mut menu_open = use_signal(|| false);
    let anchor = use_element_ref();
    let count = issue_links.len();
    let Some(first) = issue_links.first().cloned() else {
        return VNode::empty();
    };
    let only = (count == 1).then(|| first.clone());
    let count_label = t!(
        "{count, plural, one {# issue} other {# issues}}",
        count = count
    );
    let open_label = only.as_ref().map(|only| {
        t!(
            "Open issue {displayId}",
            displayId = only.display_id.as_str()
        )
    });
    let tip_text = only
        .as_ref()
        .map_or_else(|| count_label.clone(), issue_tip_label);
    let is_menu_open = menu_open();
    let expanded = only.is_none().then_some(is_menu_open);
    let rows = if only.is_some() {
        opener.rows.clone()
    } else {
        Vec::new()
    };
    let destination = only.as_ref().map(|only| only.url.clone());
    let open = opener.open;
    let press = use_callback({
        let url = destination.clone();
        move |event: MouseEvent| {
            page::stop(&event);
            match &url {
                Some(url) => open.call((url.clone(), page::click_modifiers(&event))),
                None => menu_open.toggle(),
            }
        }
    });
    let items = issue_links.iter().map(|link| LinkListItem {
        url: link.url.clone(),
        tip_label: Some(issue_tip_label(link)),
        onselect: None,
        content: rsx! {
            IssueRowContent { link: link.clone() }
        },
        data_attributes: vec![
            ("data-issue-url", link.url.clone()),
            ("data-issue-tracker", link.tracker.as_str().to_owned()),
        ],
    });
    let items: Vec<LinkListItem> = items.collect();
    let edit_item = onedit.map(|onedit| LinkListEditItem {
        icon: rsx! {
            Icon { icon: PENCIL, size: 14.0 }
        },
        label: rsx! {
            {t!("Edit issues")}
        },
        onselect: onedit,
    });
    let menu = only.is_none().then(|| {
        rsx! {
            LinkListMenu {
                open: is_menu_open,
                onclose: move |()| menu_open.set(false),
                anchor: anchor.clone(),
                items,
                opener,
                edit_item,
                test_id: "{test_id}-menu",
            }
        }
    });
    let tracker = first.tracker.as_str().to_owned();
    let keep = move |event: MountedEvent| anchor.keep(&event);
    match variant {
        IssueChipVariant::Header => rsx! {
            span { onmounted: keep, class: "relative flex flex-shrink-0",
                HeaderActionButton {
                    icon: SizedIcon::drawn(move |size| rsx! {
                        ArtifactPlatformLogo { platform_id: tracker.clone(), size }
                    }),
                    onclick: press,
                    active: is_menu_open,
                    expanded,
                    tip: tip_text,
                    link_tip: destination.map(|destination| LinkTip { rows, destination }),
                    tip_enabled: !is_menu_open,
                    aria_label: open_label.unwrap_or_else(|| t!("Issues")),
                    test_id,
                }
                {menu}
            }
        },
        IssueChipVariant::Metric => rsx! {
            span { onmounted: keep, class: "relative inline-flex",
                Tooltip {
                    label: tip_text,
                    destination,
                    rows,
                    enabled: !is_menu_open,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |event| press.call(event),
                            "aria-expanded": expanded.map(|expanded| expanded.to_string()),
                            "aria-label": open_label.clone().unwrap_or_else(|| t!("Issues")),
                            class: METRIC_CLASS,
                            "data-testid": test_id.clone(),
                            ..tip,
                            ArtifactPlatformLogo { platform_id: tracker.clone(), size: 14.0 }
                            if let Some(only) = &only {
                                span { class: "hidden @[1035px]:inline", {only.display_id.clone()} }
                            } else {
                                "{count}"
                            }
                        }
                    },
                }
                {menu}
            }
        },
        IssueChipVariant::Card => {
            let name = open_label.unwrap_or(count_label);
            let look = if is_menu_open {
                CARD_PRESSED_CLASS
            } else {
                CARD_REST_CLASS
            };
            let class = format!("w-full min-w-0 whitespace-nowrap transition-colors {look}");
            let shown = title_of(&first).unwrap_or(&first.display_id).to_owned();
            let is_only = only.is_some();
            rsx! {
                span { onmounted: keep, class: CARD_SLOT_CLASS,
                    Tooltip {
                        label: tip_text,
                        destination,
                        rows,
                        enabled: !is_menu_open,
                        trigger_name: name.clone(),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            Pill {
                                shape: PillShape::Square,
                                size: PillSize::Card,
                                onclick: press,
                                "aria-expanded": expanded.map(|expanded| expanded.to_string()),
                                "aria-haspopup": if !is_only { "menu" },
                                "aria-label": name.clone(),
                                class: class.clone(),
                                "data-testid": test_id.clone(),
                                "data-issue-count": "{count}",
                                "data-issue-tracker": tracker.clone(),
                                attributes: tip,
                                ArtifactPlatformLogo { platform_id: tracker.clone(), size: 13.0 }
                                span { class: "min-w-0 truncate", {shown.clone()} }
                                if !is_only {
                                    StackChevron {}
                                }
                            }
                        },
                    }
                    {menu}
                }
            }
        }
    }
}
