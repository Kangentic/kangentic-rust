use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::design_agent_choice::design_agent_choice;
use kangentic_shared_content::artifacts::local_artifacts::shown_pdf;
use kangentic_shared_types::{LocalArtifact, LocalArtifactPublished, ViewerVersionRef};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{LOADER_CIRCLE, SHARE_2};
use kangentic_ui_stores::accounts::artifact_account_name_for;
use kangentic_ui_stores::local_artifacts::artifact_send_key;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::use_effect_after_children;

use super::publish_button_state::{PublishButtonState, publish_button_state};
use crate::app::{ArtifactsApp, use_artifacts_app};
use crate::artifacts::publish_toasts::show_publish_button;
use crate::artifacts::version_tag::VersionTag;

/// Whether the chosen Design agent can publish.
#[must_use]
pub fn use_design_agent_publishes() -> bool {
    let app = use_artifacts_app();
    use_store(app.configs.store(), |state| {
        let Some(design_agent) = design_agent_choice(state.config.artifacts.as_ref()).agent else {
            return false;
        };
        let mut agents = state.agent_list.iter();
        agents.any(|entry| entry.name == design_agent && entry.publishes_artifacts == Some(true))
    })
}

/// What the tip of a published page says: from which account, or how long ago.
fn use_published_tip_label(
    published: Option<&LocalArtifactPublished>,
    with_version: bool,
) -> String {
    let app = use_artifacts_app();
    let account_id = published.and_then(|published| published.account_id.clone());
    let account = use_store(&app.accounts, move |state| {
        let account_id = account_id.as_ref()?;
        artifact_account_name_for(&state.cards, &state.removed_names, account_id).map(str::to_owned)
    });
    let Some(published) = published else {
        return String::new();
    };
    let version = published.version.to_string();
    if let Some(account) = account {
        return if with_version {
            t!(
                "Published v{version} from {account}",
                version = version,
                account = account
            )
        } else {
            t!("Published from {account}", account = account)
        };
    }
    let age = app
        .elsewhere
        .local_time()
        .format_time_ago(published.published_at.as_str());
    if with_version {
        t!("Published v{version} {age}", version = version, age = age)
    } else {
        t!("Published {age}", age = age)
    }
}

/// What the button shows for the version on screen, or nothing where there is no button.
#[must_use]
pub fn use_publish_button_state(
    project_id: &str,
    task_id: &str,
    artifact: &LocalArtifact,
    shown: Option<&ViewerVersionRef>,
) -> Option<PublishButtonState> {
    let app = use_artifacts_app();
    let can_publish = use_design_agent_publishes();
    let key = artifact_send_key(project_id, task_id, &artifact.id);
    let publishing_version = use_store(app.local_artifacts.store(), move |state| {
        state.publishing.get(&key).copied()
    });
    publish_button_state(
        can_publish,
        shown,
        shown_pdf(artifact, shown).is_some(),
        artifact.published.as_ref(),
        publishing_version,
    )
}

fn publish(
    app: &ArtifactsApp,
    project_id: &str,
    task_id: &str,
    artifact: &LocalArtifact,
    state: &PublishButtonState,
) {
    let asked = app
        .local_artifacts
        .publish(project_id, task_id, &artifact.id, state.version());
    let (this, name) = (app.clone(), artifact.name.clone());
    app.start(async move {
        if let Err(error) = asked.await {
            let title = t!("Couldn't publish {name}", name = name);
            this.toast_failure(ToastVariant::Error, title, &error);
        }
    });
}

/// Publishes the version on screen, or says that it is published.
#[component]
pub fn ArtifactPublishButton(
    project_id: String,
    task_id: String,
    artifact: LocalArtifact,
    shown: Option<ViewerVersionRef>,
    state: PublishButtonState,
) -> Element {
    let app = use_artifacts_app();
    let opener = use_outside().use_link_opener(Some(&task_id));
    let tip_label = use_published_tip_label(artifact.published.as_ref(), false);
    let shown_version = match shown {
        Some(ViewerVersionRef::Number(version)) => Some(version),
        _ => None,
    };
    let button = (
        project_id.clone(),
        task_id.clone(),
        artifact.id.clone(),
        shown_version,
    );
    // The original gathers the buttons of the moment and reports them after the effects of the whole view.
    use_effect_after_children(button, {
        let app = app.clone();
        move |(project_id, task_id, artifact_id, version)| {
            version
                .map(|version| show_publish_button(&app, project_id, task_id, artifact_id, version))
        }
    });
    let tag = t!("v{version}", version = state.version().to_string());
    match &state {
        PublishButtonState::Publishing { .. } => rsx! {
            span {
                class: "flex flex-shrink-0 items-center gap-1.5 whitespace-nowrap rounded px-2 py-1 text-xs transition-colors text-fg-tertiary",
                role: "status",
                "data-testid": "artifact-publish",
                "data-publish-state": "publishing",
                Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                {t!("Publishing")}
                VersionTag { {tag} }
            }
        },
        PublishButtonState::Published { url, .. } => {
            let (url, open) = (url.clone(), opener.open);
            rsx! {
                Tooltip {
                    label: tip_label,
                    rows: opener.rows,
                    draw: move |tip: Vec<Attribute>| {
                        let url = url.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |event| open.call((url.clone(), page::click_modifiers(&event))),
                                class: "flex flex-shrink-0 items-center gap-1.5 whitespace-nowrap rounded px-2 py-1 text-xs transition-colors text-fg-secondary hover:bg-surface-hover/50 hover:text-fg",
                                "data-testid": "artifact-publish",
                                "data-publish-state": "published",
                                ..tip,
                                Icon { icon: SHARE_2, size: 14.0 }
                                {t!("Published")}
                                VersionTag { {tag.clone()} }
                            }
                        }
                    },
                }
            }
        }
        PublishButtonState::Publish { .. } => rsx! {
            button {
                r#type: "button",
                onclick: move |_| publish(&app, &project_id, &task_id, &artifact, &state),
                class: "flex flex-shrink-0 items-center gap-1.5 whitespace-nowrap rounded px-2 py-1 text-xs transition-colors text-fg-tertiary hover:bg-surface-hover/50 hover:text-fg",
                "data-testid": "artifact-publish",
                "data-publish-state": "publish",
                Icon { icon: SHARE_2, size: 14.0 }
                {t!("Publish")}
                VersionTag { {tag} }
            }
        },
    }
}

/// Opens the published page from an artifact's card.
#[component]
pub fn PublishedShareButton(task_id: String, published: LocalArtifactPublished) -> Element {
    let opener = use_outside().use_link_opener(Some(&task_id));
    let tip_label = use_published_tip_label(Some(&published), true);
    let (url, open) = (published.url, opener.open);
    rsx! {
        Tooltip {
            label: tip_label,
            rows: opener.rows,
            draw: move |tip: Vec<Attribute>| {
                let url = url.clone();
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |event| {
                            page::stop(&event);
                            open.call((url.clone(), page::click_modifiers(&event)));
                        },
                        "aria-label": t!("Open the published page"),
                        class: "pointer-events-auto flex h-6 w-6 flex-shrink-0 items-center justify-center rounded text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg",
                        "data-testid": "artifact-card-published",
                        ..tip,
                        Icon { icon: SHARE_2, size: 14.0 }
                    }
                }
            },
        }
    }
}
