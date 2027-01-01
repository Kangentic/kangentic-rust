use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    IssueLinkRefusal, ResolveIssueLinkResult, TaskIssueLink, TaskIssueLinkChanges,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::fields::field::{FIELD_CONTROL_CLASS, Field};
use kangentic_ui_common::issue_links::issue_links_focus::{
    has_issue_links_focus_request, take_issue_links_focus,
};
use kangentic_ui_common::marks::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_common::outside::{LinkOpener, use_outside};
use kangentic_ui_common::page::{self, Frame, WebEvent, click_modifiers, use_element_ref};
use kangentic_ui_hooks::ipc_error::describe_ipc_error;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{EXTERNAL_LINK, LOADER_CIRCLE, PLUS, X};
use kangentic_ui_kit::link::use_core;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;

use super::issue_link_draft::{IssueLinkEdit, preview_issue_links};
use super::pending_issue_lookups::track_issue_lookup;
use crate::messages::ResolveIssueLink;
use kangentic_ui_common::asking::{ask, go_on, use_life};

const ROW_BUTTON_CLASS: &str =
    "rounded p-1.5 text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-tertiary";

fn refusal_message(refusal: IssueLinkRefusal) -> String {
    match refusal {
        IssueLinkRefusal::Empty => {
            t!("Paste an issue's link, or type #n for an issue in this repository.")
        }
        IssueLinkRefusal::OwnPullRequest => {
            t!("That is this task's own pull request. It is on the card already.")
        }
        IssueLinkRefusal::NotAnIssue => t!(
            "Not an issue or pull request link from GitHub, GitLab, Bitbucket, Azure DevOps, Jira, Linear or Trello."
        ),
        IssueLinkRefusal::NoRemote => {
            t!(
                "This project has no GitHub or Azure DevOps remote to find #n in. Paste the issue's link."
            )
        }
        IssueLinkRefusal::NotFound => t!("That issue was not found."),
    }
}

/// The text a paste brings.
fn pasted_text(event: &ClipboardEvent) -> String {
    let event = event
        .web()
        .and_then(|event| event.dyn_into::<web_sys::ClipboardEvent>().ok());
    let data = event.and_then(|event| event.clipboard_data());
    data.and_then(|data| data.get_data("text").ok())
        .unwrap_or_default()
}

