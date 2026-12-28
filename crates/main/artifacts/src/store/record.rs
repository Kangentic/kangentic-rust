//! `artifact.json`, read with care: a person can have edited it, and an older app can have written it.

use kangentic_remote_link::json;
use kangentic_shared_content::artifacts::canvas_manifest::is_safe_relative_file;
use kangentic_shared_content::artifacts::local_artifacts::{parse_published, version_number};
use kangentic_shared_content::artifacts::viewer_protocol::is_viewer_pdf_file;
use kangentic_shared_types::{
    ArtifactNoteSender, LocalArtifact, LocalArtifactKind, LocalArtifactOriginal,
    LocalArtifactOriginalKind, LocalArtifactVersion, Number, OrUnknown, StringEnum,
};
use serde_json::{Map, Value};

type Record = Map<String, Value>;

/// The notes in a list, or `None` when there are none.
fn parse_prompt(value: Option<&Value>) -> Option<Vec<String>> {
    let notes: Vec<String> = value?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .filter(|note| !note.is_empty())
        .map(str::to_owned)
        .collect();
    (!notes.is_empty()).then_some(notes)
}

/// Who sent each of the notes, when the list fits them.
fn senders(value: Option<&Value>, notes: &[String]) -> Option<Vec<ArtifactNoteSender>> {
    let list = value?.as_array()?;
    let senders: Option<Vec<_>> = list
        .iter()
        .map(|sender| ArtifactNoteSender::from_text(sender.as_str()?))
        .collect();
    senders.filter(|senders| senders.len() == notes.len())
}

/// `None` when the owner sent them all, which is what a record without a list means.
pub(super) fn compact_senders(
    senders: Vec<ArtifactNoteSender>,
) -> Option<Vec<OrUnknown<ArtifactNoteSender>>> {
    let other = senders
        .iter()
        .any(|sender| *sender != ArtifactNoteSender::Owner);
    other.then(|| senders.into_iter().map(OrUnknown::Known).collect())
}

struct Notes {
    prompt: Option<Vec<String>>,
    from: Option<Vec<OrUnknown<ArtifactNoteSender>>>,
    from_unknown: Option<bool>,
}

fn notes(record: &Record, prompt: &str, from: &str, unknown: &str) -> Notes {
    let prompt = parse_prompt(record.get(prompt));
    let mut read = Notes {
        prompt: None,
        from: None,
        from_unknown: None,
    };
    if let Some(prompt) = prompt {
        let from = record.get(from);
        let known = senders(from, &prompt);
        let unreadable =
            record.get(unknown) == Some(&Value::Bool(true)) || (from.is_some() && known.is_none());
        read.from_unknown = unreadable.then_some(true);
        read.from = known.and_then(compact_senders);
        read.prompt = Some(prompt);
    }
    read
}

fn text(record: &Record, key: &str) -> Option<String> {
    record.get(key)?.as_str().map(str::to_owned)
}

fn number(record: &Record, key: &str) -> Option<Number> {
    record.get(key)?.as_f64().map(Number::new)
}

fn is_marked(record: &Record, key: &str) -> Option<bool> {
    (record.get(key) == Some(&Value::Bool(true))).then_some(true)
}

fn parse_version(value: &Value) -> Option<LocalArtifactVersion> {
    let record = value.as_object()?;
    let notes = notes(record, "prompt", "promptFrom", "promptFromUnknown");
    Some(LocalArtifactVersion {
        number: version_number(record.get("number")?)?,
        saved_at: text(record, "savedAt")?,
        bytes: number(record, "bytes").unwrap_or(Number::ZERO),
        pdf: text(record, "pdf").filter(|name| is_viewer_pdf_file(name)),
        prompt: notes.prompt,
        prompt_from: notes.from,
        prompt_from_unknown: notes.from_unknown,
        saved_in_lane: text(record, "savedInLane").filter(|lane| !lane.is_empty()),
    })
}

fn parse_original(value: &Value, now: &str) -> Option<LocalArtifactOriginal> {
    let record = value.as_object()?;
    Some(LocalArtifactOriginal {
        kind: LocalArtifactOriginalKind::from_text(record.get("kind")?.as_str()?)?.into(),
        url: text(record, "url"),
        file: text(record, "file"),
        readable: text(record, "readable").filter(|file| is_safe_relative_file(file)),
        captured: is_marked(record, "captured"),
        provisional: is_marked(record, "provisional"),
        stand_in: is_marked(record, "standIn"),
        bytes: number(record, "bytes").unwrap_or(Number::ZERO),
        saved_at: text(record, "savedAt").unwrap_or_else(|| now.to_owned()),
    })
}

/// The artifact a record describes, or `None` when it is not one, or belongs to another folder.
pub(super) fn parse_record(
    bytes: &[u8],
    task_id: &str,
    artifact_id: &str,
    now: &str,
) -> Option<LocalArtifact> {
    /// `Number.MAX_SAFE_INTEGER`
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    let value = json::parse(bytes).ok()?;
    let record = value.as_object()?;
    let says =
        |key: &str, expected: &str| record.get(key).and_then(Value::as_str) == Some(expected);
    if !says("id", artifact_id) || !says("taskId", task_id) {
        return None;
    }
    let kind = LocalArtifactKind::from_text(record.get("kind")?.as_str()?)?;
    let next = number(record, "nextVersion")
        .filter(|next| next.get().fract() == 0.0 && next.get().abs() <= MAX_SAFE_INTEGER)?;
    let mut versions: Vec<LocalArtifactVersion> = record
        .get("versions")?
        .as_array()?
        .iter()
        .filter_map(parse_version)
        .collect();
    versions.sort_by(|left, right| left.number.get().total_cmp(&right.number.get()));
    let after_last = versions.last().map_or(0.0, |last| last.number.get()) + 1.0;
    let pending = notes(
        record,
        "pendingPrompt",
        "pendingPromptFrom",
        "pendingPromptFromUnknown",
    );
    Some(LocalArtifact {
        id: artifact_id.to_owned(),
        task_id: task_id.to_owned(),
        name: text(record, "name")?,
        name_chosen: is_marked(record, "nameChosen"),
        kind: kind.into(),
        original: record
            .get("original")
            .and_then(|original| parse_original(original, now)),
        versions,
        next_version: Number::new(next.get().max(after_last)),
        pending_prompt: pending.prompt,
        pending_prompt_from: pending.from,
        pending_prompt_from_unknown: pending.from_unknown,
        published: record.get("published").and_then(parse_published),
        created_at: text(record, "createdAt").unwrap_or_else(|| now.to_owned()),
        updated_at: text(record, "updatedAt").unwrap_or_else(|| now.to_owned()),
    })
}
