//! The links a tool puts on a task: `artifact-params.ts`.

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_shared_content::artifacts::platforms::{
    artifact_key, artifact_platform_of, parse_artifact_url,
};
use kangentic_shared_content::artifacts::task_artifacts::{
    MAX_ARTIFACT_URL_LENGTH, MAX_TASK_ARTIFACTS, artifact_display_name, clean_artifact_name,
};
use kangentic_shared_domain::js::{first_units, length, trim};
use kangentic_shared_types::{TaskArtifact, TaskArtifactInput, TaskArtifactSource};
use serde_json::Value;

use crate::error::{Result, decline};

const SHAPE_HINT: &str = "Send a list such as [{ \"url\": \"https://www.figma.com/design/abc/Checkout\", \"name\": \"Checkout flow\" }]; \"name\" is optional.";
const RENAME_HINT: &str = "Send a list such as [{ \"url\": \"https://www.figma.com/design/abc/Checkout\", \"name\": \"Checkout flow\" }]; a null or empty \"name\" clears it.";

/// The argument as a list of at most as many links as a task holds. `None` when there is none.
fn entries_of<'a>(
    value: Option<&'a Value>,
    parameter: &str,
    hint: &str,
) -> Result<Option<&'a [Value]>> {
    let entries = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(entries)) => entries,
        Some(_) => return decline(format!("{parameter} must be a list. {hint}")),
    };
    if entries.len() > MAX_TASK_ARTIFACTS {
        return decline(format!(
            "{parameter} holds {} links; a task keeps at most {MAX_TASK_ARTIFACTS}.",
            entries.len()
        ));
    }
    Ok(Some(entries))
}

fn check_url(parameter: &str, url: &str) -> Result<()> {
    let units = length(url);
    if units > MAX_ARTIFACT_URL_LENGTH {
        return decline(format!(
            "{parameter}: a link is {units} characters, over the {MAX_ARTIFACT_URL_LENGTH} character limit."
        ));
    }
    if parse_artifact_url(url).is_none() {
        return decline(format!(
            "{parameter}: \"{}\" is not an http or https link. An artifact is a link to something online; attach a local file with \"attachments\" instead.",
            first_units(url, 120)
        ));
    }
    Ok(())
}

/// The link of an entry, without the spaces around it.
fn url_of(entry: &Value) -> Option<&str> {
    let url = trim(entry.get("url")?.as_str()?);
    (!url.is_empty()).then_some(url)
}

/// `parseArtifactInputs`
pub(crate) fn parse_artifact_inputs(
    value: Option<&Value>,
    parameter: &str,
) -> Result<Option<Vec<TaskArtifactInput>>> {
    let Some(entries) = entries_of(value, parameter, SHAPE_HINT)? else {
        return Ok(None);
    };
    let mut inputs = Vec::with_capacity(entries.len());
    for entry in entries {
        let url = match entry {
            Value::String(url) => Some(trim(url)).filter(|url| !url.is_empty()),
            entry => url_of(entry),
        };
        let Some(url) = url else {
            return decline(format!(
                "{parameter}: each entry needs a \"url\". {SHAPE_HINT}"
            ));
        };
        let name = match entry.get("name") {
            None | Some(Value::Null) => None,
            Some(Value::String(name)) => Some(name.clone()),
            Some(_) => return decline(format!("{parameter}: \"name\" must be text. {SHAPE_HINT}")),
        };
        check_url(parameter, url)?;
        inputs.push(TaskArtifactInput {
            url: url.to_owned(),
            name: Some(name),
            name_from: None,
            account_id: None,
        });
    }
    Ok(Some(inputs))
}

/// `parseArtifactUrls`
pub(crate) fn parse_artifact_urls(
    value: Option<&Value>,
    parameter: &str,
) -> Result<Option<Vec<String>>> {
    let urls = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(entries)) => entries
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>(),
        Some(_) => None,
    };
    let Some(urls) = urls else {
        return decline(format!(
            "{parameter} must be a list of links, each exactly as the task's Artifacts list shows it."
        ));
    };
    let urls = urls.into_iter().map(trim).filter(|url| !url.is_empty());
    Ok(Some(urls.map(str::to_owned).collect()))
}

/// A new name for a link, or none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArtifactRename {
    pub(crate) url: String,
    pub(crate) name: Option<String>,
}

