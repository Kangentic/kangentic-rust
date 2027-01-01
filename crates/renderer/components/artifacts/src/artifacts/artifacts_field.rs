use std::collections::HashSet;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::platforms::{
    artifact_key, artifact_name_from_url, artifact_short_link,
};
use kangentic_shared_content::artifacts::task_artifacts::{
    ArtifactListItem, MAX_TASK_ARTIFACTS, list_artifacts,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{TaskArtifact, TaskArtifactChanges};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::fields::field::{FIELD_CONTROL_CLASS, Field};
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::marks::vendor_mark::ArtifactPlatformLogo;
use kangentic_ui_common::outside::{LinkOpener, use_outside};
use kangentic_ui_common::page::{self, WebEvent};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{PENCIL, PLUS, X};
use wasm_bindgen::JsCast;

use super::artifact_draft::{
    draft_add_artifact, draft_name_of, draft_remove_artifact, draft_rename_artifact, links_to_add,
    preview_artifacts,
};
use super::use_artifact_account_names::use_artifact_account_names;
use crate::app::use_artifacts_app;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Renaming {
    url: String,
    /// What Escape puts back.
    name_before: String,
}

/// Puts the keyboard in a field that was just drawn.
fn focus_new(event: &MountedEvent) {
    if let Some(element) = page::mounted(event) {
        page::focus(&element);
    }
}

fn pasted_text(event: &ClipboardEvent) -> String {
    let event = event
        .web()
        .and_then(|event| event.dyn_into::<web_sys::ClipboardEvent>().ok());
    let data = event.and_then(|event| event.clipboard_data());
    data.and_then(|data| data.get_data("text").ok())
        .unwrap_or_default()
}

/// The links of a task in its edit form. It changes a draft, which the form saves.
#[component]
pub fn ArtifactsField(
    task_id: String,
    artifacts: Vec<TaskArtifact>,
    changes: TaskArtifactChanges,
    onchange: EventHandler<TaskArtifactChanges>,
) -> Element {
    let opener = use_outside().use_link_opener(Some(&task_id));
    let mut adding = use_signal(|| false);
    let mut add_text = use_signal(String::new);
    let mut add_error = use_signal(|| None::<String>);
    let renaming = use_signal(|| None::<Renaming>);
    // Escape takes the field away, and its blur may not add what was typed.
    let mut add_discarded = use_hook(|| CopyValue::new(false));
    // The add field is made again when the first link puts it in the labeled frame. It takes the keyboard only when it
    // was asked for, as in the original.
    let mut add_wants_focus = use_hook(|| CopyValue::new(false));
    let shown = preview_artifacts(&artifacts, &changes);
    let account_names = use_artifact_account_names(&shown);
    let name_of = account_names.map(|names| move |account_id: &str| names.get(account_id));
    let items = list_artifacts(&shown, name_of.as_ref().map(|name_of| name_of as _));
    let is_full = shown.len() >= MAX_TASK_ARTIFACTS;

    let add_links = use_callback({
        let changes = changes.clone();
        move |text: String| -> bool {
            let links = links_to_add(&text);
            if links.is_empty() {
                add_error.set(Some(t!(
                    "That is not a link. Paste one that starts with http or https."
                )));
                return false;
            }
            let shown_keys: HashSet<String> = shown
                .iter()
                .map(|artifact| artifact_key(&artifact.url))
                .collect();
            let new_keys: HashSet<String> = links
                .iter()
                .map(|link| artifact_key(link))
                .filter(|key| !shown_keys.contains(key))
                .collect();
            if shown.len() + new_keys.len() > MAX_TASK_ARTIFACTS {
                add_error.set(Some(t!(
                    "A task keeps at most {limit} artifacts. Remove one to add another.",
                    limit = MAX_TASK_ARTIFACTS
                )));
                return false;
            }
            let next = links.iter().fold(changes.clone(), |next, link| {
                draft_add_artifact(&next, link)
            });
            onchange.call(next);
            add_text.set(String::new());
            add_error.set(None);
            true
        }
    });
    let mut close_add = move || {
        adding.set(false);
        add_text.set(String::new());
        add_error.set(None);
    };
    let is_blank = move || js::trim(&add_text.peek()).is_empty();
    let row_keys = unique_keys(items.iter().map(|item| item.artifact.url.as_str()));
    let list = rsx! {
        div { class: "flex flex-col gap-1",
            for (row_key , item) in row_keys.into_iter().zip(items.iter().cloned()) {
                ArtifactRow {
                    key: "{row_key}",
                    item,
                    opener: opener.clone(),
                    artifacts: artifacts.clone(),
                    changes: changes.clone(),
                    onchange,
                    renaming,
                }
            }
            if adding() {
                input {
                    onmounted: move |event| {
                        if add_wants_focus() {
                            add_wants_focus.set(false);
                            focus_new(&event);
                        }
                    },
                    r#type: "url",
                    value: "{add_text}",
                    placeholder: t!("Paste a link to add an artifact"),
                    oninput: move |event| {
                        add_text.set(event.value());
                        if add_error.peek().is_some() {
                            add_error.set(None);
                        }
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        match event.key() {
                            Key::Escape => {
                                event.prevent_default();
                                page::stop(&event);
                                add_discarded.set(true);
                                close_add();
                            }
                            Key::Enter => {
                                event.prevent_default();
                                page::stop(&event);
                                if !is_blank() {
                                    add_links.call(add_text());
                                }
                            }
                            _ => {}
                        }
                    },
                    onpaste: move |event: ClipboardEvent| {
                        let pasted = pasted_text(&event);
                        if is_blank() && !links_to_add(&pasted).is_empty() {
                            event.prevent_default();
                            add_links.call(pasted);
                        }
                    },
                    onfocusout: move |_| {
                        if add_discarded() {
                            return;
                        }
                        if is_blank() {
                            close_add();
                        } else if add_links.call(add_text()) {
                            adding.set(false);
                        }
                    },
                    "aria-label": t!("Add an artifact link"),
                    class: FIELD_CONTROL_CLASS,
                    "data-testid": "artifact-add-input",
                }
            } else {
                button {
                    r#type: "button",
                    onclick: move |_| {
                        add_discarded.set(false);
                        add_wants_focus.set(true);
                        adding.set(true);
                    },
                    disabled: is_full,
                    class: "flex h-[34px] w-full items-center justify-center gap-1.5 rounded border border-dashed border-edge/70 text-xs text-fg-muted transition-colors hover:border-edge hover:text-fg-tertiary disabled:cursor-default disabled:opacity-50 disabled:hover:border-edge/70 disabled:hover:text-fg-muted",
                    "data-testid": "artifact-add",
                    Icon { icon: PLUS, size: 13.0 }
                    {t!("Add artifact")}
                }
            }
        }
    };
    let error = add_error();
    rsx! {
        div { "data-testid": "artifacts-field",
            if items.is_empty() {
                {list}
                if let Some(error) = error {
                    p { class: "mt-1 text-xs text-danger", {error} }
                }
            } else {
                Field {
                    label: rsx! {
                        {t!("Artifacts")}
                    },
                    error,
                    {list}
                }
            }
        }
    }
}

#[component]
fn ArtifactRow(
    item: ArtifactListItem,
    opener: LinkOpener,
    artifacts: Vec<TaskArtifact>,
    changes: TaskArtifactChanges,
    onchange: EventHandler<TaskArtifactChanges>,
    renaming: Signal<Option<Renaming>>,
) -> Element {
    let clock = use_artifacts_app().elsewhere.local_time();
    let url = item.artifact.url.clone();
    let short_link = artifact_short_link(&url);
    let is_renaming = renaming
        .read()
        .as_ref()
        .is_some_and(|renaming| renaming.url == url);
    let link_only = !is_renaming && item.name == short_link;
    let draft_name = draft_name_of(&changes, &url, item.artifact.name.as_deref());
    let link = {
        let (url, short_link) = (url.clone(), short_link.clone());
        let class = if link_only {
            "min-w-0 truncate text-left text-fg-muted hover:text-fg-tertiary hover:underline focus:outline-none focus-visible:underline self-start text-sm"
        } else {
            "min-w-0 truncate text-left text-fg-muted hover:text-fg-tertiary hover:underline focus:outline-none focus-visible:underline text-xs"
        };
        let open = opener.open;
        rsx! {
            Tooltip {
                label: item.tool.clone(),
                destination: url.clone(),
                rows: opener.rows,
                draw: move |tip: Vec<Attribute>| {
                    let url = url.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |event| open.call((url.clone(), page::click_modifiers(&event))),
                            class,
                            style: "max-width:100%",
                            "data-testid": "artifact-link",
                            ..tip,
                            {short_link.clone()}
                        }
                    }
                },
            }
        }
    };
    let has_account = item.account.is_some();
    let rename = {
        let (url, name_before) = (url.clone(), draft_name.clone());
        use_callback(move |()| {
            renaming.set((!is_renaming).then(|| Renaming {
                url: url.clone(),
                name_before: name_before.clone(),
            }));
        })
    };
    let rename_class = if is_renaming {
        "rounded p-1.5 text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-tertiary bg-surface-hover text-fg"
    } else {
        "rounded p-1.5 text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-tertiary"
    };
    let remove = {
        let (url, artifacts, changes) = (url.clone(), artifacts.clone(), changes.clone());
        use_callback(move |()| onchange.call(draft_remove_artifact(&changes, &url, &artifacts)))
    };
    let set_name = {
        let (url, artifacts, changes) = (url.clone(), artifacts, changes);
        use_callback(move |name: String| {
            onchange.call(draft_rename_artifact(&changes, &artifacts, &url, &name));
        })
    };
    rsx! {
        div {
            class: "grid grid-cols-[16px_minmax(0,1fr)_auto_auto] items-center gap-x-2.5 rounded-md bg-surface-hover/40 py-2 pl-3 pr-1",
            "data-testid": "artifact-row",
            "data-artifact-url": url.clone(),
            span { class: "flex text-fg-muted",
                ArtifactPlatformLogo { platform_id: item.platform_id.map(str::to_owned), size: 16.0 }
            }
            div { class: "flex min-w-0 flex-col gap-0.5",
                if is_renaming {
                    input {
                        onmounted: move |event| focus_new(&event),
                        r#type: "text",
                        value: draft_name,
                        placeholder: artifact_name_from_url(&url).unwrap_or(short_link),
                        oninput: move |event| set_name.call(event.value()),
                        onkeydown: move |event: KeyboardEvent| {
                            let key = event.key();
                            if key != Key::Enter && key != Key::Escape {
                                return;
                            }
                            event.prevent_default();
                            page::stop(&event);
                            let before = renaming.peek().clone();
                            if let Some(before) = before.filter(|_| key == Key::Escape) {
                                set_name.call(before.name_before);
                            }
                            renaming.set(None);
                        },
                        onfocusout: move |_| renaming.set(None),
                        "aria-label": t!("Artifact name"),
                        class: "h-7 min-w-0 rounded border border-accent bg-surface-control px-2 text-sm font-medium text-fg placeholder-fg-faint focus:outline-none",
                        "data-testid": "artifact-name-input",
                    }
                }
                if !is_renaming && !link_only {
                    span { class: "truncate text-sm font-medium text-fg", "data-testid": "artifact-name", {item.name} }
                }
                if link_only {
                    {link.clone()}
                }
                if !link_only || has_account {
                    div { class: "flex min-w-0 items-baseline gap-3 text-xs leading-4",
                        if let Some(account) = item.account {
                            span { class: "min-w-0 shrink truncate text-fg-faint", "data-testid": "artifact-row-account", {account.name} }
                            span { class: "shrink-0 whitespace-nowrap text-fg-faint", {clock.format_publish_time(account.published_at.as_str())} }
                        }
                        if !link_only {
                            {link}
                        }
                    }
                }
            }
            Tooltip {
                label: if is_renaming { String::new() } else { t!("Rename artifact") },
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onmousedown: move |event| event.prevent_default(),
                        onclick: move |_| rename.call(()),
                        "aria-label": t!("Rename artifact"),
                        "aria-pressed": is_renaming.to_string(),
                        class: rename_class,
                        "data-testid": "artifact-rename",
                        ..tip,
                        Icon { icon: PENCIL, size: 14.0 }
                    }
                },
            }
            Tooltip {
                label: t!("Remove artifact"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| remove.call(()),
                        "aria-label": t!("Remove artifact"),
                        class: "rounded p-1.5 text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-tertiary",
                        "data-testid": "artifact-remove",
                        ..tip,
                        Icon { icon: X, size: 14.0 }
                    }
                },
            }
        }
    }
}
