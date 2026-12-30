//! What the page and the core say about the page of a Browser pane. The original has no such messages: its pane is an
//! element of the app's own page, and the element does this by itself.

use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_core_link::Request;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// In the pixels of the glass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// A color over a pane. No opacity takes it away.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PagePaneTint {
    pub color: [u8; 3],
    pub opacity: f64,
    pub fade_ms: u32,
}

/// Where a pane is in its window. The page tells it the window's program and not the core.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PagePanePlace {
    pub bounds: PixelRect,
    /// From the pane's own corner.
    pub cuts: Vec<PixelRect>,
    pub is_shown: bool,
    pub takes_input: bool,
    #[serde(default)]
    pub tint: PagePaneTint,
}

/// Opens a page in the window of the page that asks. It stays out of sight until it is placed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenPane {
    /// The page's own number for it. What the pane tells names it, because that can come before the answer.
    pub key: u64,
    pub src: String,
    pub partition: String,
    pub allows_popups: bool,
    /// Whether it tells what the frames inside it do.
    pub hears_frames: bool,
    /// Whose browser it is. A page of this owner that lives on from another window comes here, and `src` is not loaded.
    /// None for a page that is never handed on.
    #[serde(default)]
    pub owner: Option<PaneOwner>,
    /// A link that was clicked: `src` loads in a page that lives on too.
    #[serde(default)]
    pub loads_src: bool,
}

/// A task or a Command Terminal of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneOwner {
    pub project_id: String,
    pub key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedPane {
    /// `getWebContentsId()`
    pub guest: u32,
    /// The number that names it in the window's program. None where no window can show it.
    pub pane: Option<u64>,
    /// How large a page that lives on is drawn. None for a new one.
    #[serde(default)]
    pub zoom: Option<f64>,
}

impl Request for OpenPane {
    const NAME: &'static str = "pane.open";
    type Answer = OpenedPane;
}

/// The page shows what a pane of this jar is opened from, or shows it no more. The core makes one ahead meanwhile, because
/// making a pane takes the browser longer than all else that the pane's page needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectPane {
    pub partition: String,
    pub is_expected: bool,
}

impl Request for ExpectPane {
    const NAME: &'static str = "pane.expect";
    type Answer = ();
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActOnPane {
    pub key: u64,
    pub act: PageAct,
}

impl Request for ActOnPane {
    const NAME: &'static str = "pane.act";
    type Answer = ();
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PageAct {
    Reload,
    Back,
    Forward,
    Wheel(Wheel),
    Zoom(f64),
    Focus,
    /// The user came to the page with Tab, or with Shift+Tab.
    #[serde(rename_all = "camelCase")]
    TabInto {
        backward: bool,
    },
    Close,
}

/// `loadURL(url)`: the answer comes when the page has loaded, or could not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadInPane {
    pub key: u64,
    pub url: String,
}

impl Request for LoadInPane {
    const NAME: &'static str = "pane.load";
    type Answer = ();
}

/// A turn of the wheel, as the browser has it: down is more.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wheel {
    pub x: f64,
    pub y: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    pub shift: bool,
}

/// `capturePage()`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturePane {
    pub key: u64,
}

impl Request for CapturePane {
    const NAME: &'static str = "pane.capture";
    type Answer = PaneImage;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneImage {
    pub data_url: String,
    pub width: f64,
    pub height: f64,
}

/// A picture to show in place of the page while the app has something over it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneStill {
    pub key: u64,
}

impl Request for PaneStill {
    const NAME: &'static str = "pane.still";
    type Answer = Option<String>;
}

/// `executeJavaScript(script)`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunInPane {
    pub key: u64,
    pub script: String,
}

impl Request for RunInPane {
    const NAME: &'static str = "pane.run";
    type Answer = Value;
}

/// What the page of a pane tells. It goes to the one page of the app that opened it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnPane {
    pub key: u64,
    pub event: PaneTells,
    pub url: Option<String>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

impl Push for OnPane {
    const CHANNEL: &'static str = "pane:told";
    const METHOD: &'static str = "panes.onTold";
}

/// By the names of the element's events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PaneTells {
    DomReady,
    DidNavigate,
    // `None` where the event does not say of which frame it is.
    DidNavigateInPage {
        is_main_frame: Option<bool>,
    },
    DidFrameNavigate {
        is_main_frame: Option<bool>,
    },
    DidStopLoading,
    DidFailLoad {
        code: Option<i32>,
        is_main_frame: Option<bool>,
    },
    /// Only where the page is, and where it can go, is another.
    HistoryChanged,
    RenderProcessGone {
        reason: Option<String>,
    },
    Close,
    Destroyed,
    Focus,
    Blur,
    /// The user went past the page's last control with Tab, or before its first. The app's page has the keyboard again.
    TabbedOut {
        backward: bool,
    },
}
