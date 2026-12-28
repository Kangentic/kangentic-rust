//! When the app tells of a new version: `lib/update-notices.ts`.

use std::cmp::Ordering;

use kangentic_shared_domain::release::compare_versions;
use kangentic_shared_types::UpdatePhase;
use serde::Serialize;

/// Whether the app opens on the Updates page: the version changed since the user last saw the page.
/// `app_version` is `None` while it is not known.
#[must_use]
pub fn lands_on_updates(app_version: Option<&str>, last_seen_version: &str) -> bool {
    app_version.is_some_and(|version| version != last_seen_version)
}

/// The version after which a release counts as new. A downgrade makes none new.
#[must_use]
pub fn new_since_version(previous_version: Option<&str>, running_version: &str) -> String {
    match previous_version {
        Some(previous)
            if !previous.is_empty()
                && !running_version.is_empty()
                && compare_versions(previous, running_version) == Ordering::Less =>
        {
            previous.to_owned()
        }
        _ => running_version.to_owned(),
    }
}

/// What is known when an update arrives.
#[derive(Debug, Clone, Copy)]
pub struct NewUpdateToastState<'a> {
    pub config_loading: bool,
    /// `None` for a phase this version does not know.
    pub phase: Option<UpdatePhase>,
    pub pending_version: Option<&'a str>,
    pub last_seen_release_notes_version: &'a str,
    pub page_open: bool,
    /// The app opened on the Updates page, and nobody went elsewhere yet.
    pub landing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NewUpdateToast {
    None,
    /// The page shows the version already, so it only counts as seen.
    Record,
    Toast,
}

#[must_use]
pub fn new_update_toast_decision(state: NewUpdateToastState<'_>) -> NewUpdateToast {
    let is_downloaded = matches!(state.phase, Some(UpdatePhase::Ready | UpdatePhase::Waiting));
    match state.pending_version {
        Some(version)
            if !state.config_loading
                && !state.landing
                && is_downloaded
                && !version.is_empty()
                && version != state.last_seen_release_notes_version =>
        {
            if state.page_open {
                NewUpdateToast::Record
            } else {
                NewUpdateToast::Toast
            }
        }
        _ => NewUpdateToast::None,
    }
}
