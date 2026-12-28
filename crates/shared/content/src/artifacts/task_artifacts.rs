//! `src/shared/artifacts/task-artifacts.ts`: the links a task keeps, and the ones it was told to forget.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_types::{
    OrUnknown, TaskArtifact, TaskArtifactChanges, TaskArtifactNameFrom, TaskArtifactSource,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use super::platforms::{
    artifact_key, artifact_name_from_url, artifact_platform_of, artifact_short_link,
    parse_artifact_url,
};
use crate::js;

pub const MAX_TASK_ARTIFACTS: usize = 50;
pub const MAX_ARTIFACT_URL_LENGTH: usize = 8192;
const MAX_ARTIFACT_NAME_LENGTH: usize = 200;
/// How many removed links a task remembers, the newest ones.
pub const MAX_DISMISSED_ARTIFACTS: usize = 200;

type NameFrom = OrUnknown<TaskArtifactNameFrom>;

/// A task's links, and the keys of the links that are not to be picked up again by themselves.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ArtifactState {
    pub artifacts: Vec<TaskArtifact>,
    pub dismissed: Vec<String>,
}

/// What a change made of an [`ArtifactState`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArtifactMergeResult {
    #[serde(flatten)]
    pub state: ArtifactState,
    pub changed: bool,
    /// The rows that are new.
    pub added: Vec<TaskArtifact>,
}

/// A name on one line, cut to its most, or `None` for no name.
#[must_use]
pub fn clean_artifact_name(name: Option<&str>) -> Option<String> {
    let one_line = js::collapse_spaces(name.unwrap_or_default());
    js::filled(Some(js::trim(&one_line)))
        .map(|name| js::first_units(name, MAX_ARTIFACT_NAME_LENGTH))
}

/// Names a row. Where the name came from is only kept for a name nobody chose, and an empty text is no place.
fn set_name(artifact: &mut TaskArtifact, name: Option<String>, name_from: Option<NameFrom>) {
    artifact.name_from =
        name_from.filter(|name_from| name.is_some() && !name_from.as_str().is_empty());
    artifact.name = name;
}

/// Whether a name from `source` takes the place of the one the row has.
fn name_replaces(row: &TaskArtifact, source: &OrUnknown<TaskArtifactSource>) -> bool {
    match source.known() {
        _ if row.name.is_none() => true,
        Some(TaskArtifactSource::User) => true,
        Some(TaskArtifactSource::Publish) => row.name_from.is_some(),
        _ => false,
    }
}

fn keep_newest(dismissed: &mut Vec<String>) {
    dismissed.drain(..dismissed.len().saturating_sub(MAX_DISMISSED_ARTIFACTS));
}

fn account_of(artifact: &TaskArtifact) -> Option<&str> {
    js::filled(artifact.account_id.as_deref())
}

/// Takes links off a task, renames them and adds them, in that order. `now` is stamped on the new rows.
#[must_use]
pub fn apply_artifact_changes(
    state: &ArtifactState,
    changes: &TaskArtifactChanges,
    now: &str,
) -> ArtifactMergeResult {
    let source = changes
        .source
        .clone()
        .unwrap_or(TaskArtifactSource::User.into());
    let ArtifactState {
        mut artifacts,
        mut dismissed,
    } = state.clone();
    let mut keys: Vec<String> = artifacts
        .iter()
        .map(|artifact| artifact_key(&artifact.url))
        .collect();
    let mut dismissed_keys: HashSet<String> =
        dismissed.iter().map(|link| artifact_key(link)).collect();
    let mut changed = false;
    let mut added = Vec::new();

    for url in changes.remove.iter().flatten() {
        let key = artifact_key(url);
        if !keys.contains(&key) {
            continue;
        }
        let mut row_keys = keys.iter();
        artifacts.retain(|_| row_keys.next() != Some(&key));
        keys.retain(|row_key| *row_key != key);
        if dismissed_keys.insert(key.clone()) {
            dismissed.push(key);
            keep_newest(&mut dismissed);
        }
        changed = true;
    }

    for rename in changes.rename.iter().flatten() {
        let name = clean_artifact_name(rename.name.as_deref());
        let key = artifact_key(&rename.url);
        let Some(index) = keys.iter().position(|row_key| *row_key == key) else {
            continue;
        };
        let current = &mut artifacts[index];
        if current.name != name || current.name_from.is_some() {
            set_name(current, name, None);
            changed = true;
        }
    }

    for entry in changes.add.iter().flatten() {
        let url = js::trim(&entry.url);
        if js::length(url) > MAX_ARTIFACT_URL_LENGTH || parse_artifact_url(url).is_none() {
            continue;
        }
        let key = artifact_key(url);
        let account_id = js::filled(entry.account_id.as_deref()).map(str::to_owned);
        let name = clean_artifact_name(entry.name.as_ref().and_then(|name| name.as_deref()));
        let is_publish = source == TaskArtifactSource::Publish;
        let name_from = entry
            .name_from
            .clone()
            .or_else(|| is_publish.then(|| TaskArtifactNameFrom::Publish.into()))
            .filter(|_| name.is_some());
        if let Some(index) = keys.iter().position(|row_key| *row_key == key) {
            let current = &mut artifacts[index];
            let is_other = current.name != name || current.name_from != name_from;
            if name.is_some() && is_other && name_replaces(current, &source) {
                set_name(current, name, name_from);
                changed = true;
            }
            if account_id.is_some() && account_of(current).is_none() {
                current.account_id = account_id;
                changed = true;
            }
            continue;
        }
        let is_dismissed = dismissed_keys.contains(&key);
        if (is_dismissed && source == TaskArtifactSource::Detected)
            || artifacts.len() >= MAX_TASK_ARTIFACTS
        {
            continue;
        }
        let mut artifact = TaskArtifact {
            url: url.to_owned(),
            name: None,
            name_from: None,
            source: source.clone(),
            added_at: now.to_owned(),
            account_id,
        };
        set_name(&mut artifact, name, name_from);
        artifacts.push(artifact.clone());
        added.push(artifact);
        if dismissed_keys.remove(&key) {
            dismissed.retain(|link| artifact_key(link) != key);
        }
        keys.push(key);
        changed = true;
    }

    ArtifactMergeResult {
        state: ArtifactState {
            artifacts,
            dismissed,
        },
        changed,
        added,
    }
}

