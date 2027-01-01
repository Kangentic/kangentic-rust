//! Artifacts an agent saved, their versions and the notes on them.

use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Number, OrUnknown};

string_enum! {
    /// Who put an artifact on a task.
    pub enum TaskArtifactSource {
        User = "user",
        Agent = "agent",
        Publish = "publish",
        Detected = "detected",
    }
}

string_enum! {
    /// Where an artifact's name came from, when nobody chose it: a publish's title, a name another
    /// task in the project gave the same link, or the Markdown link text the link was detected in.
    pub enum TaskArtifactNameFrom {
        Publish = "publish",
        Borrowed = "borrowed",
        Link = "link",
    }
}

/// One link a task keeps as an artifact (#1056): a design, a diagram, a requirements document, a
/// Claude artifact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskArtifact {
    /// The link as written, fragment included.
    pub url: String,
    /// A name a person or an agent gave it, or a publish's title.
    #[serde(deserialize_with = "required")]
    pub name: Option<String>,
    /// Set only for a name nobody chose (see `TaskArtifactNameFrom`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_from: Option<OrUnknown<TaskArtifactNameFrom>>,
    pub source: OrUnknown<TaskArtifactSource>,
    /// When it was added (UTC ISO 8601).
    pub added_at: String,
    /// The agent account the publishing session ran on (task #1248), set only on a `publish` row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

string_enum! {
    /// What a local artifact holds (#1370): one HTML page, or a canvas of boards
    /// (`src/shared/artifacts/canvas-manifest.ts`).
    pub enum LocalArtifactKind {
        Page = "page",
        Canvas = "canvas",
    }
}

string_enum! {
    /// Where a local artifact's Original came from: a web page or claude.ai link saved as HTML, a
    /// Figma link, or a dropped file by what it holds.
    pub enum LocalArtifactOriginalKind {
        Web = "web",
        Claude = "claude",
        Figma = "figma",
        Pdf = "pdf",
        Image = "image",
        Video = "video",
        Audio = "audio",
        Text = "text",
        Document = "document",
        File = "file",
    }
}

/// What a person brought to start an artifact from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalArtifactOriginal {
    pub kind: OrUnknown<LocalArtifactOriginalKind>,
    /// The link it was saved from, for a web page, a claude.ai artifact or Figma.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The file in `original/`, for anything saved there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// A copy an agent can read, beside a file it cannot (a Word, Excel or PowerPoint file):
    /// `readable.md`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readable: Option<String>,
    /// An agent captured it as it stood (`kangentic_artifact_original`), so nothing loads the link
    /// over it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured: Option<bool>,
    /// The page opened but may not be the one the link means (it asks for a password, or gave no
    /// picture).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provisional: Option<bool>,
    /// A sign-in or an error page saved in place of what the link names, by a build before #1470.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stand_in: Option<bool>,
    /// Bytes in `original/`.
    pub bytes: Number,
    pub saved_at: String,
}

/// What copying a link came to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ArtifactLinkCopy {
    Saved { artifact: LocalArtifact },
    Unopened,
}

/// One saved version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalArtifactVersion {
    pub number: Number,
    /// UTC ISO 8601.
    pub saved_at: String,
    /// Bytes in the version folder.
    pub bytes: Number,
    /// The one PDF this version is, by its file beside the page: the view opens it in Chromium's
    /// PDF viewer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf: Option<String>,
    /// What the owner asked for, one entry per note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<Vec<String>>,
    /// Who sent each `prompt` entry, in the same order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_from: Option<Vec<OrUnknown<ArtifactNoteSender>>>,
    /// The record's list of senders could not be read, so nobody can say who sent `prompt`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_from_unknown: Option<bool>,
    /// The id of the column the task was in when this version was saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_in_lane: Option<String>,
}

string_enum! {
    /// Who sent a note on an artifact: the owner in the Artifacts view, or the task's agent
    /// relaying the owner's words.
    pub enum ArtifactNoteSender {
        Owner = "owner",
        TaskAgent = "task_agent",
    }
}

/// A local artifact (#1370), as its `artifact.json` holds it under
/// `<project>/.kangentic/artifacts/<taskId>/<artifactId>/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalArtifact {
    pub id: String,
    pub task_id: String,
    pub name: String,
    /// Set once a person or an agent named it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_chosen: Option<bool>,
    pub kind: OrUnknown<LocalArtifactKind>,
    #[serde(deserialize_with = "required")]
    pub original: Option<LocalArtifactOriginal>,
    /// Oldest first.
    pub versions: Vec<LocalArtifactVersion>,
    /// The number the next save takes.
    pub next_version: Number,
    /// Notes sent since the last new version, which takes them as its `prompt`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_prompt: Option<Vec<String>>,
    /// Who sent each `pendingPrompt` entry, in the same order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_prompt_from: Option<Vec<OrUnknown<ArtifactNoteSender>>>,
    /// As `promptFromUnknown`, for the waiting notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_prompt_from_unknown: Option<bool>,
    /// Where the Design agent last published it, and which version that was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published: Option<LocalArtifactPublished>,
    pub created_at: String,
    pub updated_at: String,
}

