//! `src/shared/artifacts/local-artifacts.ts`: the artifacts saved in a project's own folder.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use jiff::Timestamp;
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use kangentic_shared_types::{
    LocalArtifact, LocalArtifactKind, LocalArtifactOriginalKind, LocalArtifactPublished,
    LocalArtifactPublishedForm, LocalArtifactSummary, LocalArtifactVersion, Number, StringEnum,
    ViewerVersionRef,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use crate::js::{self, base_36, is_space};

/// The folder under `.kangentic/` that holds them.
pub const ARTIFACTS_FOLDER: &str = "artifacts";
/// The file that describes one, in its own folder.
pub const ARTIFACT_RECORD_FILE: &str = "artifact.json";
/// The folder that holds what an artifact was started from.
pub const ORIGINAL_FOLDER: &str = "original";
pub const MAX_ARTIFACT_FILES: usize = 400;
pub const MAX_ARTIFACT_FILE_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_ARTIFACT_VERSION_BYTES: u64 = 80 * 1024 * 1024;
pub const MAX_ARTIFACT_NAME_LENGTH: usize = 120;
pub const MAX_TASK_LOCAL_ARTIFACTS: usize = 50;
/// The route the viewer reads a version's [`VersionDigest`] from.
pub const VERSION_DIGEST_ROUTE: &str = "d";
/// The name of an artifact that only holds an Original nobody named.
pub const UNNAMED_ORIGINAL: &str = "Original";
/// The most images one message to an agent carries.
pub const MAX_MESSAGE_IMAGES: usize = 10;

/// Whether a text is an artifact's id, so it can name a folder.
#[must_use]
pub fn is_local_artifact_id(text: &str) -> bool {
    text.len() == 12
        && text
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9'))
}

/// Whether a text can be a task's id, so it can name a folder.
#[must_use]
pub fn is_artifact_task_id(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// The folder of a version: `v3`.
#[must_use]
pub fn version_folder(number: Number) -> String {
    format!("v{number}")
}

/// The version a folder holds, or `None` when it is no version's folder.
#[must_use]
pub fn version_of_folder(name: &str) -> Option<u32> {
    let digits = name.strip_prefix('v')?;
    let is_number = (1..=7).contains(&digits.len())
        && !digits.starts_with('0')
        && digits.bytes().all(|digit| digit.is_ascii_digit());
    if is_number { digits.parse().ok() } else { None }
}

/// A version's time as a short text, so a version its build replaced has another address. `None` for a time
/// that cannot be read.
///
/// The original reads whatever `Date.parse` does. The app writes one form, `2026-01-02T03:04:05.000Z`, so
/// this reads ISO 8601 times that name their zone, and plain dates. A time with no zone is `None`: the
/// original reads it on the computer's clock, which this crate does not know.
#[must_use]
pub fn version_revision(saved_at: &str) -> Option<String> {
    let midnight = || {
        let is_plain_date = saved_at.len() == "2026-01-02".len();
        let day: Date = is_plain_date.then(|| saved_at.parse().ok())??;
        TimeZone::UTC
            .to_timestamp(day.to_datetime(Time::midnight()))
            .ok()
    };
    let time = saved_at.parse::<Timestamp>().ok().or_else(midnight)?;
    u64::try_from(time.as_millisecond()).ok().map(base_36)
}

/// A version's part of its address: `v3`, or `v3.r` and its revision.
#[must_use]
pub fn version_url_segment(number: Number, revision: Option<&str>) -> String {
    let folder = version_folder(number);
    match js::filled(revision) {
        Some(revision) => format!("{folder}.r{revision}"),
        None => folder,
    }
}

/// The version such a part of an address names.
#[must_use]
pub fn version_of_url_segment(segment: &str) -> Option<u32> {
    let Some((folder, revision)) = segment.split_once(".r") else {
        return version_of_folder(segment);
    };
    let is_revision = (1..=12).contains(&revision.len())
        && revision
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9'));
    if is_revision {
        version_of_folder(folder)
    } else {
        None
    }
}

/// What each file of a version holds, by a hash, or `None` for one too large to hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionDigest {
    pub files: IndexMap<String, Option<String>>,
}

/// Reads a digest, or `None` when any part of it is something else.
#[must_use]
pub fn parse_version_digest(value: &Value) -> Option<VersionDigest> {
    let files = value.as_object()?.get("files")?.as_object()?;
    let files = files.iter().map(|(file, hash)| match hash {
        Value::Null => Some((file.clone(), None)),
        Value::String(hash) => Some((file.clone(), Some(hash.clone()))),
        _ => None,
    });
    Some(VersionDigest {
        files: files.collect::<Option<_>>()?,
    })
}

/// A version's number, when the value is one.
#[must_use]
pub fn version_number(value: &Value) -> Option<Number> {
    let number = value.as_f64()?;
    (number.fract() == 0.0 && (1.0..=9_999_999.0).contains(&number)).then(|| number.into())
}

/// The text under a key, or `None` when it holds something else.
fn text_of(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key)?.as_str().map(str::to_owned)
}