/// One row for each artifact, and one key for each link that was removed, at its newest place. The answer
/// also says whether anything changed.
#[must_use]
pub fn fold_artifacts(state: &ArtifactState) -> (ArtifactState, bool) {
    let mut rows: IndexMap<String, TaskArtifact> = IndexMap::new();
    for artifact in &state.artifacts {
        let row = rows
            .entry(artifact_key(&artifact.url))
            .or_insert_with(|| artifact.clone());
        if row.name.is_none() && artifact.name.is_some() {
            set_name(row, artifact.name.clone(), artifact.name_from.clone());
        }
    }
    let mut seen = HashSet::new();
    let mut dismissed: Vec<String> = state
        .dismissed
        .iter()
        .rev()
        .map(|link| artifact_key(link))
        .filter(|key| seen.insert(key.clone()))
        .collect();
    dismissed.reverse();
    keep_newest(&mut dismissed);
    let changed = rows.len() != state.artifacts.len() || dismissed != state.dismissed;
    let artifacts = rows.into_values().collect();
    (
        ArtifactState {
            artifacts,
            dismissed,
        },
        changed,
    )
}

/// The first name the lists give each of the links with these keys.
#[must_use]
pub fn artifact_names_by_key<'lists>(
    lists: impl IntoIterator<Item = &'lists [TaskArtifact]>,
    keys: &HashSet<String, impl BuildHasher>,
) -> IndexMap<String, String> {
    let mut names = IndexMap::new();
    for list in lists {
        if names.len() == keys.len() {
            break;
        }
        for artifact in list {
            let Some(name) = &artifact.name else { continue };
            let key = artifact_key(&artifact.url);
            if keys.contains(&key) {
                names.entry(key).or_insert_with(|| name.clone());
            }
        }
    }
    names
}

/// Gives each row with no name the one another task gave the same link. Whether any row got one.
pub fn borrow_artifact_names(
    artifacts: &mut [TaskArtifact],
    names: &IndexMap<String, String>,
) -> bool {
    let mut borrowed = false;
    for artifact in artifacts
        .iter_mut()
        .filter(|artifact| artifact.name.is_none())
    {
        if let Some(name) = names.get(&artifact_key(&artifact.url)) {
            set_name(
                artifact,
                Some(name.clone()),
                Some(TaskArtifactNameFrom::Borrowed.into()),
            );
            borrowed = true;
        }
    }
    borrowed
}

fn read_artifact(entry: &Value) -> Option<TaskArtifact> {
    let text = |key: &str| js::filled(entry.get(key).and_then(Value::as_str));
    let url = entry.get("url")?.as_str()?;
    parse_artifact_url(url)?;
    let mut artifact = TaskArtifact {
        url: url.to_owned(),
        name: None,
        name_from: None,
        source: text("source")
            .and_then(|source| source.parse().ok())
            .unwrap_or(TaskArtifactSource::User)
            .into(),
        added_at: text("added_at").unwrap_or_default().to_owned(),
        account_id: text("account_id").map(str::to_owned),
    };
    let name_from =
        text("name_from").and_then(|name_from| name_from.parse::<TaskArtifactNameFrom>().ok());
    set_name(
        &mut artifact,
        text("name").map(str::to_owned),
        name_from.map(Into::into),
    );
    Some(artifact)
}

