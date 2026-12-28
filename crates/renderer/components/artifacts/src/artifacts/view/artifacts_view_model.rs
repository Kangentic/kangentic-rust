//! What the Artifacts view reads out of an artifact's record.

use std::cmp::Ordering;

use kangentic_shared_content::artifacts::local_artifacts::{
    LinkCopies, latest_version, link_key, pair_links_with_copies,
};
use kangentic_shared_content::artifacts::task_artifacts::artifact_display_name;
use kangentic_shared_types::{
    LocalArtifact, LocalArtifactOriginalKind, LocalArtifactVersion, Number, TaskArtifact,
    TaskArtifactSource, ViewerVersionRef, ViewerVersionRefOriginal,
};
use kangentic_ui_stores::local_artifacts::ArtifactBuilding;
use serde::Serialize;

/// The Original, as a version to show.
pub const ORIGINAL: ViewerVersionRef =
    ViewerVersionRef::Original(ViewerVersionRefOriginal::Original);

/// Two numbers in rising order.
pub(crate) fn rising(left: Number, right: Number) -> Ordering {
    left.partial_cmp(&right).unwrap_or(Ordering::Equal)
}

/// The saved versions, the newest first.
#[must_use]
pub fn versions_newest_first(artifact: &LocalArtifact) -> Vec<LocalArtifactVersion> {
    let mut versions = artifact.versions.clone();
    versions.sort_by(|left, right| rising(right.number, left.number));
    versions
}

/// What the agent builds now, for the views.
#[derive(Debug, Clone, PartialEq)]
pub struct Building {
    pub session_id: String,
    pub artifact_id: String,
    /// The newest version when the notes went.
    pub latest_at_send: Option<Number>,
}

impl From<&ArtifactBuilding> for Building {
    fn from(building: &ArtifactBuilding) -> Self {
        Self {
            session_id: building.session_id.clone(),
            artifact_id: building.artifact_id.clone(),
            latest_at_send: building.latest_at_send,
        }
    }
}

/// The version on screen: the picked one while it exists, else the newest, else the Original.
#[must_use]
pub fn shown_version(
    artifact: &LocalArtifact,
    picked: Option<&ViewerVersionRef>,
) -> Option<ViewerVersionRef> {
    let exists = match picked {
        Some(ViewerVersionRef::Original(_)) => artifact.original.is_some(),
        Some(ViewerVersionRef::Number(number)) => artifact
            .versions
            .iter()
            .any(|version| version.number == *number),
        None => false,
    };
    if exists {
        return picked.cloned();
    }
    latest_version(artifact)
        .map(ViewerVersionRef::Number)
        .or_else(|| artifact.original.as_ref().map(|_| ORIGINAL))
}

/// The version an agent makes now: the next one, or the one it saved since the message was sent.
#[must_use]
pub fn building_version_of(artifact: &LocalArtifact, latest_at_send: Option<Number>) -> Number {
    latest_version(artifact)
        .filter(|latest| *latest > latest_at_send.unwrap_or(Number::ZERO))
        .unwrap_or(artifact.next_version)
}

/// The size of an artifact with its Original.
#[must_use]
pub fn artifact_bytes(artifact: &LocalArtifact) -> f64 {
    let original = artifact
        .original
        .as_ref()
        .map_or(0.0, |original| original.bytes.get());
    artifact
        .versions
        .iter()
        .fold(original, |total, version| total + version.bytes.get())
}

/// The size of some versions.
#[must_use]
pub fn versions_bytes(versions: &[LocalArtifactVersion]) -> f64 {
    versions
        .iter()
        .fold(0.0, |total, version| total + version.bytes.get())
}

/// Each link of a task with the copy its first open made.
#[must_use]
pub fn pair_links_with_local_copies<'local>(
    links: &[impl AsRef<str>],
    local: &'local [LocalArtifact],
) -> LinkCopies<'local, LocalArtifact> {
    pair_links_with_copies(links, local)
}

/// A link's name while it opens: the task's own, then its copy's, then what the address says.
#[must_use]
pub fn link_name(url: &str, links: &[TaskArtifact], local: &[LocalArtifact]) -> String {
    let key = link_key(url);
    if let Some(on_task) = links.iter().find(|link| link_key(&link.url) == key) {
        return artifact_display_name(on_task);
    }
    let copy = local.iter().find(|artifact| {
        let original = artifact.original.as_ref();
        original
            .and_then(|original| original.url.as_deref())
            .is_some_and(|url| link_key(url) == key)
    });
    copy.map_or_else(
        || {
            artifact_display_name(&TaskArtifact {
                url: url.to_owned(),
                name: None,
                name_from: None,
                source: TaskArtifactSource::User.into(),
                added_at: String::new(),
                account_id: None,
            })
        },
        |artifact| artifact.name.clone(),
    )
}

/// What an artifact's card says it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ArtifactCardKind {
    Version {
        version: Number,
    },
    Original,
    Image,
    Video,
    Audio,
    Text,
    /// A product or a file extension, the same in every language.
    Named {
        name: String,
    },
}

const DOCUMENT_PRODUCTS: [(&str, &str); 3] =
    [("xls", "Excel"), ("doc", "Word"), ("ppt", "PowerPoint")];

fn named(name: &str) -> ArtifactCardKind {
    ArtifactCardKind::Named {
        name: name.to_owned(),
    }
}

/// What an artifact's card says it is: its newest version, or what its Original is.
#[must_use]
pub fn artifact_card_kind(artifact: &LocalArtifact) -> ArtifactCardKind {
    if let Some(version) = latest_version(artifact) {
        return ArtifactCardKind::Version { version };
    }
    let Some(original) = &artifact.original else {
        return ArtifactCardKind::Original;
    };
    let extension = original
        .file
        .as_deref()
        .and_then(|file| file.rsplit_once('.'))
        .map(|(_, extension)| extension.to_lowercase())
        .unwrap_or_default();
    let by_extension = || {
        if extension.is_empty() {
            ArtifactCardKind::Original
        } else {
            named(&format!(".{extension}"))
        }
    };
    match original.kind.known() {
        Some(LocalArtifactOriginalKind::Pdf) => named("PDF"),
        Some(LocalArtifactOriginalKind::Image) => ArtifactCardKind::Image,
        Some(LocalArtifactOriginalKind::Video) => ArtifactCardKind::Video,
        Some(LocalArtifactOriginalKind::Audio) => ArtifactCardKind::Audio,
        Some(LocalArtifactOriginalKind::Text) => match extension.as_str() {
            "md" | "markdown" => named("Markdown"),
            _ => ArtifactCardKind::Text,
        },
        Some(LocalArtifactOriginalKind::Document) => DOCUMENT_PRODUCTS
            .iter()
            .find(|(start, _)| extension.starts_with(start))
            .map_or_else(by_extension, |(_, product)| named(product)),
        Some(LocalArtifactOriginalKind::File) => by_extension(),
        Some(
            LocalArtifactOriginalKind::Web
            | LocalArtifactOriginalKind::Claude
            | LocalArtifactOriginalKind::Figma,
        )
        | None => ArtifactCardKind::Original,
    }
}