string_enum! {
    /// What a publish made: one web page, or a canvas in the host's own format.
    pub enum LocalArtifactPublishedForm {
        Page = "page",
        Canvas = "canvas",
    }
}

/// A local artifact's page on the web.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalArtifactPublished {
    pub url: String,
    pub version: Number,
    /// What the link opens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form: Option<OrUnknown<LocalArtifactPublishedForm>>,
    /// The files it was last given, by path, so an update can take away what it no longer holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// UTC ISO 8601.
    pub published_at: String,
}

/// One local artifact as the board and the task window list it, read from `Task.local_artifacts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalArtifactSummary {
    pub id: String,
    pub name: String,
    pub kind: OrUnknown<LocalArtifactKind>,
    /// The newest version, or null while only the Original exists.
    #[serde(deserialize_with = "required")]
    pub latest_version: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub original_kind: Option<OrUnknown<LocalArtifactOriginalKind>>,
    /// The link the Original was copied from, which pairs it with the task's link of that address.
    #[serde(deserialize_with = "required")]
    pub original_url: Option<String>,
    /// Its page on the web and the version there, or null before a publish.
    #[serde(deserialize_with = "required")]
    pub published: Option<LocalArtifactPublished>,
    pub created_at: String,
    pub updated_at: String,
}

/// Where the Artifacts view loads one local artifact from: the viewer page on Kangentic's loopback
/// server, with a token for this launch in its `a` query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalArtifactUrls {
    pub viewer_url: String,
}

/// A rectangle on one board, in the board's own CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArtifactNoteRect {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

/// A board's width and height, in its own CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArtifactBoardSize {
    pub width: Number,
    pub height: Number,
}

/// One numbered note a person left on an artifact in the Artifacts view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactNoteInput {
    pub number: Number,
    pub text: String,
    /// The board it marks (0-based), or null for a note on the whole artifact or a page.
    #[serde(deserialize_with = "required")]
    pub board: Option<Number>,
    /// The board's title, as the canvas names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_title: Option<String>,
    /// The element a click picked: a CSS selector and the start of its text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element_text: Option<String>,
    /// What a drag drew, or the picked element's box.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rect: Option<ArtifactNoteRect>,
    /// Each separate shape the note drew, in the board's pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn: Option<Vec<ArtifactNoteRect>>,
    /// The board's size when the note drew on it, so the message can say what reaches past its
    /// edges.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_size: Option<ArtifactBoardSize>,
    /// The version the note was written on, when it is not the one the message names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<ViewerVersionRef>,
}

/// An image the owner put in the Design agent's message box: the saved PNG, numbered among the
/// message's images.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactImageInput {
    pub number: Number,
    /// Where `clipboard.saveImage` put it on this computer.
    pub path: String,
}

string_enum! {
    pub enum ArtifactSendInputKind {
        Notes = "notes",
        Edit = "edit",
    }
}

/// What the Artifacts view sends an agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactSendInput {
    pub kind: ArtifactSendInputKind,
    /// The artifact the message is about.
    pub artifact_id: String,
    /// The version the notes were written on, or null with none.
    #[serde(deserialize_with = "required")]
    pub version: Option<ViewerVersionRef>,
    pub notes: Vec<ArtifactNoteInput>,
    /// Images pasted or dropped into the message box.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<ArtifactImageInput>>,
    /// The view with the marks drawn on it, as PNG base64, when it showed a canvas or page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_png_base64: Option<String>,
}

string_enum! {
    pub enum ArtifactSendResultOutcome {
        Sent = "sent",
        Held = "held",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactSendResult {
    /// Pasted into a running agent, or on its way to one that is still starting; or held for the
    /// task's next agent.
    pub outcome: ArtifactSendResultOutcome,
    /// The session that takes it, whose turn end ends the view's building state.
    #[serde(deserialize_with = "required")]
    pub session_id: Option<String>,
    /// Images that did not go: their saved file is gone, or the project's host did not take them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images_not_sent: Option<Vec<Number>>,
}

/// A file dropped on the Artifacts view, brought in as a new artifact's Original.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum ArtifactImportFileInput {
    SourcePath {
        file_name: String,
        source_path: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        import_id: Option<String>,
    },
    DataBase64 {
        file_name: String,
        data_base64: String,
    },
}

/// How much of a dropped file has crossed to a remote project's host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactImportProgress {
    pub import_id: String,
    pub sent_bytes: Number,
    pub total_bytes: Number,
}

