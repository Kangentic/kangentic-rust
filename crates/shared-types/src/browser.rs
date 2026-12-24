//! The Browser pane.

use indexmap::IndexMap;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use crate::Number;
use crate::json::{present, required};
use crate::text_enum::string_enum;

string_enum! {
    pub enum GuestMouseButtonEventButton {
        Back = "back",
        Forward = "forward",
    }
}

string_enum! {
    pub enum GuestMouseButtonEventPhase {
        Down = "down",
        Up = "up",
    }
}

/// A mouse back/forward press inside a Browser pane's guest page, forwarded from main.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestMouseButtonEvent {
    pub web_contents_id: Number,
    pub button: GuestMouseButtonEventButton,
    pub phase: GuestMouseButtonEventPhase,
    /// `Date.now()` in the MAIN process, when the button actually moved.
    pub at: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BrowserPickedElementRect {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPickedElementAncestor {
    pub tag_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub classes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPickedElement {
    pub selector: String,
    pub tag_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub classes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aria_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accessible_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub rect: BrowserPickedElementRect,
    pub computed_styles: IndexMap<String, String>,
    #[serde(rename = "outerHTML")]
    pub outer_html: String,
    pub ancestors: Vec<BrowserPickedElementAncestor>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCaptureInput {
    pub session_id: String,
    pub task_id: String,
    /// The project the pane's TASK belongs to (`retainedProjectId ?? projectId`), so a pane in a
    /// backgrounded project writes its captures into its own project.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<Option<String>>,
    /// The agent's working directory (task.worktree_path ?? project.path).
    pub cwd: String,
    pub url: String,
    pub png_base64: String,
    /// The user's numbered annotations, in order.
    pub annotations: Vec<BrowserAnnotationSendInput>,
    /// The page's viewport in CSS px and its scroll offset when the screenshot was taken.
    #[serde(deserialize_with = "required")]
    pub viewport: Option<BrowserAnnotationViewport>,
    pub selected_text: String,
    pub note: String,
}

/// One point of a drawn stroke, in CSS px of the whole page (document coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BrowserAnnotationPoint {
    pub x: Number,
    pub y: Number,
}

pub type BrowserAnnotationStroke = Vec<BrowserAnnotationPoint>;

/// One thing an annotation points at: an element the user selected, or a drawing (one or more
/// strokes that touch).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrowserAnnotationItem {
    Element {
        id: String,
        element: BrowserPickedElement,
    },
    Drawing {
        id: String,
        strokes: Vec<BrowserAnnotationStroke>,
    },
    /// One with another tag, or with fields that do not fit its tag, kept as it was read.
    #[serde(untagged)]
    Unknown(Value),
}

/// Writes `id` before `kind`, as the original builds an item. A derived tag always comes first.
impl Serialize for BrowserAnnotationItem {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut item = match self {
            Self::Element { .. } | Self::Drawing { .. } => {
                serializer.serialize_struct("BrowserAnnotationItem", 3)?
            }
            Self::Unknown(value) => return value.serialize(serializer),
        };
        match self {
            Self::Element { id, element } => {
                item.serialize_field("id", id)?;
                item.serialize_field("kind", "element")?;
                item.serialize_field("element", element)?;
            }
            Self::Drawing { id, strokes } => {
                item.serialize_field("id", id)?;
                item.serialize_field("kind", "drawing")?;
                item.serialize_field("strokes", strokes)?;
            }
            Self::Unknown(_) => {}
        }
        item.end()
    }
}

/// One annotation: a note and everything it points at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserAnnotation {
    pub id: String,
    pub note: String,
    /// The page the annotation's first item was made on.
    pub url: String,
    pub items: Vec<BrowserAnnotationItem>,
    /// The latest capture of the visible page taken while an item joined this annotation, sent when
    /// the annotation is out of view at Send time.
    #[serde(deserialize_with = "required")]
    pub capture_id: Option<String>,
}

