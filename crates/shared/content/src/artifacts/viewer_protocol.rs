//! `src/shared/artifacts/artifact-viewer-protocol.ts`: what the Artifacts view and the canvas viewer page say
//! to each other.
//!
//! The view calls [`ViewerCommands`] on [`VIEWER_GLOBAL`] in the viewer's page, and reads [`ViewerEvent`]s
//! from its `next()`. The JSON is the contract.

use std::future::Future;

use indexmap::IndexMap;
use kangentic_shared_types::{
    Is, LocalArtifactKind, Number, ViewerFit, ViewerRect, ViewerVersionRef,
    ViewerVersionRefOriginal,
};
use serde::{Deserialize, Serialize};

use crate::js;
use kangentic_shared_types::text_enum;

text_enum! {
    pub enum ViewerTheme {
        Dark = "dark",
        Light = "light",
    }
}

/// Where the canvas stands: the layer's offset from the view's top left in screen pixels, and its zoom.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewerViewState {
    pub x: Number,
    pub y: Number,
    pub zoom: Number,
    /// This fit is on: the boards are fitted again whenever they or the view change size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<ViewerFit>,
}

/// A place on the canvas, with the board it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerPlace {
    #[serde(flatten)]
    pub view: ViewerViewState,
    /// The file of the board whose own Fit is on, which is fitted again the same way. Never beside a `fit`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit_board: Option<String>,
    /// The file of the board last fitted, once that Fit is off: the canvas still reaches as far as the Fit had put
    /// it. Never beside `fit_board`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest_board: Option<String>,
}

impl From<ViewerViewState> for ViewerPlace {
    fn from(view: ViewerViewState) -> Self {
        Self {
            view,
            fit_board: None,
            rest_board: None,
        }
    }
}

/// Text the viewer draws, in the reader's language. One that is missing keeps the page's own.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerLabels {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<String>,
    /// The button on a board's tab that zooms to that board.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<String>,
    /// The title over the Original while v1 draws itself beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    /// The button beside Play that copies the board as an image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// The chip beside the title of a board that is drawn as a wireframe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wireframe: Option<String>,
    /// The chip beside a board's title while its decision has no pick.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// The chip beside a board's title once one of its options is picked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    /// Play's tip, which says that the board then takes clicks and keys.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play_tip: Option<String>,
    /// Its tip on the live board. The Esc chip follows only while Escape would leave the board.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leave_tip: Option<String>,
    /// Fit's tip.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit_tip: Option<String>,
}

/// Room the view's own floating controls take, so a board opens and stops clear of them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewerInsets {
    pub top: Number,
    pub bottom: Number,
}

/// The app theme's colors, which the page cannot read for itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerThemeColors {
    pub background: String,
    pub dot: String,
    /// A board tab's text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<String>,
    /// A board tab's edge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
    /// The dots while the Designer works.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerShowRequest {
    pub version: ViewerVersionRef,
    /// Without one, a canvas when the version has a `canvas.json`, else a page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<LocalArtifactKind>,
    /// Where to put the canvas, when the view remembers a place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewerPlace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<ViewerLabels>,
    /// The PDF the version is, by its file in the version's folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf: Option<String>,
    /// The version's revision (`version_revision`), so a version its build replaced loads fresh.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Draw the Original, faded and unmarked, to the right of the boards.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beside: Option<ViewerVersionRefOriginal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub insets: Option<ViewerInsets>,
    /// Motion is off in the app, so the page's own zoom keys jump too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduce_motion: Option<bool>,
}

/// A PDF's file name the viewer may frame without a sandbox: one file in its folder, ending in `.pdf`.
#[must_use]
pub fn is_viewer_pdf_file(name: &str) -> bool {
    let is_pdf = name
        .len()
        .checked_sub(4)
        .and_then(|start| name.get(start..))
        .is_some_and(|ending| ending.eq_ignore_ascii_case(".pdf"));
    is_pdf && !name.contains(['\\', '/']) && js::length(name) <= 200
}

