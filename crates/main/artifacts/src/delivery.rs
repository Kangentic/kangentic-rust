//! Delivers what the Artifacts view sends: notes on a version, or an Edit of an Original. It goes to the Design
//! agent when one is set, else into the task's running agent, else it is held for one that still starts or for the
//! task's next agent.
//!
//! The view's picture and the owner's images are put where the agent opens them, and are named by path. A held
//! message is text only, because it has no session to keep a file beside.

pub mod answer_turns;
pub mod builds;
pub mod delivery_order;
pub mod messages;
pub mod note_input;
pub mod notes_relay;

use std::sync::Arc;

use crate::artifacts::design_agent_prompt::DesignAgentBriefs;
use crate::artifacts::design_guide_delivery::{DesignGuideDeliveries, GuideConversation};
use crate::artifacts::design_note_id::note_id_of;
use crate::artifacts::outside::{BriefAbout, DesignDeliveries, WireframeBoard};
use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, OptionFuture, join_all};
use kangentic_agent_launch::board_prompts::TaskSendTarget;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_app_traits::{PartError, ProjectDatabases, Sessions, Settings};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::SentSessionMessageRepository;
use kangentic_design_serve::join_design_lines;
use kangentic_shared_content::artifacts::canvas_manifest::CANVAS_MANIFEST_FILE;
use kangentic_shared_content::artifacts::design_guide_changes::design_guide_in_effect;
use kangentic_shared_content::artifacts::local_artifacts::{MAX_MESSAGE_IMAGES, latest_version};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    ArtifactNoteInput, ArtifactNoteSender, ArtifactSendInputKind, ArtifactSendResult,
    ArtifactSendResultOutcome, BoardPromptSendResultOutcome, LocalArtifact,
    LocalArtifactOriginalKind, Number, OrUnknown, Project, ValueLocation, ViewerVersionRef,
};
use serde_json::Value;

use crate::canvas::canvas_manifest_file::{
    listed_boards, newest_canvas_boards, wireframe_boards_of,
};
use crate::delivery::answer_turns::{AnswerSend, AnswerTurns};
use crate::delivery::builds::ArtifactBuilds;
use crate::delivery::delivery_order::DeliveryOrder;
use crate::delivery::messages::{
    MessageBrief, MessageFiles, MessageImage, OwnersInput, build_brief_message, build_edit_message,
    build_notes_message,
};
use crate::delivery::note_input::{checked_notes, checked_version};
use crate::error::{Result, refused};
use crate::originals::brought::from_base64;
use crate::outside::{
    AgentPaste, AgentTerminals, DeliveredFile, HeldFor, HeldMessages, Machine, PastedImages,
    ServeLines, SessionFile, SessionFileTarget, SessionFiles, TaskAgents, in_project, paste_failed,
};
use crate::service::LocalArtifacts;
use crate::store::{Content, LocalArtifactStore};

const MAX_CAPTURE_BYTES: usize = 20 * 1024 * 1024;
/// `AGENT_STARTING_REFUSAL`
pub(crate) const AGENT_STARTING_REFUSAL: &str =
    "The agent is still starting. Try again in a moment.";
const NOTHING_TO_SEND: &str = "Write a note first";
const ARTIFACT_GONE: &str = "That artifact is gone.";

/// The Design agent's session to paste into, started when none runs. `None` when no Design agent is set.
pub type DesignSession = Box<dyn FnOnce() -> BoxFuture<'static, Result<Option<String>>> + Send>;
/// The folder a Design agent draws in, on this computer. Asked once its session is up, because its start can make
/// the worktree.
pub type DrawingFolder = Box<dyn FnOnce() -> Result<Option<String>> + Send>;

/// The task a message is about, and how its Design agent is reached.
pub struct DeliveryScope {
    pub project_id: String,
    pub project_path: String,
    pub task_id: String,
    pub store: LocalArtifactStore,
    pub design_session: DesignSession,
    pub drawing_folder: DrawingFolder,
}