/// The value of a union under a key, or `None` when it holds something else.
fn known_of<T: StringEnum>(record: &Map<String, Value>, key: &str) -> Option<T> {
    T::from_text(record.get(key)?.as_str()?)
}

/// Reads where an artifact was published, or `None` when there is no http(s) link to a version.
#[must_use]
pub fn parse_published(value: &Value) -> Option<LocalArtifactPublished> {
    let published = value.as_object()?;
    let url = text_of(published, "url").filter(|url| is_web_address(url))?;
    let files = published.get("files").and_then(Value::as_array);
    Some(LocalArtifactPublished {
        url,
        version: version_number(published.get("version")?)?,
        form: known_of::<LocalArtifactPublishedForm>(published, "form").map(Into::into),
        files: files.map(|files| {
            let names = files.iter().filter_map(Value::as_str);
            names.map(str::to_owned).collect()
        }),
        account_id: text_of(published, "accountId").filter(|account| !account.is_empty()),
        published_at: text_of(published, "publishedAt").unwrap_or_default(),
    })
}

fn is_web_address(url: &str) -> bool {
    ["http://", "https://"].iter().any(|scheme| {
        let start = url.get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    })
}

/// What tells one Publish button from another.
#[must_use]
pub fn publish_button_key(
    project_id: &str,
    task_id: &str,
    artifact_id: &str,
    version: Number,
) -> String {
    format!("{project_id}:{task_id}:{artifact_id}:{version}")
}

/// The number of the newest version, or `None` while only the Original exists.
#[must_use]
pub fn latest_version(artifact: &LocalArtifact) -> Option<Number> {
    artifact.versions.last().map(|version| version.number)
}

/// The PDF file the shown version is, or `None` when it is a page or a canvas.
#[must_use]
pub fn shown_pdf<'artifact>(
    artifact: &'artifact LocalArtifact,
    shown: Option<&ViewerVersionRef>,
) -> Option<&'artifact str> {
    match shown? {
        ViewerVersionRef::Original(_) => {
            let original = artifact.original.as_ref();
            original
                .filter(|original| original.kind == LocalArtifactOriginalKind::Pdf)
                .and_then(|original| original.file.as_deref())
        }
        ViewerVersionRef::Number(number) => {
            let mut versions = artifact.versions.iter();
            versions
                .find(|version| version.number == *number)?
                .pdf
                .as_deref()
        }
    }
}

/// What the board lists of an artifact.
#[must_use]
pub fn summarize_local_artifact(artifact: &LocalArtifact) -> LocalArtifactSummary {
    let original = artifact.original.as_ref();
    LocalArtifactSummary {
        id: artifact.id.clone(),
        name: artifact.name.clone(),
        kind: artifact.kind.clone(),
        latest_version: latest_version(artifact),
        original_kind: original.map(|original| original.kind.clone()),
        original_url: original.and_then(|original| original.url.clone()),
        published: artifact
            .published
            .as_ref()
            .map(|published| LocalArtifactPublished {
                files: None,
                ..published.clone()
            }),
        created_at: artifact.created_at.clone(),
        updated_at: artifact.updated_at.clone(),
    }
}

/// Whether the artifact only holds a sign-in or error page that an older build saved in place of its link.
#[must_use]
pub fn never_copied(artifact: &LocalArtifact) -> bool {
    let original = artifact.original.as_ref();
    artifact.versions.is_empty()
        && original
            .is_some_and(|original| original.stand_in == Some(true) && original.url.is_some())
}