text_enum! {
    /// Why the viewer could not show a version.
    pub enum ViewerShowFailure {
        NoToken = "no_token",
        NotFound = "not_found",
        BadManifest = "bad_manifest",
        LoadFailed = "load_failed",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ViewerShowResult {
    Shown {
        ok: Is<true>,
        kind: LocalArtifactKind,
        boards: Number,
    },
    Failed {
        ok: Is<false>,
        reason: ViewerShowFailure,
        detail: Option<String>,
    },
}

/// A point on a board, in the board's own CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewerPoint {
    pub x: Number,
    pub y: Number,
}

/// One numbered mark the viewer draws on a board: the boxes of the elements clicks picked, the strokes
/// drags drew, or both. The view owns the marks and hands them over whole on every change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewerMark {
    /// The note's number, drawn on its badge.
    pub number: Number,
    pub board: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rects: Option<Vec<ViewerRect>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strokes: Option<Vec<Vec<ViewerPoint>>>,
    /// The mark made since the last note, waiting for the note that takes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<bool>,
}

/// Where a drawn mark is in the page now, so the view can put its note field beside it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewerMarkPlace {
    pub number: Number,
    pub pending: bool,
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

/// Every drawn mark's place, in the page's CSS pixels, and the page's size in them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewerMarkPlaces {
    pub width: Number,
    pub height: Number,
    pub marks: Vec<ViewerMarkPlace>,
}

/// The most strokes one mark keeps.
pub const VIEWER_MAX_STROKES: usize = 40;
/// The most points one mark keeps: a scribble is never a megabyte of JSON.
pub const VIEWER_MAX_STROKE_POINTS: usize = 600;

/// `MouseEvent.button` of a mouse's back button.
pub const MOUSE_BACK_BUTTON: i16 = 3;
/// `MouseEvent.button` of a mouse's forward button.
pub const MOUSE_FORWARD_BUTTON: i16 = 4;

/// What happened in the viewer's page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ViewerEvent {
    Loaded {
        version: ViewerVersionRef,
        kind: LocalArtifactKind,
        boards: Number,
    },
    /// The mouse's back button was pressed over the canvas or a live board.
    Back,
    /// Enter, or Ctrl+Enter (Cmd on a Mac), was pressed with the canvas focused: send every note.
    Send,
    Failed {
        version: Option<ViewerVersionRef>,
        reason: ViewerShowFailure,
        detail: Option<String>,
    },
    View(ViewerPlace),
    /// A pan, a zoom or a glide began. A `View` follows once it rests.
    Moving,
    /// A note's mark was clicked.
    Mark {
        number: Number,
    },
    /// A board was made live, so its page takes the pointer, or none is any more.
    Live {
        board: Option<Number>,
    },
    /// A drag drew this stroke, in the pixels of the board it belongs to. It can reach past that board's
    /// edges, and the board's size says where they are.
    Stroke {
        board: Number,
        board_title: String,
        points: Vec<ViewerPoint>,
        board_width: Number,
        board_height: Number,
    },
    /// A click on a still board, to pick the element under it. `frame_url` is the board frame's address.
    Pick {
        /// The viewer always names it. The original reads a pick without one too.
        #[serde(default)]
        pick_id: Number,
        board: Number,
        board_title: String,
        x: Number,
        y: Number,
        frame_url: String,
    },
    /// The click that sent this pick became a double click, which makes the board live: undo the pick.
    PickWithdrawn {
        pick_id: Number,
    },
    /// A box drawn on a still board, to pick the outermost elements it holds whole.
    Box {
        board: Number,
        board_title: String,
        rect: ViewerRect,
        frame_url: String,
    },
    /// A tool's shortcut was pressed with the canvas focused.
    Tool {
        tool: ViewerPressedTool,
    },
    /// Escape was pressed on the canvas or in a live board, with a tool lit or nothing on the canvas to undo, so
    /// the view decides what it does.
    Escape {
        /// A live board sent it, which its page can forge.
        #[serde(skip_serializing_if = "Option::is_none")]
        from_board: Option<Is<true>>,
    },
    /// A zoom shortcut was pressed with the canvas focused.
    ZoomKey {
        zoom: ViewerZoomKey,
    },
    /// The shortcut that shows and hides the view was pressed with the canvas focused.
    ToggleView,
    /// Copy, beside Play on a board's tab, was pressed.
    CopyBoard {
        board: Number,
    },
    /// In Select: a click on the canvas off every board, or on the Original beside one.
    PickMissed,
    /// While view only: a click that dragged nothing.
    ViewClick,
    /// While view only: a key the Timeline answers to, pressed with the canvas focused.
    ViewKey {
        key: ViewerViewKey,
    },
    /// A note's mark on a board was right-clicked at this point of the page, for its menu.
    BoardMenu {
        board: Number,
        mark: Number,
        x: Number,
        y: Number,
    },
    /// A press or a key in the page while that menu was open, which closes it.
    BoardMenuDismiss,
}