/// `parseArtifactRenames`
pub(crate) fn parse_artifact_renames(
    value: Option<&Value>,
    parameter: &str,
) -> Result<Option<Vec<ArtifactRename>>> {
    let Some(entries) = entries_of(value, parameter, RENAME_HINT)? else {
        return Ok(None);
    };
    let mut renames = Vec::with_capacity(entries.len());
    for entry in entries {
        if !entry.is_object() && !entry.is_array() {
            return decline(format!(
                "{parameter}: each entry needs a \"url\" and a \"name\". {RENAME_HINT}"
            ));
        }
        let Some(url) = url_of(entry) else {
            return decline(format!(
                "{parameter}: each entry needs a \"url\". {RENAME_HINT}"
            ));
        };
        let name = match entry.get("name") {
            Some(Value::Null) => None,
            Some(Value::String(name)) => Some(name.clone()).filter(|name| !trim(name).is_empty()),
            _ => {
                return decline(format!(
                    "{parameter}: each entry needs a \"name\", text or null. {RENAME_HINT}"
                ));
            }
        };
        renames.push(ArtifactRename {
            url: url.to_owned(),
            name,
        });
    }
    Ok(Some(renames))
}

fn keys_of(urls: &[String]) -> HashSet<String> {
    urls.iter().map(|url| artifact_key(url)).collect()
}

/// `alreadyLinkedNotes`: which added links the task had already.
pub(crate) fn already_linked_notes(
    artifacts: &[TaskArtifact],
    add: &[TaskArtifactInput],
    remove: &[String],
) -> Vec<String> {
    let removed = keys_of(remove);
    let mut held: IndexMap<String, &TaskArtifact> = IndexMap::new();
    for artifact in artifacts {
        let key = artifact_key(&artifact.url);
        if !removed.contains(&key) {
            held.insert(key, artifact);
        }
    }
    let mut noted = HashSet::new();
    let mut notes = Vec::new();
    for entry in add {
        let key = artifact_key(&entry.url);
        let Some(row) = held.get(&key).filter(|_| !noted.contains(&key)) else {
            continue;
        };
        let sent = clean_artifact_name(entry.name.as_ref().and_then(Option::as_deref));
        if row.name.is_none() && sent.is_some() {
            continue;
        }
        noted.insert(key);
        let kept = row.name.is_some() && sent.is_some() && sent != row.name;
        let ending = if kept {
            "; that name was kept. Use renameArtifacts to change it."
        } else {
            "."
        };
        notes.push(format!(
            "- {} was already on the task as \"{}\"{ending}",
            entry.url,
            artifact_display_name(row)
        ));
    }
    notes
}

/// `unknownArtifactUrls`: the links that are not on the task.
pub(crate) fn unknown_artifact_urls<'a>(
    artifacts: &[TaskArtifact],
    urls: &'a [String],
) -> Vec<&'a str> {
    let held: HashSet<String> = artifacts
        .iter()
        .map(|artifact| artifact_key(&artifact.url))
        .collect();
    let unknown = urls.iter().filter(|url| !held.contains(&artifact_key(url)));
    unknown.map(String::as_str).collect()
}

/// `artifactRoomRefusal`: declines links the task has no room for.
pub(crate) fn check_artifact_room(
    artifacts: &[TaskArtifact],
    add: &[TaskArtifactInput],
    remove: &[String],
) -> Result<()> {
    let removed = keys_of(remove);
    let mut keys: HashSet<String> = artifacts
        .iter()
        .map(|artifact| artifact_key(&artifact.url))
        .filter(|key| !removed.contains(key))
        .collect();
    keys.extend(add.iter().map(|entry| artifact_key(&entry.url)));
    if keys.len() <= MAX_TASK_ARTIFACTS {
        return Ok(());
    }
    decline(format!(
        "addArtifacts would leave the task with {} artifacts; a task keeps at most {MAX_TASK_ARTIFACTS}. Take some off with removeArtifacts in the same call.",
        keys.len()
    ))
}

/// `formatArtifactLines`
pub(crate) fn format_artifact_lines(artifacts: &[TaskArtifact]) -> Vec<String> {
    let lines = artifacts.iter().map(|artifact| {
        let name = artifact_display_name(artifact);
        let label = match artifact_platform_of(&artifact.url) {
            Some(platform) => format!("{name} ({})", platform.name),
            None => name,
        };
        let source = match artifact.source.known() {
            Some(TaskArtifactSource::Agent) => "added by an agent",
            Some(TaskArtifactSource::Publish) => "published by an agent",
            Some(TaskArtifactSource::Detected) => "detected",
            // A stored source that is none of these reads as the user's.
            Some(TaskArtifactSource::User) | None => "added by the user",
        };
        format!("- {label}: {} [{source}]", artifact.url)
    });
    lines.collect()
}