/// The parts of the app a delivery uses.
pub struct DeliveryParts {
    /// The one a Publish waits in too.
    pub order: DeliveryOrder,
    pub artifacts: LocalArtifacts,
    pub builds: Arc<ArtifactBuilds>,
    pub answers: Arc<AnswerTurns>,
    pub agents: Arc<dyn TaskAgents>,
    pub sessions: Arc<dyn Sessions>,
    pub terminals: Arc<dyn AgentTerminals>,
    pub held: Arc<dyn HeldMessages>,
    pub files: Arc<dyn SessionFiles>,
    pub images: Arc<dyn PastedImages>,
    pub serves: Arc<dyn ServeLines>,
    pub databases: Arc<dyn ProjectDatabases>,
    pub settings: Arc<dyn Settings>,
    pub briefs: Arc<DesignAgentBriefs>,
    pub guides: Arc<DesignGuideDeliveries>,
    pub machine: Machine,
    pub reports: Arc<dyn ErrorReports>,
}

/// `guideConversationOf(context, sessionId)`: the conversation the messages to a session go to.
#[must_use]
pub fn guide_conversation_of(
    sessions: &dyn Sessions,
    agents: &dyn TaskAgents,
    session_id: &str,
) -> GuideConversation {
    let session = sessions.get(session_id);
    GuideConversation {
        id: session.and_then(|session| session.agent_session_id),
        reports_compaction: agents.reports_compaction(session_id),
    }
}

/// An image of the message box that is a file this app saved.
struct CheckedImage {
    number: Number,
    path: String,
}

struct CheckedSend {
    kind: ArtifactSendInputKind,
    artifact_id: String,
    version: Option<ViewerVersionRef>,
    notes: Vec<ArtifactNoteInput>,
    images: Vec<CheckedImage>,
    /// The images that are never read. The answer names them, so they stay in the box.
    refused_images: Vec<Number>,
    capture: Option<String>,
}

impl CheckedSend {
    /// Notes with nothing written.
    fn has_no_words(&self) -> bool {
        self.kind == ArtifactSendInputKind::Notes && self.notes.is_empty()
    }

    fn image_numbers(&self) -> Vec<Number> {
        let images = self.images.iter().map(|image| image.number);
        images.chain(self.refused_images.iter().copied()).collect()
    }
}

/// `checkedImages(value)`: only a file that the app saved as a pasted image is ever read and sent.
fn checked_images(
    value: Option<&Value>,
    pasted: &dyn PastedImages,
) -> (Vec<CheckedImage>, Vec<Number>) {
    let (mut images, mut refused_images) = (Vec::new(), Vec::new());
    for image in value.and_then(Value::as_array).into_iter().flatten() {
        let Some(number) = image.get("number").and_then(Value::as_f64) else {
            continue;
        };
        let number = Number::new(number.floor());
        let path = image.get("path").and_then(Value::as_str);
        match path.filter(|path| images.len() < MAX_MESSAGE_IMAGES && pasted.is_pasted_image(path))
        {
            Some(path) => images.push(CheckedImage {
                number,
                path: path.to_owned(),
            }),
            None => refused_images.push(number),
        }
    }
    (images, refused_images)
}

/// `checkedInput(raw)`
fn checked_send(input: &Value, pasted: &dyn PastedImages) -> Result<CheckedSend> {
    let kind = match input.get("kind").and_then(Value::as_str) {
        Some("notes") => ArtifactSendInputKind::Notes,
        Some("edit") => ArtifactSendInputKind::Edit,
        _ => return refused(NOTHING_TO_SEND),
    };
    let notes = checked_notes(input.get("notes"));
    let (images, refused_images) = checked_images(input.get("images"), pasted);
    if kind == ArtifactSendInputKind::Notes && notes.is_empty() && images.is_empty() {
        return refused(NOTHING_TO_SEND);
    }
    let Some(artifact_id) = input.get("artifactId").and_then(Value::as_str) else {
        return refused(ARTIFACT_GONE);
    };
    let capture = input.get("capturePngBase64").and_then(Value::as_str);
    Ok(CheckedSend {
        kind,
        artifact_id: artifact_id.to_owned(),
        version: checked_version(input.get("version")),
        notes,
        images,
        refused_images,
        capture: capture
            .filter(|capture| !capture.is_empty())
            .map(str::to_owned),
    })
}