text_enum! {
    pub enum ViewerViewKey {
        Left = "left",
        Right = "right",
        Enter = "enter",
        Escape = "escape",
    }
}

text_enum! {
    /// The canvas toolbar's choice.
    pub enum ViewerTool {
        /// A drag draws from anywhere, and a click does nothing.
        Draw = "draw",
        /// A click picks one element, and a drag boxes the outermost elements it holds whole.
        Select = "select",
        /// A drag moves the canvas, and a click does nothing.
        None = "none",
    }
}

text_enum! {
    /// A tool a toolbar button or a shortcut turns on. The buttons are in this order, and so are their
    /// shortcuts.
    pub enum ViewerPressedTool {
        Draw = "draw",
        Select = "select",
    }
}

impl From<ViewerPressedTool> for ViewerTool {
    fn from(tool: ViewerPressedTool) -> Self {
        match tool {
            ViewerPressedTool::Draw => Self::Draw,
            ViewerPressedTool::Select => Self::Select,
        }
    }
}

text_enum! {
    /// A part of the zoom control a shortcut presses: the percentage, or one of the fits.
    pub enum ViewerZoomKey {
        Reset = "reset",
        Width = "width",
        View = "view",
    }
}

/// The shortcuts a key pressed on the canvas is matched against, as the person bound them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerToolKeys {
    pub combos: IndexMap<ViewerPressedTool, String>,
    /// The zoom control's, which work while nothing can be marked too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<IndexMap<ViewerZoomKey, String>>,
    /// The view's own toggle, which the canvas passes on whenever it is sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toggle_view: Option<String>,
    /// Whether Mod is Cmd.
    pub is_mac: bool,
}

