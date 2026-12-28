//! The changes a person makes to a task's links before they save the task.

use kangentic_shared_content::artifacts::platforms::{
    artifact_key, find_links, parse_artifact_url,
};
use kangentic_shared_content::artifacts::task_artifacts::{ArtifactState, apply_artifact_changes};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    TaskArtifact, TaskArtifactChanges, TaskArtifactChangesRenameItem, TaskArtifactInput,
    TaskArtifactSource,
};

fn same_link(left: &str, right: &str) -> bool {
    artifact_key(left) == artifact_key(right)
}

fn adds(draft: &TaskArtifactChanges, url: &str) -> bool {
    draft
        .add
        .iter()
        .flatten()
        .any(|entry| same_link(&entry.url, url))
}

fn removes(draft: &TaskArtifactChanges, url: &str) -> bool {
    draft
        .remove
        .iter()
        .flatten()
        .any(|link| same_link(link, url))
}

/// The links as they will be once the draft is saved.
#[must_use]
pub fn preview_artifacts(saved: &[TaskArtifact], draft: &TaskArtifactChanges) -> Vec<TaskArtifact> {
    let state = ArtifactState {
        artifacts: saved.to_vec(),
        dismissed: Vec::new(),
    };
    let changes = TaskArtifactChanges {
        source: Some(TaskArtifactSource::User.into()),
        ..draft.clone()
    };
    apply_artifact_changes(&state, &changes, "").state.artifacts
}

/// Adds a link, or takes back its removal.
#[must_use]
pub fn draft_add_artifact(draft: &TaskArtifactChanges, url: &str) -> TaskArtifactChanges {
    let mut next = draft.clone();
    if removes(draft, url) {
        next.remove
            .get_or_insert_default()
            .retain(|link| !same_link(link, url));
    } else if !adds(draft, url) {
        next.add.get_or_insert_default().push(TaskArtifactInput {
            url: url.to_owned(),
            name: None,
            name_from: None,
            account_id: None,
        });
    }
    next
}

/// Removes a link, with what the draft said about it.
#[must_use]
pub fn draft_remove_artifact(
    draft: &TaskArtifactChanges,
    url: &str,
    saved: &[TaskArtifact],
) -> TaskArtifactChanges {
    let was_added = adds(draft, url);
    let is_saved = saved.iter().any(|artifact| same_link(&artifact.url, url));
    let mut next = draft.clone();
    next.rename
        .get_or_insert_default()
        .retain(|entry| !same_link(&entry.url, url));
    if was_added {
        next.add
            .get_or_insert_default()
            .retain(|entry| !same_link(&entry.url, url));
    }
    if (was_added && !is_saved) || removes(draft, url) {
        return next;
    }
    next.remove.get_or_insert_default().push(url.to_owned());
    next
}

/// Names a link. A blank name clears it, and the saved name is no change.
#[must_use]
pub fn draft_rename_artifact(
    draft: &TaskArtifactChanges,
    saved: &[TaskArtifact],
    url: &str,
    name: &str,
) -> TaskArtifactChanges {
    let next_name = (!js::trim(name).is_empty()).then(|| name.to_owned());
    let mut next = draft.clone();
    if adds(draft, url) {
        for entry in next
            .add
            .iter_mut()
            .flatten()
            .filter(|entry| same_link(&entry.url, url))
        {
            entry.name = Some(next_name.clone());
        }
        return next;
    }
    let saved_name = saved
        .iter()
        .find(|artifact| same_link(&artifact.url, url))
        .and_then(|artifact| artifact.name.as_ref());
    let renames = next.rename.get_or_insert_default();
    renames.retain(|entry| !same_link(&entry.url, url));
    if next_name.as_ref() != saved_name {
        renames.push(TaskArtifactChangesRenameItem {
            url: url.to_owned(),
            name: next_name,
        });
    }
    next
}

/// A link's name as the draft has it.
#[must_use]
pub fn draft_name_of(draft: &TaskArtifactChanges, url: &str, saved_name: Option<&str>) -> String {
    if let Some(renamed) = draft
        .rename
        .iter()
        .flatten()
        .find(|entry| same_link(&entry.url, url))
    {
        return renamed.name.clone().unwrap_or_default();
    }
    if let Some(added) = draft
        .add
        .iter()
        .flatten()
        .find(|entry| same_link(&entry.url, url))
    {
        return added.name.clone().flatten().unwrap_or_default();
    }
    saved_name.unwrap_or_default().to_owned()
}

/// The links in a typed or pasted text. A text that is one link is taken whole.
#[must_use]
pub fn links_to_add(text: &str) -> Vec<String> {
    let trimmed = js::trim(text);
    if trimmed.is_empty() {
        return Vec::new();
    }
    if !trimmed.contains(js::is_space) && parse_artifact_url(trimmed).is_some() {
        return vec![trimmed.to_owned()];
    }
    find_links(trimmed)
}