/// Reads a task's `artifacts` column. An entry with no http(s) link is left out.
#[must_use]
pub fn parse_stored_artifacts(raw: Option<&str>) -> Vec<TaskArtifact> {
    let value = js::filled(raw).and_then(js::parse_json);
    let entries = value
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    entries.filter_map(read_artifact).collect()
}

/// The rows could not be written as JSON.
#[derive(Debug, Error)]
#[error("The task's artifacts could not be written as JSON: {0}")]
pub struct ArtifactsNotWritten(#[from] serde_json::Error);

/// The text of a task's `artifacts` column.
///
/// `name_from` is the last key of a row, where the original writes it. [`TaskArtifact`] itself has it after
/// the name.
///
/// # Errors
/// Never for a row this crate made: every part of it is text.
pub fn stored_artifacts_text(artifacts: &[TaskArtifact]) -> Result<String, ArtifactsNotWritten> {
    let rows = artifacts.iter().map(|artifact| {
        let mut row = serde_json::to_value(artifact)?;
        if let Some(row) = row.as_object_mut()
            && let Some(name_from) = row.shift_remove("name_from")
        {
            row.insert("name_from".to_owned(), name_from);
        }
        Ok(row)
    });
    let rows = rows.collect::<serde_json::Result<Vec<_>>>()?;
    Ok(serde_json::to_string(&rows)?)
}

/// What a row is called: its name, else the name in its link, else the link itself without its query.
#[must_use]
pub fn artifact_display_name(artifact: &TaskArtifact) -> String {
    let name = artifact.name.clone();
    name.or_else(|| artifact_name_from_url(&artifact.url))
        .unwrap_or_else(|| artifact_short_link(&artifact.url))
}

/// Whether a change asks for anything.
#[must_use]
pub fn has_artifact_changes(changes: Option<&TaskArtifactChanges>) -> bool {
    changes.is_some_and(|changes| {
        changes.add.as_ref().is_some_and(|add| !add.is_empty())
            || changes
                .remove
                .as_ref()
                .is_some_and(|remove| !remove.is_empty())
            || changes
                .rename
                .as_ref()
                .is_some_and(|rename| !rename.is_empty())
    })
}

/// The account a link was published from, shown on its row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactListAccount {
    pub name: String,
    pub published_at: String,
}

/// One row as a list shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactListItem {
    pub artifact: TaskArtifact,
    /// Its name, told apart from a namesake above it.
    pub name: String,
    pub platform_id: Option<&'static str>,
    /// The platform's name, or the link's host.
    pub tool: String,
    pub account: Option<ArtifactListAccount>,
}

/// Whether the links were published from more than one account, so each row says which.
#[must_use]
pub fn artifacts_span_accounts(artifacts: &[TaskArtifact]) -> bool {
    artifacts
        .iter()
        .filter_map(account_of)
        .collect::<HashSet<_>>()
        .len()
        >= 2
}

/// The title a publish gave a row, when its account is known.
fn publish_title_of(artifact: &TaskArtifact) -> Option<&str> {
    let is_publish = artifact.name_from.as_ref()? == &TaskArtifactNameFrom::Publish;
    account_of(artifact)?;
    artifact.name.as_deref().filter(|_| is_publish)
}

/// The rows with the pages of one title together, newest first, where two accounts published it. The group
/// stands where its first row stood.
fn newer_publishes_first(artifacts: &[TaskArtifact]) -> Vec<&TaskArtifact> {
    let mut groups: HashMap<&str, Vec<&TaskArtifact>> = HashMap::new();
    for artifact in artifacts {
        if let Some(title) = publish_title_of(artifact) {
            groups.entry(title).or_default().push(artifact);
        }
    }
    groups.retain(|_, group| {
        let accounts: HashSet<_> = group.iter().map(|artifact| &artifact.account_id).collect();
        accounts.len() >= 2
    });
    for group in groups.values_mut() {
        group.sort_by(|first, second| second.added_at.cmp(&first.added_at));
    }
    let mut placed = HashSet::new();
    let mut result = Vec::with_capacity(artifacts.len());
    for artifact in artifacts {
        let title = publish_title_of(artifact);
        match title.and_then(|title| groups.get(title).map(|group| (title, group))) {
            None => result.push(artifact),
            Some((title, group)) if placed.insert(title) => result.extend(group),
            Some(_) => {}
        }
    }
    result
}

/// Names an account by its id, or not when it is not known.
pub type AccountNames<'names> = dyn Fn(&str) -> Option<String> + 'names;