/// What [`VIEWER_GLOBAL`] does in the viewer's page.
pub trait ViewerCommands {
    fn show(&self, request: ViewerShowRequest) -> impl Future<Output = ViewerShowResult>;
    /// The events since the last call, or none after about 20 seconds.
    fn next(&self) -> impl Future<Output = Vec<ViewerEvent>>;
    fn get_view(&self) -> ViewerPlace;
    fn set_view(&self, view: ViewerPlace) -> bool;
    /// Glides back to 100%, the column centered. Answers with the view it ends at.
    fn reset(&self, reduce_motion: bool) -> ViewerPlace;
    /// Glides to every board at once, and fits again whenever they or the view change size, until a drag or
    /// a zoom.
    fn fit_view(&self, reduce_motion: bool) -> ViewerPlace;
    /// The same with the boards as wide as the view, at the same place down the canvas.
    fn fit_width(&self, reduce_motion: bool) -> ViewerPlace;
    fn set_insets(&self, insets: ViewerInsets);
    fn zoom_by(&self, factor: f64);
    fn set_live(&self, board: Option<usize>);
    fn set_theme(&self, theme: ViewerTheme, colors: Option<ViewerThemeColors>);
    /// Draws these marks in place of the last set.
    fn set_marks(&self, marks: Vec<ViewerMark>);
    /// Whether a press on a board draws or picks. Off, it drags the canvas.
    fn set_marking(&self, on: bool);
    fn set_tool(&self, tool: ViewerTool);
    fn set_tool_keys(&self, keys: ViewerToolKeys);
    /// While the Timeline is open: a drag moves the canvas and nothing marks it.
    fn set_view_only(&self, on: bool);
    /// Whether the Designer works, which the dots of the canvas say. The first after a load shows at once. Later ones fade.
    fn set_designer_working(&self, on: bool, reduce_motion: bool);
    /// Whether the page draws the edge of that sign too. The app asks for it where the page is a window over the app's
    /// own. It takes it away for the time of a picture, and the answer comes when it is off the screen.
    fn set_designer_edge(&self, on: bool) -> impl Future<Output = bool>;
    /// A saved picture over the first board until the next version is drawn, or `None` to take it away.
    fn show_picture(&self, data_url: Option<String>);
    fn mark_places(&self) -> ViewerMarkPlaces;
    /// Moves the canvas to the mark with this number and makes it pop. False when no such mark is drawn.
    fn glide_to(&self, number: Number, reduce_motion: bool) -> bool;
    /// Moves the canvas at once so that every mark shows whole, zooming out only as far as that needs.
    /// Answers once the moved view has painted: true when it moved.
    fn show_marks(&self) -> impl Future<Output = bool>;
    /// Puts the view back where it was before `show_marks` moved it. `None` when there is nothing to put
    /// back.
    fn return_from_marks(&self) -> Option<ViewerPlace>;
}

/// The viewer's own partition, in memory only, and never a task's browser jar.
pub const ARTIFACT_VIEWER_PARTITION: &str = "kng-artifacts";

/// The global the viewer's page defines.
pub const VIEWER_GLOBAL: &str = "__kngViewer";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::assert_round_trips;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn has_the_same_constants() {
        for case in load(CRATE, "viewer-constants") {
            case.assert_returns(&json!({
                "failures": ViewerShowFailure::ALL,
                "maxStrokes": VIEWER_MAX_STROKES,
                "maxStrokePoints": VIEWER_MAX_STROKE_POINTS,
                "back": MOUSE_BACK_BUTTON,
                "forward": MOUSE_FORWARD_BUTTON,
                "tools": ViewerTool::ALL,
                "pressedTools": ViewerPressedTool::ALL,
                "zoomKeys": ViewerZoomKey::ALL,
                "partition": ARTIFACT_VIEWER_PARTITION,
                "global": VIEWER_GLOBAL,
            }));
        }
    }

    #[test]
    fn reads_and_writes_every_message() {
        assert_round_trips::<ViewerEvent>("viewer-events");
        assert_round_trips::<ViewerEvent>("newer/viewer-events");
        assert_round_trips::<ViewerShowRequest>("newer/viewer-show-requests");
        assert_round_trips::<ViewerShowResult>("viewer-show-results");
        assert_round_trips::<ViewerToolKeys>("viewer-tool-keys");
        assert_round_trips::<ViewerMarkPlaces>("viewer-mark-places");
        assert_round_trips::<ViewerThemeColors>("viewer-theme-colors");
        assert_round_trips::<ViewerMark>("viewer-marks");
        assert_round_trips::<ViewerTheme>("viewer-themes");
    }

    #[test]
    fn knows_a_pdf_file() {
        for case in load(CRATE, "is-viewer-pdf-file") {
            case.assert_returns(&is_viewer_pdf_file(&case.argument::<String>(0)));
        }
    }
}
