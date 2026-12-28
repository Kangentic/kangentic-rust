//! What a viewer shows at the moment something in it fails, for the report of that: `diff-viewer-snapshot.ts`. It has
//! counts, scroll positions and line numbers, and no path and no text of a file.

use kangentic_diff_editor::page::{DiffEditor, Side};
use kangentic_diff_editor::ranges::LineRange;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, error_name_of};
use serde_json::{Map, Value, json};

/// What was read of the viewer, or how that failed.
pub type Read<T> = Result<T, CaughtError>;

/// One text of the viewer.
#[derive(Debug, Clone)]
pub struct SideReads {
    pub line_count: Read<Option<usize>>,
    pub scroll_top: Read<i64>,
    pub scroll_height: Read<i64>,
    pub viewport_height: Read<i64>,
    pub visible_ranges: Read<Vec<LineRange>>,
}

#[derive(Debug, Clone)]
pub struct ViewerReads {
    /// `None` while the texts are not compared.
    pub line_change_count: Read<Option<usize>>,
    /// `None` when the viewer is not in the page.
    pub folded_region_count: Read<Option<usize>>,
    pub original: SideReads,
    pub modified: SideReads,
}

/// What `DiffViewer` knows by itself.
#[derive(Debug, Clone)]
pub struct DiffViewerSnapshotState {
    pub view_mode: String,
    pub language: String,
    pub hide_unchanged_regions: bool,
    /// The timer that folds the unchanged lines again is set.
    pub fold_reenable_pending: bool,
    /// It rings right now, so what fails is inside it.
    pub fold_reenable_in_progress: bool,
    pub content_matches: bool,
}

/// `DiffViewerSnapshot`
pub type DiffViewerSnapshot = Map<String, Value>;

/// A read that fails is told too, by the name of the error only.
fn told<T>(read: &Read<T>, value: impl FnOnce(&T) -> Value) -> Value {
    match read {
        Ok(read) => value(read),
        Err(error) => json!(format!("threw: {}", error_name_of(error))),
    }
}

fn format_ranges(ranges: &[LineRange]) -> String {
    let ranges = ranges
        .iter()
        .map(|range| format!("{}-{}", range.start, range.end.saturating_sub(1)));
    ranges.collect::<Vec<_>>().join(",")
}

/// What is sent with the report of a failure.
#[must_use]
pub fn snapshot_diff_viewer(
    reads: &ViewerReads,
    state: &DiffViewerSnapshotState,
) -> DiffViewerSnapshot {
    let mut snapshot = DiffViewerSnapshot::new();
    let mut tell = |name: String, value: Value| {
        snapshot.insert(name, value);
    };
    tell("view_mode".to_owned(), json!(state.view_mode));
    tell("language".to_owned(), json!(state.language));
    for (name, is_so) in [
        ("hide_unchanged_regions", state.hide_unchanged_regions),
        ("fold_reenable_pending", state.fold_reenable_pending),
        ("fold_reenable_in_progress", state.fold_reenable_in_progress),
        ("content_matches", state.content_matches),
    ] {
        tell(name.to_owned(), json!(is_so));
    }
    for (name, count) in [
        ("line_change_count", &reads.line_change_count),
        ("folded_region_count", &reads.folded_region_count),
    ] {
        tell(name.to_owned(), told(count, |count| json!(count)));
    }
    for (side, reads) in [("original", &reads.original), ("modified", &reads.modified)] {
        tell(
            format!("{side}_line_count"),
            told(&reads.line_count, |count| json!(count)),
        );
        for (name, pixels) in [
            ("scroll_top", &reads.scroll_top),
            ("scroll_height", &reads.scroll_height),
            ("viewport_height", &reads.viewport_height),
        ] {
            tell(
                format!("{side}_{name}"),
                told(pixels, |pixels| json!(pixels)),
            );
        }
        tell(
            format!("{side}_visible_ranges"),
            told(&reads.visible_ranges, |ranges| json!(format_ranges(ranges))),
        );
    }
    snapshot
}

/// Reads a viewer. Nothing here fails: in the original a read could meet the failure again that is reported.
#[must_use]
pub fn read_viewer(viewer: &DiffEditor) -> ViewerReads {
    let side = |side: Side| SideReads {
        line_count: Ok(Some(viewer.line_count(side))),
        scroll_top: Ok(viewer.scroll_position(side).1),
        scroll_height: Ok(viewer.scroll_height(side)),
        viewport_height: Ok(viewer.sizes(side).height),
        visible_ranges: Ok(viewer.visible_lines(side)),
    };
    let root = viewer
        .element(Side::Modified)
        .closest(".monaco-diff-editor")
        .ok()
        .flatten();
    let folded =
        root.map(|root| kangentic_ui_common::page::all_in(&root, ".diff-hidden-lines").len());
    ViewerReads {
        line_change_count: Ok(viewer.changes().map(|changes| changes.len())),
        folded_region_count: Ok(folded),
        original: side(Side::Original),
        modified: side(Side::Modified),
    }
}