/// An annotation session saved per task, so a restart or crash loses nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserAnnotationDraft {
    pub version: Number,
    pub annotations: Vec<BrowserAnnotation>,
    #[serde(deserialize_with = "required")]
    pub active_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserAnnotationViewport {
    pub width: Number,
    pub height: Number,
    pub scroll_x: Number,
    pub scroll_y: Number,
}

/// An annotation as Send hands it to main, numbered and with its page state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserAnnotationSendInput {
    pub number: Number,
    pub note: String,
    pub url: String,
    /// False when none of its elements could be found on the page at Send time.
    pub on_page: bool,
    /// True when one of its items is inside the screenshot Send takes.
    pub in_viewport: bool,
    pub items: Vec<BrowserAnnotationItem>,
    /// The capture to send for an annotation that is not in the screenshot.
    #[serde(deserialize_with = "required")]
    pub capture_id: Option<String>,
}

string_enum! {
    pub enum BrowserPaneVisibility {
        Showing = "showing",
        Hidden = "hidden",
        Parked = "parked",
        Offscreen = "offscreen",
    }
}

string_enum! {
    pub enum BrowserPaneOpenPurpose {
        ForUser = "for-user",
        OwnWork = "own-work",
    }
}

/// A Command Terminal slot's Browser layout, saved per project and slot so the pane comes back
/// after a restart and in the detached Command Terminal window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CommandTerminalBrowserState {
    pub open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPaneRegisterInput {
    /// The agent session this pane serves (the registry records it as the surface's
    /// `ownerSessionId`; the surface HANDLE is minted by main).
    pub session_id: String,
    pub task_id: String,
    #[serde(deserialize_with = "required")]
    pub project_id: Option<String>,
    /// The guest webview id from `webview.getWebContentsId()`.
    pub web_contents_id: Number,
    #[serde(deserialize_with = "required")]
    pub url: Option<String>,
    /// Where the pane is at registration time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<BrowserPaneVisibility>,
}

string_enum! {
    pub enum BrowserViewportOverrideMechanism {
        DeviceEmulation = "device-emulation",
        WindowResize = "window-resize",
        LaneResize = "lane-resize",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BrowserViewportOverrideRequested {
    pub width: Number,
    pub height: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BrowserViewportOverrideMeasured {
    pub width: Number,
    pub height: Number,
}

/// The viewport an agent has imposed on a Browser surface, as the renderer sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserViewportOverride {
    /// Which mechanism produced it.
    pub mechanism: BrowserViewportOverrideMechanism,
    pub requested: BrowserViewportOverrideRequested,
    pub measured: BrowserViewportOverrideMeasured,
    pub device_scale_factor: Number,
    /// ISO 8601 UTC.
    pub applied_at: String,
}

/// One owner's browser page running offscreen, as main reports it to every window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserOffscreenSurface {
    /// A task id, or a Command Terminal owner key.
    pub task_id: String,
    /// An agent is driving the page.
    pub driving: bool,
}

string_enum! {
    pub enum BrowserDownloadDoneState {
        Completed = "completed",
        Cancelled = "cancelled",
        Interrupted = "interrupted",
    }
}

/// A finished Browser-pane download, reported to the renderer so it can toast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserDownloadDone {
    /// Basename actually written, which may carry a ` (n)` dedupe suffix.
    pub file_name: String,
    /// Absolute path, for the toast's "Show in folder" action.
    pub file_path: String,
    /// Electron's `DownloadItem` terminal state.
    pub state: BrowserDownloadDoneState,
}

string_enum! {
    /// Why a Browser pane page stopped, in the two words the user and the agent are given (task
    /// #1226, decision 48 in the embedded browser decision log).
    pub enum BrowserCrashKind {
        OutOfMemory = "out-of-memory",
        Crashed = "crashed",
    }
}

string_enum! {
    pub enum GuestBrowserShortcut {
        BrowserInspect = "browser.inspect",
    }
}

/// How long opening a pane waits for its page, in milliseconds. A window born parked is kept at least this
/// long.
pub const BROWSER_PANE_OPEN_TIMEOUT_MS: u64 = 10_000;

/// The longest reason an agent can give for opening a pane, in UTF-16 units.
pub const BROWSER_PANE_REASON_MAX_LENGTH: usize = 80;
