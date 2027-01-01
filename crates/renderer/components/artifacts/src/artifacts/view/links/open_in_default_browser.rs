//! A local artifact in the default browser, as a page with no message box.

use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::artifacts::local_artifacts::{
    latest_version, shown_pdf, version_revision,
};
use kangentic_shared_types::{LocalArtifact, ViewerVersionRef};
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_stores::Running;
use kangentic_ui_stores::window::ToastVariant;
use url::Url;

use crate::app::ArtifactsApp;
use crate::artifacts::view::artifacts_view_model::ORIGINAL;
use crate::messages::ArtifactUrls;

/// `url.searchParams.set(name, value)`
pub(in crate::artifacts::view) fn set_parameter(url: &mut Url, name: &str, value: &str) {
    let mut is_set = false;
    let mut parameters: Vec<(String, String)> = Vec::new();
    for (key, before) in url.query_pairs() {
        if key != name {
            parameters.push((key.into_owned(), before.into_owned()));
        } else if !std::mem::replace(&mut is_set, true) {
            parameters.push((name.to_owned(), value.to_owned()));
        }
    }
    if !is_set {
        parameters.push((name.to_owned(), value.to_owned()));
    }
    url.query_pairs_mut().clear().extend_pairs(parameters);
}

/// The address of one version, from the address of the viewer.
fn address_of(viewer_url: &str, artifact: &LocalArtifact, shown: &ViewerVersionRef) -> Option<Url> {
    let mut url = Url::parse(viewer_url).ok()?;
    let (name, saved_at) = match shown {
        ViewerVersionRef::Original(_) => ("original".to_owned(), None),
        ViewerVersionRef::Number(number) => {
            let version = artifact
                .versions
                .iter()
                .find(|entry| entry.number == *number);
            (
                number.to_string(),
                version.map(|version| version.saved_at.as_str()),
            )
        }
    };
    set_parameter(&mut url, "v", &name);
    let saved_at = saved_at.filter(|saved_at| !saved_at.is_empty());
    if let Some(revision) = saved_at.and_then(version_revision) {
        set_parameter(&mut url, "r", &revision);
    }
    if let Some(pdf) = shown_pdf(artifact, Some(shown)) {
        set_parameter(&mut url, "pdf", pdf);
    }
    Some(url)
}

/// What `new URL(text)` throws in the page. Node says only the end of it.
pub(in crate::artifacts::view) fn invalid_url() -> CaughtError {
    CaughtError {
        name: Some("TypeError".to_owned()),
        message: "Failed to construct 'URL': Invalid URL".to_owned(),
        ..CaughtError::default()
    }
}

/// Opens `version`, or without one the newest. `failed_title` is the toast's when it cannot.
pub fn open_in_default_browser(
    app: &ArtifactsApp,
    project_id: &str,
    task_id: &str,
    artifact: &LocalArtifact,
    failed_title: String,
    version: Option<ViewerVersionRef>,
) -> Running<()> {
    let newest = || latest_version(artifact).map(ViewerVersionRef::Number);
    let shown = version.or_else(newest).unwrap_or(ORIGINAL);
    let urls = app.ask(ArtifactUrls {
        task_id: task_id.to_owned(),
        artifact_id: artifact.id.clone(),
        project_id: project_id.to_owned(),
    });
    let (this, artifact) = (app.clone(), artifact.clone());
    app.start(async move {
        let opened = async {
            let viewer_url = urls.await?.viewer_url;
            let url = address_of(&viewer_url, &artifact, &shown).ok_or_else(invalid_url)?;
            this.ask(OpenExternal { url: url.into() }).await
        };
        if let Err(error) = opened.await {
            this.toast_failure(ToastVariant::Error, failed_title, &error);
        }
    })
}