/// A link as the browser writes it, so two spellings of one address are the same text.
#[must_use]
pub fn link_key(link: &str) -> String {
    let link = js::trim(link);
    Url::parse(link).map_or_else(|_| link.to_owned(), String::from)
}

/// A local artifact or its summary: what may be a copy of a link.
pub trait LinkCopy {
    fn id(&self) -> &str;
    /// UTC ISO 8601.
    fn created_at(&self) -> &str;
    /// The link the Original was copied from.
    fn source_url(&self) -> Option<&str>;
}

impl LinkCopy for LocalArtifact {
    fn id(&self) -> &str {
        &self.id
    }

    fn created_at(&self) -> &str {
        &self.created_at
    }

    fn source_url(&self) -> Option<&str> {
        self.original.as_ref()?.url.as_deref()
    }
}

impl LinkCopy for LocalArtifactSummary {
    fn id(&self) -> &str {
        &self.id
    }

    fn created_at(&self) -> &str {
        &self.created_at
    }

    fn source_url(&self) -> Option<&str> {
        self.original_url.as_deref()
    }
}

/// A task's links and local artifacts, paired.
#[derive(Debug)]
pub struct LinkCopies<'copies, Copy> {
    /// The newest copy of each link that has one.
    pub copy_by_link: IndexMap<String, &'copies Copy>,
    /// The artifacts that are no link's copy, which get a card of their own.
    pub own_cards: Vec<&'copies Copy>,
}

/// Pairs each link with the newest local copy of it, so the two show as one.
#[must_use]
pub fn pair_links_with_copies<'copies, Copy: LinkCopy>(
    links: &[impl AsRef<str>],
    copies: &'copies [Copy],
) -> LinkCopies<'copies, Copy> {
    let mut newest_by_key: HashMap<String, &Copy> = HashMap::new();
    for copy in copies {
        let Some(source) = js::filled(copy.source_url()) else {
            continue;
        };
        let held = newest_by_key.entry(link_key(source)).or_insert(copy);
        if copy.created_at() > held.created_at() {
            *held = copy;
        }
    }
    let mut copy_by_link = IndexMap::new();
    let mut paired = HashSet::new();
    for link in links.iter().map(AsRef::as_ref) {
        if let Some(copy) = newest_by_key.get(&link_key(link)) {
            copy_by_link.insert(link.to_owned(), *copy);
            paired.insert(copy.id());
        }
    }
    let own_cards = copies.iter().filter(|copy| !paired.contains(copy.id()));
    LinkCopies {
        own_cards: own_cards.collect(),
        copy_by_link,
    }
}

fn read_summary(candidate: &Value) -> Option<LocalArtifactSummary> {
    let candidate = candidate.as_object()?;
    Some(LocalArtifactSummary {
        id: text_of(candidate, "id").filter(|id| is_local_artifact_id(id))?,
        name: text_of(candidate, "name")?,
        kind: known_of::<LocalArtifactKind>(candidate, "kind")?.into(),
        latest_version: candidate.get("latestVersion").and_then(version_number),
        original_kind: known_of::<LocalArtifactOriginalKind>(candidate, "originalKind")
            .map(Into::into),
        original_url: text_of(candidate, "originalUrl"),
        published: candidate.get("published").and_then(parse_published),
        created_at: text_of(candidate, "createdAt").unwrap_or_default(),
        updated_at: text_of(candidate, "updatedAt").unwrap_or_default(),
    })
}

/// Reads a task's `local_artifacts` column. An entry that is no summary is left out.
#[must_use]
pub fn parse_local_artifact_summaries(text: Option<&str>) -> Vec<LocalArtifactSummary> {
    let value = js::filled(text).and_then(js::parse_json);
    let entries = value
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    entries.filter_map(read_summary).collect()
}

/// A name an agent or a person gave an artifact, on one line and cut to its most, or `None` for no name.
#[must_use]
pub fn clean_artifact_name(name: &str) -> Option<String> {
    let one_line = js::collapse(name, |character| {
        character.is_control() || is_space(character)
    });
    let cut = js::cut_to_string(js::trim(&one_line), MAX_ARTIFACT_NAME_LENGTH);
    js::filled(Some(js::trim(&cut))).map(str::to_owned)
}