/// The files of a message, where its agent opens them.
#[derive(Default)]
struct SentFiles {
    capture: Option<DeliveredFile>,
    images: Vec<(Number, DeliveredFile)>,
    not_sent: Vec<Number>,
}

impl SentFiles {
    /// `removeMessageFiles(files)`: takes back files that no message ended up naming.
    async fn remove(self) {
        let images = self.images.into_iter().map(|(_, file)| file);
        join_all(images.chain(self.capture).map(|file| file.remove)).await;
    }
}

/// Where the agent finds the version the notes are on. Nothing for an Original, whose readable copy only the read
/// tool explains.
#[derive(Default)]
struct NotedVersion {
    files: Option<MessageFiles>,
    wireframe_boards: Vec<WireframeBoard>,
}

fn sent(session_id: Option<String>, images_not_sent: Vec<Number>) -> ArtifactSendResult {
    ArtifactSendResult {
        outcome: ArtifactSendResultOutcome::Sent,
        session_id,
        images_not_sent: (!images_not_sent.is_empty()).then_some(images_not_sent),
    }
}

/// Sends messages about artifacts to agents. The app has one.
pub struct ArtifactDeliveries {
    parts: DeliveryParts,
    reporter: ChokepointReporter,
}

impl ArtifactDeliveries {
    #[must_use]
    pub fn new(parts: DeliveryParts) -> Arc<Self> {
        let reporter = ChokepointReporter::new("local_artifacts", Arc::clone(&parts.reports));
        Arc::new(Self { parts, reporter })
    }

    /// `sendArtifactMessage(context, scope, rawInput, options)`: delivers `input`, which is as the window sent it,
    /// after what was sent before it on the task. Its place is taken at the call, and not when the future is
    /// polled. The original's cannot be called off, so a caller that may go away spawns the future.
    ///
    /// # Errors
    /// When there is nothing to send, the artifact is gone, the agent does not start, or the message does not go in.
    pub fn send(
        self: &Arc<Self>,
        scope: DeliveryScope,
        input: Value,
        from: ArtifactNoteSender,
    ) -> impl Future<Output = Result<ArtifactSendResult>> + Send + use<> {
        let order = self.parts.order.clone();
        let place = order.take_turn(&scope.project_id, &scope.task_id);
        let deliveries = Arc::clone(self);
        async move {
            let _turn = place.await;
            deliveries.deliver(scope, &input, from).await
        }
    }

    async fn deliver(
        &self,
        scope: DeliveryScope,
        input: &Value,
        from: ArtifactNoteSender,
    ) -> Result<ArtifactSendResult> {
        let input = checked_send(input, &*self.parts.images)?;
        let Some(artifact) = scope.store.get(&scope.task_id, &input.artifact_id).await? else {
            return refused(ARTIFACT_GONE);
        };
        if input.kind == ArtifactSendInputKind::Edit && artifact.original.is_none() {
            return refused("That artifact has no Original to build from.");
        }
        let DeliveryScope {
            project_id,
            project_path,
            task_id,
            store,
            design_session,
            drawing_folder,
        } = scope;
        let send = Sending {
            deliveries: self,
            project_id,
            project_path,
            task_id,
            store,
            input,
            from,
            artifact,
        };
        // The Design agent first, whose session is past its start. Then the task's own agent.
        if let Some(session_id) = design_session().await? {
            return send.paste(session_id, Some(drawing_folder)).await;
        }
        match self.task_agent_target(&send.task_id).await? {
            TaskSendTarget::Paste { session_id } => send.paste(session_id, None).await,
            TaskSendTarget::Hold {
                session_id,
                outcome,
            } => send.hold(session_id, outcome).await,
        }
    }

    /// `taskAgentTarget(context, taskId)`: an agent that ended and left its shell open is retired, so the message
    /// waits for the next agent, and never runs in that shell.
    async fn task_agent_target(&self, task_id: &str) -> Result<TaskSendTarget> {
        let agents = &self.parts.agents;
        let live = agents.live_session(task_id);
        if let Some(live) = live.filter(|live| agents.is_writable(live)) {
            // Asked before the look, because the line can run during it.
            let was_pending = agents.is_launch_line_pending(&live);
            if agents.has_agent_left(&live).await {
                agents.retire(&live);
                // A slow shell keeps its session, because it may not have run the line yet.
                if agents.is_writable(&live) {
                    return refused(if was_pending {
                        AGENT_STARTING_REFUSAL
                    } else {
                        "The agent just exited. Try again in a minute."
                    });
                }
            }
        }
        Ok(agents.send_target(task_id))
    }

