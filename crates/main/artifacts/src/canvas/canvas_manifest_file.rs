//! The file in a canvas that lists its boards.

use crate::artifacts::outside::WireframeBoard;
use kangentic_shared_content::artifacts::canvas_manifest::{
    CANVAS_MANIFEST_FILE, CanvasBoard, CanvasBoardFidelity, CanvasManifest, MAX_BOARD_WIDTH,
    MIN_BOARD_WIDTH, parse_canvas_manifest,
};
use kangentic_shared_content::artifacts::local_artifacts::latest_version;
use kangentic_shared_domain::js;
use kangentic_shared_types::{LocalArtifact, LocalArtifactKind};

use crate::error::Result;
use crate::store::{ArtifactFileInput, Content, LocalArtifactStore, by_locale};

/// The boards a manifest lists, or none when it is missing or cannot be read.
#[must_use]
pub fn listed_boards(manifest: Option<&[u8]>) -> Vec<CanvasBoard> {
    manifest
        .and_then(|bytes| parse_canvas_manifest(&String::from_utf8_lossy(bytes)).ok())
        .map(|manifest| manifest.boards)
        .unwrap_or_default()
}

/// The boards drawn as wireframes, with their place in the canvas.
#[must_use]
pub fn wireframe_boards_of(boards: &[CanvasBoard]) -> Vec<WireframeBoard> {
    boards
        .iter()
        .enumerate()
        .filter(|(_, board)| board.fidelity == Some(CanvasBoardFidelity::Wireframe))
        .map(|(index, board)| WireframeBoard {
            index,
            title: board.title.clone(),
        })
        .collect()
}

fn newest_save_of(artifact: &LocalArtifact) -> &str {
    artifact
        .versions
        .last()
        .map_or("", |version| version.saved_at.as_str())
}

/// The boards of the canvas of a task that was saved last.
///
/// # Errors
/// When the task's artifacts cannot be read.
pub async fn newest_canvas_boards(
    store: &LocalArtifactStore,
    task_id: &str,
) -> Result<Vec<CanvasBoard>> {
    let mut canvases = store.list(task_id).await?;
    canvases.retain(|artifact| {
        artifact.kind == LocalArtifactKind::Canvas && latest_version(artifact).is_some()
    });
    canvases.sort_by(|left, right| by_locale(newest_save_of(right), newest_save_of(left)));
    let Some((newest, version)) = canvases
        .first()
        .and_then(|newest| Some((newest, latest_version(newest)?)))
    else {
        return Ok(Vec::new());
    };
    let manifest = store
        .read_file(
            task_id,
            &newest.id,
            Content::Version(version),
            CANVAS_MANIFEST_FILE,
        )
        .await?;
    Ok(listed_boards(manifest.as_deref()))
}

/// The nearest width a board may have.
#[must_use]
pub fn allowed_board_width(width: f64) -> f64 {
    js::round(width)
        .max(MIN_BOARD_WIDTH.into())
        .min(MAX_BOARD_WIDTH.into())
}

/// The manifest as the file a canvas holds.
///
/// # Errors
/// Never: a manifest always has a JSON form.
pub fn canvas_manifest_file(manifest: &CanvasManifest) -> Result<ArtifactFileInput> {
    let text = to_pretty_json(manifest)?;
    Ok(ArtifactFileInput::bytes(
        CANVAS_MANIFEST_FILE,
        format!("{text}\n"),
    ))
}

/// `JSON.stringify(value, null, 2)`
pub(crate) fn to_pretty_json<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_value(value)
        .map(|value| js::stringify_pretty(&value))
        .map_err(|error| crate::error::failed(&error.to_string()))
}