/// The versions older than a number, oldest first.
#[must_use]
pub fn versions_before(artifact: &LocalArtifact, number: Number) -> Vec<&LocalArtifactVersion> {
    let versions = artifact.versions.iter();
    let mut older: Vec<_> = versions.filter(|version| version.number < number).collect();
    older.sort_by(|left, right| left.number.get().total_cmp(&right.number.get()));
    older
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn has_the_same_constants() {
        for case in load(CRATE, "local-artifact-constants") {
            case.assert_returns(&json!([
                ARTIFACTS_FOLDER,
                ARTIFACT_RECORD_FILE,
                ORIGINAL_FOLDER,
                MAX_ARTIFACT_FILES,
                MAX_ARTIFACT_FILE_BYTES,
                MAX_ARTIFACT_VERSION_BYTES,
                MAX_ARTIFACT_NAME_LENGTH,
                MAX_TASK_LOCAL_ARTIFACTS,
                VERSION_DIGEST_ROUTE,
                UNNAMED_ORIGINAL,
                MAX_MESSAGE_IMAGES,
            ]));
        }
    }

    #[test]
    fn knows_an_id_a_folder_and_an_address() {
        for case in load(CRATE, "artifact-names-in-paths") {
            let text: String = case.argument(0);
            case.assert_returns(&json!({
                "artifactId": is_local_artifact_id(&text),
                "taskId": is_artifact_task_id(&text),
                "folder": version_of_folder(&text),
                "segment": version_of_url_segment(&text),
                "originalKind": LocalArtifactOriginalKind::from_text(&text).is_some(),
                "linkKey": link_key(&text),
                "name": clean_artifact_name(&text),
            }));
        }
    }

    #[test]
    fn gives_a_version_an_address() {
        for case in load(CRATE, "version-url-segment") {
            let number: Number = case.argument(0);
            let revision = version_revision(&case.argument::<String>(1));
            let segment = version_url_segment(number, revision.as_deref());
            case.assert_returns(&(revision, segment));
        }
    }

    #[test]
    fn reads_no_time_without_a_zone() {
        for time in [
            "2026-12-21T10:00:00",
            "2026-12-21T10:00",
            "2026-12-21 10:00:00.000",
        ] {
            assert_eq!(version_revision(time), None, "{time}");
        }
    }

    #[test]
    fn reads_what_a_file_holds() {
        for case in load(CRATE, "artifact-record-parts") {
            let value: Value = case.argument(0);
            case.assert_returns(&json!({
                "digest": parse_version_digest(&value),
                "published": parse_published(&value),
                "isVersion": version_number(&value).is_some(),
            }));
        }
    }

    #[test]
    fn reads_the_stored_summaries() {
        for case in load(CRATE, "parse-local-artifact-summaries") {
            let text: Option<String> = case.argument(0);
            case.assert_returns(&parse_local_artifact_summaries(text.as_deref()));
        }
    }

    #[test]
    fn sums_an_artifact_up() {
        for case in load(CRATE, "summarize-local-artifact") {
            let artifact: LocalArtifact = case.argument(0);
            let shown: Option<ViewerVersionRef> = case.argument(1);
            let before = match &shown {
                Some(ViewerVersionRef::Number(number)) => versions_before(&artifact, *number),
                _ => Vec::new(),
            };
            case.assert_returns(&json!({
                "summary": summarize_local_artifact(&artifact),
                "latest": latest_version(&artifact),
                "pdf": shown_pdf(&artifact, shown.as_ref()),
                "neverCopied": never_copied(&artifact),
                "before": before.iter().map(|version| version.number).collect::<Vec<_>>(),
                "button": publish_button_key("p", "t", &artifact.id, artifact.next_version),
            }));
        }
    }

    #[test]
    fn pairs_links_with_their_copies() {
        for case in load(CRATE, "pair-links-with-copies") {
            let links: Vec<String> = case.argument(0);
            let copies: Vec<LocalArtifactSummary> = case.argument(1);
            let paired = pair_links_with_copies(&links, &copies);
            let ids = paired
                .copy_by_link
                .iter()
                .map(|(link, copy)| (link, &copy.id));
            let own = paired.own_cards.iter().map(|copy| &copy.id);
            case.assert_returns(&json!({
                "copyByLink": ids.collect::<IndexMap<_, _>>(),
                "ownCards": own.collect::<Vec<_>>(),
            }));
        }
    }
}