    fn guide(&self) -> String {
        let artifacts = self.parts.settings.load().artifacts.unwrap_or_default();
        design_guide_in_effect(&artifacts.design_guide_changes.unwrap_or_default())
    }

    /// Changes the notes kept for the next version. One that fails never stops the send. That version then says
    /// that it has no prompt.
    async fn keep(&self, change: impl Future<Output = Result<()>>) {
        if let Err(error) = change.await {
            let details = ChokepointDetails {
                tags: [("stage".to_owned(), "prompt".to_owned())].into(),
                ..ChokepointDetails::default()
            };
            self.reporter.report(&error.caught(), details);
        }
    }
}

/// One message on its way.
struct Sending<'a> {
    deliveries: &'a ArtifactDeliveries,
    project_id: String,
    project_path: String,
    task_id: String,
    store: LocalArtifactStore,
    input: CheckedSend,
    from: ArtifactNoteSender,
    artifact: LocalArtifact,
}

impl Sending<'_> {
    fn is_relayed(&self) -> bool {
        self.from == ArtifactNoteSender::TaskAgent
    }

    /// The ids the design guide's rules are made from. Only the owner's own notes can make one, so a relay has none.
    fn note_ids(&self) -> Vec<String> {
        let notes = self.input.notes.iter().filter(|_| !self.is_relayed());
        notes
            .map(|note| note_id_of(&self.input.artifact_id, &note.text))
            .collect()
    }

    fn answer_send(&self, session_id: &str) -> AnswerSend {
        AnswerSend {
            project_id: self.project_id.clone(),
            task_id: self.task_id.clone(),
            artifact_id: self.input.artifact_id.clone(),
            session_id: session_id.to_owned(),
        }
    }

    /// The notes ask for a new version, so a save must not replace the one they are on.
    fn close_build(&self) {
        let builds = &self.deliveries.parts.builds;
        builds.close(&self.project_id, &self.task_id, &self.input.artifact_id);
    }

    /// `messageFor(..)`
    fn message(
        &self,
        capture: Option<&str>,
        images: &[MessageImage],
        about: &MessageBrief<'_>,
    ) -> String {
        let input = OwnersInput {
            notes: &self.input.notes,
            capture,
            images,
        };
        match self.input.kind {
            ArtifactSendInputKind::Edit => build_edit_message(&self.artifact, &input, about),
            ArtifactSendInputKind::Notes => {
                build_notes_message(&self.artifact, self.input.version.as_ref(), &input, about)
            }
        }
    }

    /// `originalBoardCount(..)`: how many boards the Original of an Edit lists.
    async fn original_boards(&self) -> usize {
        let original = self.artifact.original.as_ref();
        let is_canvas = original.is_some_and(|original| {
            original.kind == OrUnknown::Known(LocalArtifactOriginalKind::Claude)
        });
        if self.input.kind != ArtifactSendInputKind::Edit || !is_canvas {
            return 0;
        }
        self.manifest(Content::Original)
            .await
            .map_or(0, |boards| boards.len())
    }

    /// The boards of a version. `None` when they cannot be read, and then the message says less.
    async fn manifest(
        &self,
        content: Content,
    ) -> Option<Vec<kangentic_shared_content::artifacts::canvas_manifest::CanvasBoard>> {
        let reading = self.store.read_file(
            &self.task_id,
            &self.input.artifact_id,
            content,
            CANVAS_MANIFEST_FILE,
        );
        let manifest = reading.await.ok()?;
        Some(listed_boards(manifest.as_deref()))
    }

    /// `keepingPrompt(..)`: delivers with the notes kept as the prompt of the next version. They are written first,
    /// because an agent may save before the send is over, and are taken back when it fails.
    async fn keeping_prompt<T>(&self, delivery: impl Future<Output = Result<T>>) -> Result<T> {
        let notes = self
            .input
            .notes
            .iter()
            .map(|note| trim(&note.text).to_owned());
        let notes: Vec<String> = notes.collect();
        let (task_id, artifact_id) = (&self.task_id, &self.input.artifact_id);
        if notes.is_empty() {
            return delivery.await;
        }
        let kept = self
            .store
            .add_pending_prompt(task_id, artifact_id, &notes, self.from);
        self.deliveries.keep(kept).await;
        let delivered = delivery.await;
        if delivered.is_err() {
            let dropped = self
                .store
                .drop_pending_prompt(task_id, artifact_id, &notes, self.from);
            self.deliveries.keep(dropped).await;
        }
        delivered
    }

    /// Holds the message for a session that still starts, or for the task's next agent.
    async fn hold(
        &self,
        session_id: Option<String>,
        outcome: BoardPromptSendResultOutcome,
    ) -> Result<ArtifactSendResult> {
        let parts = &self.deliveries.parts;
        let guide = self.deliveries.guide();
        let original_boards = self.original_boards().await;
        let is_starting = outcome == BoardPromptSendResultOutcome::Sent;
        if self.input.has_no_words() {
            return refused(if is_starting {
                AGENT_STARTING_REFUSAL
            } else {
                "An image needs a running agent. Start the task first."
            });
        }
        // The next agent's conversation exists nowhere yet, so it always gets the guide.
        let conversation = GuideConversation {
            id: None,
            reports_compaction: false,
        };
        let guide = parts
            .guides
            .delivery(&self.project_id, None, &guide, &conversation);
        let note_ids = self.note_ids();
        let message = self.message(
            None,
            &[],
            &MessageBrief {
                guide: guide.guide.as_deref(),
                original_boards,
                relayed_by_task_agent: self.is_relayed(),
                note_ids: &note_ids,
                ..MessageBrief::default()
            },
        );
        // A second press of Edit asks for the same thing again. The next agent gets one copy.
        let already_held = in_project(&*parts.databases, &self.project_id, |connection| {
            let messages = SentSessionMessageRepository::new(connection, &SystemStamps);
            let held = messages.list_held_for_task(&self.task_id)?;
            Ok(held
                .into_iter()
                .map(|held| held.message)
                .find(|held| held.message == message))
        })?;
        let starting_session = session_id.clone().filter(|_| is_starting);
        let mut answer = sent(starting_session.clone(), self.input.image_numbers());
        if !is_starting {
            answer.outcome = ArtifactSendResultOutcome::Held;
        }
        let held_for = HeldFor {
            project_id: self.project_id.clone(),
            task_id: self.task_id.clone(),
            sent_to_session: session_id,
        };
        if is_starting {
            self.close_build();
        }
        // It lands with the paste that carries its row, and that paste waits for the agent.
        let note_held = |row_id: &str| {
            if let Some(session_id) = starting_session.as_deref().filter(|id| !id.is_empty()) {
                parts
                    .answers
                    .note_sent(&self.answer_send(session_id), Some(row_id));
            }
        };
        if let Some(already_held) = already_held {
            // A delivery that has begun carries the row, in a paste this send never sees. An earlier send of it
            // keeps its own wait.
            if parts.held.is_claimed(&self.task_id, &already_held.id) {
                answer.session_id = None;
                return Ok(answer);
            }
            note_held(&already_held.id);
            parts.held.hand_over(&held_for);
            return Ok(answer);
        }
        let holding = async {
            let row_id = parts.held.hold(&held_for, &message)?;
            note_held(&row_id);
            Ok(())
        };
        self.keeping_prompt(holding).await?;
        Ok(answer)
    }

    /// `deliverMessageFiles(..)`. A picture of the view that did not reach a host is left out, because the notes name
    /// their places in words. An image is counted, because nothing else says what it showed.
    async fn deliver_files(&self, session_id: &str) -> Result<SentFiles> {
        let parts = &self.deliveries.parts;
        let folder = parts.agents.command_folder(session_id);
        let target = SessionFileTarget {
            project_path: self.project_path.clone(),
            session_id: session_id.to_owned(),
            agent_folder: folder.unwrap_or_else(|| self.project_path.clone()),
        };
        let stamp = parts.machine.now_ms();
        let mut files = SentFiles {
            not_sent: self.input.refused_images.clone(),
            ..SentFiles::default()
        };
        // Each file with the number of the image it is, or `None` for the picture of the view.
        let (mut numbers, mut to_deliver) = (Vec::new(), Vec::new());
        let capture = from_base64(self.input.capture.as_deref().unwrap_or_default());
        if !capture.is_empty() && capture.len() <= MAX_CAPTURE_BYTES {
            numbers.push(None);
            to_deliver.push(SessionFile {
                name: format!("artifact-{stamp}.png"),
                content: capture,
            });
        }
        for CheckedImage { number, path } in &self.input.images {
            match parts.images.read(path).await {
                Some(content) => {
                    numbers.push(Some(*number));
                    to_deliver.push(SessionFile {
                        name: format!("artifact-image-{number}-{stamp}.png"),
                        content,
                    });
                }
                None => files.not_sent.push(*number),
            }
        }
        if to_deliver.is_empty() {
            return Ok(files);
        }
        let outcomes = parts.files.deliver(target, to_deliver).await?;
        for (number, outcome) in numbers.into_iter().zip(outcomes) {
            match (number, outcome) {
                (None, capture) => files.capture = capture,
                (Some(number), Some(file)) => files.images.push((number, file)),
                (Some(number), None) => files.not_sent.push(number),
            }
        }
        Ok(files)
    }

    /// `notedVersion(..)`
    async fn noted_version(&self) -> Result<NotedVersion> {
        let version = match &self.input.version {
            Some(ViewerVersionRef::Number(number)) => Some(*number),
            Some(ViewerVersionRef::Original(_)) => None,
            None => latest_version(&self.artifact),
        };
        let is_kept = |number: &Number| {
            self.artifact
                .versions
                .iter()
                .any(|version| version.number == *number)
        };
        let version = version
            .filter(|number| self.input.kind == ArtifactSendInputKind::Notes && is_kept(number));
        let Some(version) = version else {
            return Ok(NotedVersion::default());
        };
        let content = Content::Version(version);
        let folder = self
            .store
            .content_folder(&self.task_id, &self.input.artifact_id, content)?;
        // The store of a host names the host's own paths.
        let folder = match self.store.location() {
            ValueLocation::Host => folder,
            ValueLocation::Local => self.agent_path(&folder)?,
        };
        // Without its boards the agent finds each of them in the folder.
        let boards = self.manifest(content).await.unwrap_or_default();
        Ok(NotedVersion {
            wireframe_boards: wireframe_boards_of(&boards),
            files: Some(MessageFiles {
                folder,
                board_files: boards.into_iter().map(|board| board.file).collect(),
            }),
        })
    }

    /// A path on this computer, as the agents of the project name it.
    fn agent_path(&self, path: &str) -> Result<String> {
        let place = self.deliveries.parts.artifacts.place(&self.project_path)?;
        Ok(place.agent_paths.to_agent(path))
    }

    /// Pastes the message into a session. `drawing_folder` is given for a Design agent's.
    async fn paste(
        &self,
        session_id: String,
        drawing_folder: Option<DrawingFolder>,
    ) -> Result<ArtifactSendResult> {
        let parts = &self.deliveries.parts;
        let guide = self.deliveries.guide();
        let original_boards = self.original_boards().await;
        let files = self.deliver_files(&session_id).await?;
        if self.input.has_no_words() && files.images.is_empty() {
            files.remove().await;
            return refused(if self.input.image_numbers().len() == 1 {
                "The image could not be sent. Paste it again."
            } else {
                "The images could not be sent. Paste them again."
            });
        }
        let conversation = guide_conversation_of(&*parts.sessions, &*parts.agents, &session_id);
        let guide =
            parts
                .guides
                .delivery(&self.project_id, Some(&session_id), &guide, &conversation);
        let is_design_agent = drawing_folder.is_some();
        // All of them read the project's files, on its host for a remote one, so they go together. Only a Design
        // agent has a served build.
        let serve_line =
            is_design_agent.then(|| parts.serves.line(Some(&self.project_path), &self.task_id));
        let (noted, kit_line, serve_line) = tokio::join!(
            self.noted_version(),
            parts.artifacts.design_kit_line(Some(&self.project_path)),
            OptionFuture::from(serve_line),
        );
        let noted = noted?;
        let design_kit = join_design_lines(&[kit_line.as_deref(), serve_line.flatten().as_deref()]);
        let drawing_folder = match drawing_folder {
            Some(folder) => folder()?.filter(|folder| !folder.is_empty()),
            None => None,
        };
        let drawing_folder = drawing_folder
            .map(|folder| self.agent_path(&folder))
            .transpose()?;
        let note_ids = self.note_ids();
        let images = files.images.iter().map(|(number, file)| MessageImage {
            number: *number,
            path: file.agent_path.clone(),
        });
        let images: Vec<MessageImage> = images.collect();
        let capture = files.capture.as_ref().map(|capture| &*capture.agent_path);
        let text = self.message(
            capture,
            &images,
            &MessageBrief {
                brief: is_design_agent.then(|| parts.briefs.brief(&session_id)),
                guide: guide.guide.as_deref(),
                original_boards,
                files: noted.files.as_ref(),
                wireframe_boards: &noted.wireframe_boards,
                design_kit: design_kit.as_deref(),
                drawing_folder: drawing_folder.as_deref(),
                calls_run_in_order: parts.agents.runs_calls_in_order(&session_id),
                relayed_by_task_agent: self.is_relayed(),
                note_ids: &note_ids,
            },
        );
        // Before the paste, which can be confirmed after the agent saved its answer.
        self.close_build();
        let answer_send = self.answer_send(&session_id);
        parts.answers.note_sent(&answer_send, None);
        let (answers, landed) = (Arc::clone(&parts.answers), answer_send.clone());
        let paste = AgentPaste {
            session_id: session_id.clone(),
            text,
            source: "artifact-notes",
            // An Edit with no notes is the app's own text. So is a relay, which the task's agent sent.
            is_from_person: !self.is_relayed()
                && (!self.input.notes.is_empty() || !files.images.is_empty()),
            on_entered: Some(Box::new(move || answers.note_landed(&landed))),
        };
        let pasting = parts.terminals.paste(paste);
        let pasted = self
            .keeping_prompt(pasting.map(|pasted| pasted.map_err(paste_failed)))
            .await;
        if let Err(error) = pasted {
            parts.answers.forget(&answer_send);
            files.remove().await;
            return Err(error);
        }
        if is_design_agent {
            parts.briefs.forget(&session_id);
        }
        parts.guides.delivered(&guide);
        Ok(sent(Some(session_id), files.not_sent))
    }
}

