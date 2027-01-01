use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_ui_board::browser_page::BrowserPage;
use kangentic_ui_common::layout::centered_spinner::CenteredSpinner;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CIRCLE_ALERT;
use kangentic_ui_stores::local_artifacts::{ArtifactLinkCopyState, artifact_link_copy_key};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::focus_is_in_typing_surface;

use super::live_link_page::{LiveLinkPage, OnLivePageClosed};
use super::open_artifact_link::copy_artifact_link;
use crate::app::use_artifacts_app;
use crate::artifacts::view::designer_sign::{DesignerDots, DesignerEdge};
use crate::artifacts::view::floating_pill::{ArtifactPill, FloatingRow};
use crate::artifacts::view::overview::artifact_card::ArtifactSourceIcon;

/// How far the copy of a link is, as the views show it.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkCopy {
    Copying,
    Saved { artifact_id: String },
    Unopened { shows_live: bool },
    Failed(CaughtError),
}

impl From<&ArtifactLinkCopyState> for LinkCopy {
    fn from(copy: &ArtifactLinkCopyState) -> Self {
        match copy {
            ArtifactLinkCopyState::Copying { .. } => Self::Copying,
            ArtifactLinkCopyState::Saved { artifact_id } => Self::Saved {
                artifact_id: artifact_id.clone(),
            },
            ArtifactLinkCopyState::Unopened { shows_live } => Self::Unopened {
                shows_live: *shows_live,
            },
            ArtifactLinkCopyState::Failed { error } => Self::Failed(error.clone()),
        }
    }
}

/// A link that is being copied, whose copy failed, or whose page has to be opened by the person first.
#[component]
pub fn LinkOpeningView(
    project_id: String,
    task_id: String,
    url: String,
    name: String,
    copy: LinkCopy,
    onback: EventHandler<()>,
    agent_button: Element,
    /// Whether the Designer works. `None` while the view is hidden, where no sign is drawn.
    designer_sign: Option<bool>,
) -> Element {
    let app = use_artifacts_app();
    let root = use_element_ref();
    let focus_at_open = use_hook(|| Rc::new(RefCell::new(None::<web_sys::Element>)));
    use_effect_on(url.clone(), {
        let focus_at_open = Rc::clone(&focus_at_open);
        move |_| {
            focus_at_open.replace(page::focused());
        }
    });
    // The live page takes the keyboard only from where it was when the link opened, or from this view.
    let may_take_focus = use_callback({
        let root = root.clone();
        move |()| {
            if focus_is_in_typing_surface(&BrowserPage) {
                return false;
            }
            let Some(focused) = page::focused() else {
                return true;
            };
            focused.tag_name() == "BODY"
                || focus_at_open.borrow().as_ref() == Some(&focused)
                || root.contains(Some(&focused))
        }
    });
    let of = (project_id.clone(), task_id.clone(), url.clone());
    let onclosed = use_memo_with(of.clone(), {
        let app = app.clone();
        move |of| {
            let (app, (project_id, task_id, url)) = (app.clone(), of.clone());
            OnLivePageClosed::new(move || {
                let key = artifact_link_copy_key(&project_id, &task_id, &url);
                let copies = app.local_artifacts.get().link_copies.clone();
                if !matches!(
                    copies.get(&key),
                    Some(ArtifactLinkCopyState::Unopened { .. })
                ) {
                    return;
                }
                if app.sessions.get().artifacts_link.get(&task_id) == Some(&url) {
                    app.sessions
                        .set(|state| state.set_artifacts_link(&task_id, None));
                }
            })
        }
    });
    let onleave = {
        let (app, (project_id, task_id, url)) = (app.clone(), of.clone());
        move |moved: bool| {
            if moved {
                drop(copy_artifact_link(&app, &project_id, &task_id, &url, false));
            } else {
                app.sessions
                    .set(|state| state.set_artifacts_link(&task_id, None));
            }
        }
    };
    let shown = match copy {
        LinkCopy::Failed(error) => {
            let (project_id, task_id, url) = of;
            rsx! {
                div { class: "flex min-h-0 flex-1 flex-col items-center justify-center gap-3 p-6 text-center",
                    p {
                        class: "flex max-w-md items-start gap-2 text-sm text-fg",
                        role: "alert",
                        "data-testid": "artifact-link-failure",
                        Icon { icon: CIRCLE_ALERT, size: 16.0, class: "mt-0.5 flex-shrink-0 text-danger" }
                        span { class: "min-w-0 select-text", {ipc_failure_toast_fields(&error).message} }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| drop(copy_artifact_link(&app, &project_id, &task_id, &url, true)),
                        class: "rounded-md border border-edge bg-surface-raised px-3 py-1.5 text-xs text-fg-secondary transition-colors hover:bg-surface-hover",
                        "data-testid": "artifact-link-retry",
                        {t!("Try again")}
                    }
                }
            }
        }
        LinkCopy::Unopened { .. } => rsx! {
            LiveLinkPage {
                project_id,
                task_id,
                url: url.clone(),
                leave_tip: t!("Leave the live page"),
                may_take_focus,
                onleave,
                onclosed,
                designer_sign,
            }
        },
        LinkCopy::Copying | LinkCopy::Saved { .. } => rsx! {
            CenteredSpinner { test_id: "artifact-link-spinner", class: "min-h-0 flex-1" }
        },
    };
    let shown_url = url.clone();
    rsx! {
        div {
            onmounted: move |event| root.keep(&event),
            class: "relative flex min-h-0 flex-1 flex-col",
            "data-testid": "artifact-link-opening",
            "data-artifact-url": shown_url,
            // The dots lie over those of the whole view, which show here until a live page covers them.
            if let Some(working) = designer_sign {
                DesignerDots { working }
                DesignerEdge { working }
            }
            FloatingRow {
                left: rsx! {
                    ArtifactPill { onback,
                        span { class: "flex min-w-0 items-center gap-1.5 px-2 py-1 text-xs font-medium text-fg",
                            ArtifactSourceIcon { url }
                            span { class: "truncate", "data-testid": "artifact-link-opening-name", {name} }
                        }
                    }
                },
                right: agent_button,
            }
            {shown}
        }
    }
}
