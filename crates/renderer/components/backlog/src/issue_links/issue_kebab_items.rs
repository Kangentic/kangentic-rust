use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::TaskIssueLink;
use kangentic_ui_common::controls::kebab_menu::KebabMenuItem;
use kangentic_ui_common::issue_links::issue_chip::IssueRowContent;
use kangentic_ui_common::marks::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_common::outside::{LinkOpener, use_outside};
use kangentic_ui_common::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, use_popover_position,
};
use kangentic_ui_common::page::{click_modifiers, use_element_ref};
use kangentic_ui_common::pickers::link_list_menu::LINK_ROW_LAYOUT_CLASS;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_LEFT, CHEVRON_RIGHT, LINK, LIST_TODO};

/// What a task's menu says about its issues: one to open, or a menu of them.
#[component]
pub fn IssueKebabItems(
    #[props(into)] task_id: String,
    issue_links: Vec<TaskIssueLink>,
    close: Callback<()>,
    onlinkissue: Option<EventHandler<()>>,
) -> Element {
    let opener = use_outside().use_link_opener(Some(&task_id));
    // It stays while there is only one issue and no flyout.
    let open = use_signal(|| false);
    let link_item = onlinkissue.map(|onlinkissue| {
        rsx! {
            KebabMenuItem {
                icon: rsx! {
                    Icon { icon: LINK, size: 14.0 }
                },
                label: t!("Link issue..."),
                onclick: move |_| {
                    close.call(());
                    onlinkissue.call(());
                },
                test_id: "kebab-link-issue",
            }
        }
    });
    let issues = match issue_links.as_slice() {
        [] => None,
        [only] => {
            let url = only.url.clone();
            Some(rsx! {
                KebabMenuItem {
                    icon: rsx! {
                        ArtifactPlatformLogo { platform_id: only.tracker.as_str().to_owned(), size: 14.0 }
                    },
                    label: t!("Open issue {displayId}", displayId = only.display_id.as_str()),
                    onclick: move |event| {
                        close.call(());
                        opener.open.call((url.clone(), click_modifiers(&event)));
                    },
                    test_id: "kebab-open-issue",
                }
            })
        }
        _ => Some(rsx! {
            IssuesFlyout { issue_links, opener, close, open }
        }),
    };
    rsx! {
        {link_item}
        {issues}
    }
}

#[component]
fn IssuesFlyout(
    issue_links: Vec<TaskIssueLink>,
    opener: LinkOpener,
    close: Callback<()>,
    mut open: Signal<bool>,
) -> Element {
    let trigger = use_element_ref();
    let flyout = use_element_ref();
    let options = PopoverOptions {
        mode: PopoverMode::Flyout,
        ..PopoverOptions::default()
    };
    let placement = use_popover_position(&trigger, &flyout, open(), options);
    let is_left = placement.horizontal == PopoverHorizontal::Left;
    let pressed = if open() {
        "bg-surface-hover text-fg"
    } else {
        ""
    };
    let open_link = opener.open;
    rsx! {
        div {
            onmounted: move |event| trigger.keep(&event),
            class: "relative",
            onmouseenter: move |_| open.set(true),
            onmouseleave: move |_| open.set(false),
            button {
                onclick: move |_| open.toggle(),
                class: "w-full text-left px-3 py-1.5 text-xs text-fg-tertiary hover:bg-surface-hover hover:text-fg transition-colors flex items-center gap-2 {pressed}",
                "aria-expanded": "{open}",
                "data-testid": "kebab-issues-button",
                Icon { icon: LIST_TODO, size: 14.0 }
                span { class: "flex-1", {t!("Issues")} }
                Icon { icon: if is_left { CHEVRON_LEFT } else { CHEVRON_RIGHT }, size: 14.0 }
            }
            if open() {
                div {
                    onmounted: move |event| flyout.keep(&event),
                    transform_origin: if is_left { "right center" } else { "left center" },
                    class: "absolute z-50 flex max-h-[256px] w-[260px] flex-col overflow-y-auto rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl overlay-popover-in",
                    "data-testid": "kebab-issues-flyout",
                    for link in issue_links {
                        button {
                            key: "{link.url}",
                            onclick: {
                                let url = link.url.clone();
                                move |event: MouseEvent| {
                                    close.call(());
                                    open_link.call((url.clone(), click_modifiers(&event)));
                                }
                            },
                            class: LINK_ROW_LAYOUT_CLASS,
                            "data-issue-url": link.url.clone(),
                            IssueRowContent { link: link.clone() }
                        }
                    }
                }
            }
        }
    }
}