/// What a brief of the task's own agent to its Design agent takes from here.
#[async_trait]
impl DesignDeliveries for ArtifactDeliveries {
    fn in_flight(&self, project_id: &str, task_id: &str) -> bool {
        self.parts.order.is_in_flight(project_id, task_id)
    }

    fn take_turn(&self, project_id: &str, task_id: &str) -> BoxFuture<'static, Box<dyn Send>> {
        let turn = self.parts.order.take_turn(project_id, task_id);
        turn.map(|turn| Box::new(turn) as Box<dyn Send>).boxed()
    }

    async fn kit_line(&self, project_path: &str) -> Option<String> {
        self.parts
            .artifacts
            .design_kit_line(Some(project_path))
            .await
    }

    async fn serve_line(&self, project_path: &str, task_id: &str) -> Option<String> {
        self.parts.serves.line(Some(project_path), task_id).await
    }

    async fn newest_wireframe_boards(
        &self,
        project: &Project,
        task_id: &str,
    ) -> Result<Vec<WireframeBoard>, PartError> {
        let artifacts = &self.parts.artifacts;
        let store = artifacts.store(&artifacts.place_of(project))?;
        Ok(wireframe_boards_of(
            &newest_canvas_boards(&store, task_id).await?,
        ))
    }

    fn brief_message(&self, message: &str, about: &BriefAbout<'_>) -> String {
        build_brief_message(
            message,
            &MessageBrief {
                brief: Some(about.brief),
                guide: about.guide,
                design_kit: about.design_kit,
                wireframe_boards: about.wireframe_boards,
                ..MessageBrief::default()
            },
        )
    }

    fn close_task_builds(&self, project_id: &str, task_id: &str) {
        self.parts.builds.close_task(project_id, task_id);
    }
}
