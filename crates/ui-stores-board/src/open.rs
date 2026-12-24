//! What the state holds that a part of the app not ported yet owns. `open` in `Cargo.toml` lists them.
//!
//! Only the shapes are here. The crate that owns the rules for one works on this type.

use std::sync::LazyLock;

use kangentic_shared_content::artifacts::viewer_protocol::ViewerPoint;
use kangentic_shared_types::{
    ArtifactBoardSize, GitFileContentResult, Number, ViewerRect, ViewerVersionRef,
};
use serde::{Deserialize, Serialize};

use crate::Shared;

/// An element a person marked on an artifact. This and the four below are in
/// `src/renderer/components/artifacts/view/artifact-notes-model.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactNotePick {
    pub rect: ViewerRect,
    pub selector: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element_text: Option<String>,
}

/// What a note points at on one board of an artifact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactNoteMark {
    pub board: Number,
    pub board_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picks: Option<Vec<ArtifactNotePick>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strokes: Option<Vec<Vec<ViewerPoint>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board_size: Option<ArtifactBoardSize>,
}

/// A picture attached to a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactNoteImage {
    pub path: String,
    pub thumbnail: String,
    pub width: Number,
    pub height: Number,
}

/// A note that is not sent yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactViewNote {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ArtifactNoteImage>,
    pub version: ViewerVersionRef,
    pub mark: Option<ArtifactNoteMark>,
}

/// The notes a person wrote on an artifact and has not sent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ArtifactNotesDraft {
    pub notes: Vec<ArtifactViewNote>,
    pub pending: Option<ArtifactNoteMark>,
}

static EMPTY_NOTES_DRAFT: LazyLock<Shared<ArtifactNotesDraft>> = LazyLock::new(Shared::default);

impl ArtifactNotesDraft {
    /// The one empty draft every artifact without notes has (`EMPTY_NOTES_DRAFT`).
    #[must_use]
    pub fn empty() -> Shared<Self> {
        EMPTY_NOTES_DRAFT.clone()
    }

    /// `isNotesDraftEmpty`.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.pending.is_none()
    }
}

/// One side of an image that changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum DiffImageSide {
    Image {
        size: Number,
        data_url: String,
        width: Number,
        height: Number,
    },
    TooLarge {
        size: Number,
    },
    LfsPointer {
        size: Number,
    },
    Undecodable {
        size: Number,
    },
    Unreadable,
}

/// What each side was when it was read, so that the next read can leave out one that is still the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffImageFingerprints {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffImageContent {
    pub original: Option<DiffImageSide>,
    pub modified: Option<DiffImageSide>,
    pub fingerprints: DiffImageFingerprints,
}

/// Both sides of a file that changed. An SVG has both a text and an image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiffContent {
    pub text: GitFileContentResult,
    pub image: Option<DiffImageContent>,
}