/// The issues of a task that is being edited. Nothing is saved here: `onchange` hears each change.
#[component]
pub fn IssuesField(
    #[props(into)] task_id: String,
    project_id: Option<String>,
    /// The saved ones.
    issue_links: Vec<TaskIssueLink>,
    changes: TaskIssueLinkChanges,
    onchange: EventHandler<IssueLinkEdit>,
) -> Element {
    let (core, outside) = (use_core(), use_outside());
    let opener = outside.use_link_opener(Some(&task_id));
    let root = use_element_ref();
    let mut adding = use_signal(|| false);
    let mut add_text = use_signal(String::new);
    let mut add_error = use_signal(|| None::<String>);
    let mut resolving = use_signal(|| false);
    // Escape takes the field away, and its last blur must not look the text up.
    let is_discarded = use_hook(|| Rc::new(Cell::new(false)));
    // The input of an opened field takes the focus once. The first issue, and the last one that goes, make a new
    // input, and in the original that one has no focus either.
    let takes_focus = use_hook(|| Rc::new(Cell::new(false)));
    let life = use_life();
    let shown = preview_issue_links(&issue_links, &changes);

    let open_add = use_callback({
        let takes_focus = Rc::clone(&takes_focus);
        move |()| {
            if !adding() {
                takes_focus.set(true);
                adding.set(true);
            }
        }
    });
    use_effect_on(task_id.clone(), {
        let root = root.clone();
        move |task_id| {
            if !has_issue_links_focus_request(task_id) {
                return None;
            }
            let task_id = task_id.clone();
            Frame::new(move || {
                if !take_issue_links_focus(&task_id) {
                    return;
                }
                if let Some(root) = root.get() {
                    let options = web_sys::ScrollIntoViewOptions::new();
                    options.set_block(web_sys::ScrollLogicalPosition::Center);
                    root.scroll_into_view_with_scroll_into_view_options(&options);
                }
                open_add.call(());
            })
        }
    });

    let mut close_add = move || {
        adding.set(false);
        add_text.set(String::new());
        add_error.set(None);
    };
    // Looks a text up and adds the issue. `true` closes the field once the issue is there.
    let link_issue = use_callback({
        let (saved, life) = (issue_links.clone(), life.clone());
        let (task_id, project_id) = (task_id.clone(), project_id.clone());
        move |(text, closes): (String, bool)| {
            if resolving() {
                return;
            }
            resolving.set(true);
            let (core, outside, saved) = (core.clone(), outside.clone(), saved.clone());
            let message = ResolveIssueLink {
                text,
                project_id: project_id.clone(),
                task_id: Some(task_id.clone()),
            };
            let (looks_up, waits) = (life.clone(), life.clone());
            let lookup = go_on(async move {
                let answer = ask(&core, message).await;
                if let Err(error) = &answer {
                    outside.report_renderer_failure("issue_links", "resolve", error);
                }
                if looks_up.is_over() {
                    return None;
                }
                let found = match answer {
                    Ok(ResolveIssueLinkResult::Ok { link, .. }) => {
                        onchange.call(IssueLinkEdit::Add {
                            link: link.clone(),
                            saved,
                        });
                        add_text.set(String::new());
                        add_error.set(None);
                        Some(link)
                    }
                    Ok(ResolveIssueLinkResult::Failed { refusal, .. }) => {
                        add_error.set(Some(refusal_message(refusal)));
                        None
                    }
                    Err(error) => {
                        let reason = describe_ipc_error(&error, None);
                        add_error.set(Some(t!("Couldn't look up the issue. {0}", 0 = reason)));
                        None
                    }
                };
                resolving.set(false);
                found
            });
            let lookup = track_issue_lookup(&task_id, lookup);
            if closes {
                spawn_forever(async move {
                    if lookup.await.is_some() && !waits.is_over() {
                        adding.set(false);
                    }
                });
            }
        }
    });
    let has_text = move || !js::trim(&add_text.peek()).is_empty();

    let keydown = {
        let is_discarded = Rc::clone(&is_discarded);
        move |event: KeyboardEvent| match event.key() {
            Key::Escape => {
                event.prevent_default();
                page::stop(&event);
                is_discarded.set(true);
                close_add();
            }
            Key::Enter => {
                event.prevent_default();
                page::stop(&event);
                if has_text() {
                    link_issue.call((add_text(), false));
                }
            }
            _ => {}
        }
    };
    let paste = move |event: ClipboardEvent| {
        let pasted = pasted_text(&event);
        let trimmed = js::trim(&pasted);
        if has_text() || trimmed.is_empty() {
            return;
        }
        event.prevent_default();
        add_text.set(trimmed.to_owned());
        link_issue.call((pasted, false));
    };
    let blur = {
        let is_discarded = Rc::clone(&is_discarded);
        move |_| {
            if is_discarded.get() || resolving() {
                return;
            }
            if has_text() {
                link_issue.call((add_text(), true));
            } else {
                close_add();
            }
        }
    };
    let has_links = !shown.is_empty();
    let list = rsx! {
        div { class: "flex flex-col gap-1",
            for link in shown {
                IssueLinkRow {
                    key: "{link.url}",
                    onremove: {
                        let (url, saved) = (link.url.clone(), issue_links.clone());
                        move |()| onchange.call(IssueLinkEdit::Remove { url: url.clone(), saved: saved.clone() })
                    },
                    link,
                    opener: opener.clone(),
                }
            }
            if adding() {
                div { class: "relative",
                    input {
                        onmounted: move |event| {
                            if !takes_focus.replace(false) {
                                return;
                            }
                            is_discarded.set(false);
                            if let Some(input) = page::mounted(&event) {
                                page::focus(&input);
                            }
                        },
                        r#type: "text",
                        value: add_text(),
                        placeholder: t!("Paste an issue link, or type #n"),
                        oninput: move |event| {
                            add_text.set(event.value());
                            if add_error.peek().is_some() {
                                add_error.set(None);
                            }
                        },
                        onkeydown: keydown,
                        onpaste: paste,
                        onfocusout: blur,
                        // As React writes it, and by this name, as in `EditAutomationDialog`.
                        "readOnly": resolving().then_some(""),
                        "aria-label": t!("Link an issue"),
                        "aria-busy": "{resolving}",
                        class: "{FIELD_CONTROL_CLASS} pr-8",
                        "data-testid": "issue-link-add-input",
                    }
                    if resolving() {
                        Icon {
                            icon: LOADER_CIRCLE,
                            size: 14.0,
                            class: "absolute right-2.5 top-1/2 -translate-y-1/2 animate-spin text-fg-faint",
                            "aria-hidden": "true",
                            "data-testid": "issue-link-resolving",
                        }
                    }
                }
            } else {
                button {
                    r#type: "button",
                    onclick: move |_| open_add.call(()),
                    class: "flex h-[34px] w-full items-center justify-center gap-1.5 rounded border border-dashed border-edge/70 text-xs text-fg-muted transition-colors hover:border-edge hover:text-fg-tertiary",
                    "data-testid": "issue-link-add",
                    Icon { icon: PLUS, size: 13.0 }
                    {t!("Link issue")}
                }
            }
        }
    };
    rsx! {
        div {
            onmounted: move |event| root.keep(&event),
            "data-testid": "issues-field",
            if has_links {
                Field {
                    label: rsx! {
                        {t!("Issues")}
                    },
                    {list}
                }
            } else {
                {list}
            }
            if let Some(error) = add_error() {
                p { class: "mt-1 text-xs text-danger", "data-testid": "issue-link-error", {error} }
            }
        }
    }
}