/// The rows as a list shows them, in the language the app runs in. `account_name_of` names an account by its
/// id. Without it, no row shows one.
#[must_use]
pub fn list_artifacts(
    artifacts: &[TaskArtifact],
    account_name_of: Option<&AccountNames<'_>>,
) -> Vec<ArtifactListItem> {
    let account_name_of = account_name_of.filter(|_| artifacts_span_accounts(artifacts));
    let ordered = match account_name_of {
        Some(_) => newer_publishes_first(artifacts),
        None => artifacts.iter().collect(),
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    let row = |artifact: &TaskArtifact| {
        let platform = artifact_platform_of(&artifact.url);
        let url = parse_artifact_url(&artifact.url);
        let base_name = artifact_display_name(artifact);
        let account = account_name_of
            .and_then(|name_of| name_of(account_of(artifact)?))
            .filter(|name| !name.is_empty())
            .map(|name| ArtifactListAccount {
                name,
                published_at: artifact.added_at.clone(),
            });
        let mut name = base_name.clone();
        if account.is_none() {
            let count = seen.entry(base_name.clone()).or_default();
            *count += 1;
            if *count > 1 {
                let mut query = url.iter().flat_map(|url| url.query_pairs());
                let frame = query
                    .find(|(key, _)| key == "node-id")
                    .map(|(_, frame)| frame);
                name = match frame.filter(|frame| !frame.is_empty()) {
                    Some(frame) => t!(
                        "{baseName}, frame {frame}",
                        baseName = base_name,
                        frame = frame
                    ),
                    None => format!("{base_name} ({count})"),
                };
            }
        }
        let host = url
            .as_ref()
            .and_then(|url| url.host_str())
            .unwrap_or_default();
        ArtifactListItem {
            artifact: artifact.clone(),
            name,
            platform_id: platform.map(|platform| platform.id),
            tool: platform
                .map_or(host.strip_prefix("www.").unwrap_or(host), |platform| {
                    platform.name
                })
                .to_owned(),
            account,
        }
    };
    ordered.into_iter().map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn has_the_same_limits() {
        for case in load(CRATE, "task-artifact-limits") {
            case.assert_returns(&[
                MAX_TASK_ARTIFACTS,
                MAX_ARTIFACT_URL_LENGTH,
                MAX_DISMISSED_ARTIFACTS,
            ]);
        }
    }

    #[test]
    fn applies_changes_one_after_another() {
        for case in load(CRATE, "apply-artifact-changes") {
            let mut state: ArtifactState = case.argument(0);
            let steps: Vec<TaskArtifactChanges> = case.argument(1);
            let now: String = case.argument(2);
            let results: Vec<_> = steps
                .iter()
                .map(|changes| {
                    let result = apply_artifact_changes(&state, changes, &now);
                    state = result.state.clone();
                    (has_artifact_changes(Some(changes)), result)
                })
                .collect();
            case.assert_returns(&results);
        }
        for case in load(CRATE, "has-artifact-changes") {
            let changes: Option<TaskArtifactChanges> = case.argument(0);
            case.assert_returns(&has_artifact_changes(changes.as_ref()));
        }
    }

    #[test]
    fn folds_rows_and_removed_links() {
        for case in load(CRATE, "fold-artifacts") {
            let (state, changed) = fold_artifacts(&case.argument(0));
            case.assert_returns(&json!({
                "artifacts": state.artifacts,
                "dismissed": state.dismissed,
                "changed": changed,
            }));
        }
    }

    #[test]
    fn borrows_a_name() {
        for case in load(CRATE, "borrow-artifact-names") {
            let lists: Vec<Vec<TaskArtifact>> = case.argument(0);
            let keys: HashSet<String> = case.argument::<Vec<String>>(1).into_iter().collect();
            let mut rows: Vec<TaskArtifact> = case.argument(2);
            let names = artifact_names_by_key(lists.iter().map(Vec::as_slice), &keys);
            let borrowed = borrow_artifact_names(&mut rows, &names);
            case.assert_returns(&json!({ "names": names, "rows": rows, "borrowed": borrowed }));
        }
    }

    #[test]
    fn reads_and_writes_the_stored_rows() {
        for case in load(CRATE, "parse-stored-artifacts") {
            let raw: Option<String> = case.argument(0);
            let rows = parse_stored_artifacts(raw.as_deref());
            case.assert_returns(&stored_artifacts_text(&rows).unwrap());
        }
    }

    #[test]
    fn lists_the_rows() {
        for case in load(CRATE, "list-artifacts") {
            let rows: Vec<TaskArtifact> = case.argument(0);
            let names: Option<HashMap<String, String>> = case.argument(1);
            let name_of = |account: &str| names.as_ref()?.get(account).cloned();
            let name_of = names.is_some().then_some(&name_of as &AccountNames<'_>);
            case.assert_returns(&list_artifacts(&rows, name_of));
        }
    }
}
