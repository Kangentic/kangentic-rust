//! The toasts a Publish ends with.
//!
//! A page that lands where the person looks needs none, because the button there says so. Every window tells the
//! core which buttons it shows, and the end of a Publish says whether one was in sight. A failure always has a
//! toast, because the button cannot say why.

use std::cell::{Cell, RefCell};

use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::local_artifacts::publish_button_key;
use kangentic_shared_types::{
    ArtifactPublishEndedEvent, ArtifactPublishEndedEventOutcome, ArtifactPublishFailure, Number,
};
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastActionIcon};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Subscription;

use crate::app::ArtifactsApp;
use crate::messages::ShowPublishButtons;

/// The Publish buttons of this window, and how often each version has one.
#[derive(Default)]
pub(crate) struct ShownPublishButtons {
    counts: RefCell<IndexMap<String, usize>>,
    is_report_queued: Cell<bool>,
}

/// Tells the core this window's whole set, once the changes of the moment are over.
fn report_shown_buttons(app: &ArtifactsApp) {
    if app.publish_buttons().is_report_queued.replace(true) {
        return;
    }
    let this = app.clone();
    app.ids.spawn(Box::pin(async move {
        let buttons = this.publish_buttons();
        buttons.is_report_queued.set(false);
        let keys = buttons.counts.borrow().keys().cloned().collect();
        // A report that is lost only lets one toast through.
        drop(this.ask(ShowPublishButtons { keys }).await);
    }));
}

/// A Publish button is on screen for this version, until what comes back is dropped.
#[must_use = "dropping it says that the button is gone"]
pub fn show_publish_button(
    app: &ArtifactsApp,
    project_id: &str,
    task_id: &str,
    artifact_id: &str,
    version: Number,
) -> Subscription {
    let key = publish_button_key(project_id, task_id, artifact_id, version);
    let is_first = {
        let mut counts = app.publish_buttons().counts.borrow_mut();
        let count = counts.entry(key.clone()).or_default();
        *count += 1;
        *count == 1
    };
    if is_first {
        report_shown_buttons(app);
    }
    let app = app.clone();
    Subscription::new(move || {
        {
            let mut counts = app.publish_buttons().counts.borrow_mut();
            if let Some(count) = counts.get_mut(&key)
                && *count > 1
            {
                *count -= 1;
                return;
            }
            counts.shift_remove(&key);
        }
        report_shown_buttons(&app);
    })
}

fn failure_reason(failure: Option<ArtifactPublishFailure>) -> String {
    match failure {
        Some(ArtifactPublishFailure::AgentExited) => {
            t!("The Designer stopped before it published.")
        }
        Some(ArtifactPublishFailure::TimedOut) => t!("No link came back within 10 minutes."),
        Some(ArtifactPublishFailure::NotSaved) => {
            t!("The page was published, but its link could not be saved.")
        }
        Some(ArtifactPublishFailure::NoLink) | None => t!("The Designer finished without a link."),
    }
}

/// The task of the artifact, and its project when that is not the open one.
fn place_of(task_title: Option<&str>, project_name: Option<&str>) -> String {
    match (task_title, project_name) {
        (None, None) => t!("Its task was deleted."),
        (None, Some(project_name)) => {
            t!(
                "In {projectName}. Its task was deleted.",
                projectName = project_name
            )
        }
        (Some(task_title), None) => t!("\"{taskTitle}\"", taskTitle = task_title),
        (Some(task_title), Some(project_name)) => t!(
            "\"{taskTitle}\" in {projectName}",
            taskTitle = task_title,
            projectName = project_name
        ),
    }
}

/// What a toast of [`publish_ended_toast`] does.
pub struct PublishEndedToastOptions<OpenPage, Retry> {
    /// The project's name when it is not the open one.
    pub project_name: Option<String>,
    pub open_page: OpenPage,
    pub retry: Retry,
}

/// The toast for the end of a Publish, if there is one.
pub fn publish_ended_toast(
    event: &ArtifactPublishEndedEvent,
    button_on_screen: bool,
    options: PublishEndedToastOptions<impl Fn(&str) + 'static, impl Fn() + 'static>,
) -> Option<NewToast> {
    let artifact_name = &event.artifact_name;
    let title_tag = Some(t!("v{version}", version = event.version.to_string()));
    let place = place_of(event.task_title.as_deref(), options.project_name.as_deref());
    if event.outcome == ArtifactPublishEndedEventOutcome::Published {
        let url = event
            .url
            .clone()
            .filter(|url| !button_on_screen && !url.is_empty())?;
        let title = t!("Published {artifactName}", artifactName = artifact_name);
        return Some(NewToast {
            title_tag,
            on_open: Some(Callback::new(move || (options.open_page)(&url))),
            ..NewToast::timed(ToastVariant::Success, title, place)
        });
    }
    let reason = failure_reason(event.failure);
    let message = match event.task_title {
        None => reason,
        Some(_) => format!("{place}. {reason}"),
    };
    let retry = ToastAction {
        label: t!("Retry"),
        icon: Some(ToastActionIcon::Retry),
        tip: None,
        on_click: Callback::new(options.retry),
    };
    let title = t!(
        "Couldn't publish {artifactName}",
        artifactName = artifact_name
    );
    Some(NewToast {
        title_tag,
        ..NewToast::persistent(ToastVariant::Error, title, message, Some(retry))
    })
}

/// Asks for the same version again, and says why when that cannot be asked.
fn retry_publish(app: &ArtifactsApp, event: &ArtifactPublishEndedEvent) {
    let asked = app.local_artifacts.publish(
        &event.project_id,
        &event.task_id,
        &event.artifact_id,
        event.version,
    );
    let (this, artifact_name) = (app.clone(), event.artifact_name.clone());
    app.start(async move {
        if let Err(error) = asked.await {
            let title = t!(
                "Couldn't publish {artifactName}",
                artifactName = artifact_name
            );
            this.toast_failure(ToastVariant::Error, title, &error);
        }
    });
}

/// Shows the toast for a Publish that ended. The main window calls it once for each.
pub fn toast_publish_ended(app: &ArtifactsApp, event: &ArtifactPublishEndedEvent) {
    let projects = app.projects.get();
    let is_open = projects
        .current_project
        .as_ref()
        .is_some_and(|project| project.id == event.project_id);
    let mut others = projects.projects.iter().filter(|_| !is_open);
    let project_name = others
        .find(|project| project.id == event.project_id)
        .map(|project| project.name.clone());
    let (opens, retries, again) = (app.clone(), app.clone(), event.clone());
    let options = PublishEndedToastOptions {
        project_name,
        open_page: move |url: &str| {
            drop(opens.ask(OpenExternal {
                url: url.to_owned(),
            }))
        },
        retry: move || retry_publish(&retries, &again),
    };
    if let Some(toast) = publish_ended_toast(event, event.button_shown, options) {
        app.toasts.add_toast(toast);
    }
}