#[component]
fn IssueLinkRow(link: TaskIssueLink, opener: LinkOpener, onremove: EventHandler<()>) -> Element {
    let title = link.title.clone().filter(|title| !title.is_empty());
    let tip = link
        .title
        .clone()
        .unwrap_or_else(|| link.display_id.clone());
    let open_label = t!(
        "Open issue {displayId}",
        displayId = link.display_id.as_str()
    );
    let (url, open) = (link.url.clone(), opener.open);
    rsx! {
        div {
            class: "grid grid-cols-[16px_minmax(0,1fr)_auto_auto] items-center gap-x-2.5 rounded-md bg-surface-hover/40 py-2 pl-3 pr-1",
            "data-testid": "issue-link-row",
            "data-issue-url": link.url.clone(),
            span { class: "flex text-fg-muted",
                ArtifactPlatformLogo { platform_id: link.tracker.as_str().to_owned(), size: 16.0 }
            }
            div { class: "flex min-w-0 items-baseline gap-2",
                span {
                    class: "shrink-0 text-sm font-medium text-fg",
                    "data-testid": "issue-link-id",
                    {link.display_id.clone()}
                }
                if let Some(title) = title {
                    span {
                        class: "min-w-0 truncate text-sm text-fg-muted",
                        "data-testid": "issue-link-title",
                        {title}
                    }
                } else {
                    span {
                        class: "min-w-0 truncate text-xs text-fg-faint",
                        "data-testid": "issue-link-title-pending",
                        {t!("Title not looked up yet")}
                    }
                }
            }
            Tooltip {
                label: tip,
                destination: link.url.clone(),
                rows: opener.rows,
                describe: false,
                draw: move |tip: Vec<Attribute>| {
                    let url = url.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |event| open.call((url.clone(), click_modifiers(&event))),
                            "aria-label": open_label.clone(),
                            class: ROW_BUTTON_CLASS,
                            "data-testid": "issue-link-open",
                            ..tip,
                            Icon { icon: EXTERNAL_LINK, size: 14.0 }
                        }
                    }
                },
            }
            Tooltip {
                label: t!("Remove issue"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onremove.call(()),
                        "aria-label": t!("Remove issue"),
                        class: ROW_BUTTON_CLASS,
                        "data-testid": "issue-link-remove",
                        ..tip,
                        Icon { icon: X, size: 14.0 }
                    }
                },
            }
        }
    }
}