/// The pan and zoom of one artifact's canvas, kept per task so a reopen lands where the user left
/// it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactsPlace {
    pub artifact_id: String,
    pub x: Number,
    pub y: Number,
    pub zoom: Number,
    /// This fit was on, so the canvas reopens in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<OrUnknown<ViewerFit>>,
    /// The file of the board whose own Fit was on, so the canvas reopens on that board.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit_board: Option<String>,
    /// The file of the board last fitted, once that Fit is off, so a place past the canvas's edge reopens there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest_board: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalArtifactsChangedEventShows {
    /// Null when the agent named none.
    #[serde(deserialize_with = "required")]
    pub version: Option<ViewerVersionRef>,
}

/// A local artifact was saved or deleted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalArtifactsChangedEvent {
    pub project_id: String,
    pub task_id: String,
    /// The artifact that changed, or null when every artifact of the task went at once (a Done move
    /// under Delete).
    #[serde(deserialize_with = "required")]
    pub artifact_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub version: Option<Number>,
    /// The task moved from one column that runs an agent to another (#1458), so every window
    /// showing it puts its Artifacts view away and shows the task's own agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closes: Option<bool>,
    /// An agent made the task's first artifact, so the task's window opens its Artifacts view on
    /// it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opens: Option<bool>,
    /// An agent asked to show this artifact (`kangentic_artifact_open`): the task's window switches
    /// its Artifacts view to it, at `version` when one is named, whether or not the view is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shows: Option<LocalArtifactsChangedEventShows>,
}

/// A Publish the Design agent is working on: main holds it, so a reopened view still
/// shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactPublishing {
    pub artifact_id: String,
    pub version: Number,
}

string_enum! {
    /// Why a Publish ended with no link.
    pub enum ArtifactPublishFailure {
        NoLink = "no-link",
        AgentExited = "agent-exited",
        TimedOut = "timed-out",
        NotSaved = "not-saved",
    }
}

string_enum! {
    pub enum ArtifactPublishEndedEventOutcome {
        Published = "published",
        Failed = "failed",
    }
}

/// A Publish ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactPublishEndedEvent {
    pub project_id: String,
    pub task_id: String,
    pub artifact_id: String,
    pub version: Number,
    /// The artifact's name and its task's title (null when the task is gone), for the toast that
    /// names them.
    pub artifact_name: String,
    #[serde(deserialize_with = "required")]
    pub task_title: Option<String>,
    /// A window the person can see shows the Publish button for this version, so a page that lands
    /// needs no toast.
    pub button_shown: bool,
    pub outcome: ArtifactPublishEndedEventOutcome,
    /// The page, when published.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<ArtifactPublishFailure>,
}

/// The turn that read a send's notes ended (`artifact-answer-turns.ts`), so the Artifacts view
/// stops showing the version being built.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactBuildEndedEvent {
    pub project_id: String,
    pub task_id: String,
    pub artifact_id: String,
    /// The session the send went to, so a later send's build is never ended by this one.
    pub session_id: String,
}

/// One artifact to add: its link, and optionally a name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskArtifactInput {
    pub url: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<Option<String>>,
    /// Where `name` came from, when nobody chose it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_from: Option<OrUnknown<TaskArtifactNameFrom>>,
    /// The account the link was published from (`TaskArtifact.account_id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskArtifactChangesRenameItem {
    pub url: String,
    #[serde(deserialize_with = "required")]
    pub name: Option<String>,
}

/// A change to a task's artifacts, applied in one write.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TaskArtifactChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add: Option<Vec<TaskArtifactInput>>,
    /// Who is making the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<OrUnknown<TaskArtifactSource>>,
    /// Links to take off the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove: Option<Vec<String>>,
    /// New names by link, always kept over a later publish's title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rename: Option<Vec<TaskArtifactChangesRenameItem>>,
}

string_enum! {
    pub enum ViewerVersionRefOriginal {
        Original = "original",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ViewerVersionRef {
    Number(Number),
    Original(ViewerVersionRefOriginal),
}

string_enum! {
    /// A fit that is on: the boards as wide as the view, or every board at once.
    pub enum ViewerFit {
        Width = "width",
        View = "view",
    }
}

/// A box on a board, in the board's own CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewerRect {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

/// What main found under a click on a board (`ARTIFACTS_PICK_ELEMENT`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactPickedElement {
    pub selector: String,
    /// The start of the element's text, or its accessible name.
    pub text: String,
    /// The element's box, in the board's CSS pixels.
    pub rect: ViewerRect,
}
