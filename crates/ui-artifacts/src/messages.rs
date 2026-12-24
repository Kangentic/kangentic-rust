//! What the screens here ask the core, and what it tells them.

use kangentic_core_link::{Request, Topic};
use kangentic_shared_types::{
    AppLocale, ArtifactPickedElement, Bytes, LanguageInfo, LocalArtifactUrls, Number, ViewerRect,
    ViewerVersionRef, ipc,
};
use serde::{Deserialize, Serialize};

/// `localArtifacts.urls`: where the view loads an artifact from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactUrls {
    pub task_id: String,
    pub artifact_id: String,
    pub project_id: String,
}

impl Request for ArtifactUrls {
    const NAME: &'static str = ipc::ARTIFACTS_URLS;
    type Answer = LocalArtifactUrls;
}

/// `localArtifacts.copyPicture`: puts a board, or a part of one, on the clipboard. It is `false` when the page
/// could not be drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyPicture {
    pub task_id: String,
    pub artifact_id: String,
    pub project_id: String,
    pub version: ViewerVersionRef,
    pub board: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop: Option<ViewerRect>,
}

impl Request for CopyPicture {
    const NAME: &'static str = ipc::ARTIFACTS_COPY_PICTURE;
    type Answer = bool;
}

/// `localArtifacts.warmAgent`: starts the Design agent before its first message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarmAgent {
    pub task_id: String,
    pub project_id: String,
}

impl Request for WarmAgent {
    const NAME: &'static str = ipc::ARTIFACTS_WARM_AGENT;
    type Answer = ();
}

/// `localArtifacts.showPublishButtons`: every Publish button this window shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowPublishButtons {
    pub keys: Vec<String>,
}

impl Request for ShowPublishButtons {
    const NAME: &'static str = ipc::ARTIFACTS_SHOW_PUBLISH_BUTTONS;
    type Answer = ();
}

/// `localArtifacts.markLiveLinkGuest`: this guest shows a live link, so an Escape in it is passed on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkLiveLinkGuest {
    pub web_contents_id: Number,
}

impl Request for MarkLiveLinkGuest {
    const NAME: &'static str = ipc::ARTIFACTS_LIVE_LINK_GUEST;
    type Answer = ();
}

/// `browser.ensureJar`: the task's sign-ins are in place before its first page loads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnsureJar {
    pub task_id: String,
    pub project_id: String,
}

impl Request for EnsureJar {
    const NAME: &'static str = ipc::BROWSER_JAR_ENSURE;
    type Answer = ();
}

/// `localArtifacts.pickElement`: the element at a point of a board, or with a size what the box holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickElement {
    pub web_contents_id: Number,
    pub frame_url: String,
    pub x: Number,
    pub y: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<Number>,
}

impl Request for PickElement {
    const NAME: &'static str = ipc::ARTIFACTS_PICK_ELEMENT;
    type Answer = Option<ArtifactPickedElement>;
}

/// `localArtifacts.openSettings`: opens Settings > Artifacts in the main window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenSettings {}

impl Request for OpenSettings {
    const NAME: &'static str = ipc::ARTIFACTS_OPEN_SETTINGS;
    type Answer = ();
}

/// `clipboard.saveImage`: saves a PNG beside the pasted ones, and gives its path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveImage {
    pub png_bytes: Bytes,
}

impl Request for SaveImage {
    const NAME: &'static str = ipc::CLIPBOARD_SAVE_IMAGE;
    type Answer = Option<String>;
}

/// `clipboard.readSavedImage`: a saved PNG as a data URL, while it is still there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadSavedImage {
    pub file_path: String,
}

impl Request for ReadSavedImage {
    const NAME: &'static str = ipc::CLIPBOARD_READ_SAVED_IMAGE;
    type Answer = Option<String>;
}

/// `language.getInfo`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GetLanguageInfo {}

impl Request for GetLanguageInfo {
    const NAME: &'static str = ipc::LANGUAGE_GET_INFO;
    type Answer = LanguageInfo;
}

/// `language.setLanguageAndRestart`. It may never be answered, because the app quits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetLanguageAndRestart {
    pub locale: AppLocale,
}

impl Request for SetLanguageAndRestart {
    const NAME: &'static str = ipc::LANGUAGE_SET_AND_RESTART;
    type Answer = ();
}

/// `localArtifacts.onSettingsRequested`: a window of its own asks for Settings > Artifacts. There is no state,
/// and each change is one ask.
pub struct SettingsRequested;

impl Topic for SettingsRequested {
    const NAME: &'static str = ipc::ARTIFACTS_SETTINGS_REQUESTED;
    type State = ();
    type Change = ();
}

/// `localArtifacts.onLiveLinkEscape`: Escape was pressed in the guest with this id. There is no state.
pub struct LiveLinkEscape;

impl Topic for LiveLinkEscape {
    const NAME: &'static str = ipc::ARTIFACTS_LIVE_LINK_ESCAPE;
    type State = ();
    type Change = Number;
}
