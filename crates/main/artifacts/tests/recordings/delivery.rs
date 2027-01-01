//! What the Artifacts view sends to an agent, with the cases of `artifact-delivery-order.test.ts` and
//! `artifact-delivery-images-not-sent.test.ts`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::{join, ready};
use kangentic_agent_common::Platform;
use kangentic_agent_launch::board_prompts::PasteFailure;
use kangentic_app_traits::{PartError, Settings};
use kangentic_artifacts::artifacts::design_agent_prompt::{
    DESIGN_AGENT_REMINDER, DesignAgentBriefs,
};
use kangentic_artifacts::artifacts::design_guide_delivery::DesignGuideDeliveries;
use kangentic_artifacts::artifacts::design_note_id::note_id_of;
use kangentic_artifacts::artifacts::outside::{BriefAbout, DesignDeliveries};
use kangentic_artifacts::canvas::canvas_manifest_file::canvas_manifest_file;
use kangentic_artifacts::delivery::answer_turns::{AgentTurnEvent, AnswerTurns};
use kangentic_artifacts::delivery::builds::{ArtifactBuilds, BuildTurn};
use kangentic_artifacts::delivery::delivery_order::DeliveryOrder;
use kangentic_artifacts::delivery::{
    ArtifactDeliveries, DeliveryParts, DeliveryScope, guide_conversation_of,
};
use kangentic_artifacts::design_kit::{KitCapture, KitKey, PageKit, write_design_kit};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::outside::{
    DeliveredFile, HeldFor, HeldMessages, PastedImages, ServeLines, SessionFile, SessionFileTarget,
    SessionFiles,
};
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_artifacts::store::{ArtifactFileInput, LocalArtifactStore, SaveVersionInput};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{HeldMessageCaller, SentSessionMessageRepository};
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_content::artifacts::canvas_manifest::{CanvasBoard, CanvasManifest};
use kangentic_shared_content::artifacts::local_artifacts::MAX_MESSAGE_IMAGES;
use kangentic_shared_types::{
    AppConfig, ArtifactNoteSender, ArtifactsConfig, DesignGuideChange, Project, ProjectRemote,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

use super::app::{
    FakeAgents, FakeDatabases, FakeReports, FakeSessions, FakeTerminals, FakeWindows, PasteEnd,
};
use super::local::local_disk;
use super::support::{MemoryFs, NOW_MS, ROOT, machine, plain_error};

pub const ARTIFACT: &str = "artifact0001";
const DESIGNER: Option<&str> = Some("design-session");
/// The task's own agent gets it, for no Design agent is set.
const OWN: Option<&str> = None;
const REMOTE_PROJECT: &str = "/shells/lab";
const CLOSED: &str = "the terminal closed";

#[derive(Default)]
struct FakeSettings(Mutex<Vec<DesignGuideChange>>);

impl Settings for FakeSettings {
    fn load(&self) -> AppConfig {
        AppConfig {
            artifacts: Some(ArtifactsConfig {
                design_guide_changes: Some(self.0.lock().unwrap().clone()),
                ..ArtifactsConfig::default()
            }),
            ..AppConfig::default()
        }
    }

    fn effective(&self, _project_path: Option<&str>) -> AppConfig {
        self.load()
    }

    fn save_artifacts(&self, _artifacts: ArtifactsConfig) -> bool {
        false
    }
}

/// Holds messages in the project's database, as the app does.
struct FakeHeld {
    databases: Arc<FakeDatabases>,
    refusal: Mutex<Option<&'static str>>,
    held: Mutex<Vec<(HeldFor, String)>>,
    handed_over: Mutex<Vec<HeldFor>>,
    is_claimed: Mutex<bool>,
}

impl HeldMessages for FakeHeld {
    fn hold(&self, held_for: &HeldFor, message: &str) -> Result<String> {
        if let Some(refusal) = *self.refusal.lock().unwrap() {
            return Err(PartError::Refused(refusal.to_owned()));
        }
        let held = (held_for.clone(), message.to_owned());
        self.held.lock().unwrap().push(held);
        Ok(self.databases.connection(|connection| {
            let messages = SentSessionMessageRepository::new(connection, &SystemStamps);
            let caller = HeldMessageCaller::default();
            let row = messages.insert_held(&held_for.task_id, &caller, message, false);
            row.unwrap().id
        }))
    }

    fn hand_over(&self, held_for: &HeldFor) {
        self.handed_over.lock().unwrap().push(held_for.clone());
    }

    fn is_claimed(&self, _task_id: &str, _row_id: &str) -> bool {
        *self.is_claimed.lock().unwrap()
    }
}

/// Files that go to `/captures`, except for those a host does not take.
#[derive(Default)]
struct FakeFiles {
    not_taken: Mutex<Vec<&'static str>>,
    /// What is there now, with its content.
    there: Arc<Mutex<Vec<(String, String)>>>,
    targets: Mutex<Vec<SessionFileTarget>>,
}

#[async_trait]
impl SessionFiles for FakeFiles {
    async fn deliver(
        &self,
        target: SessionFileTarget,
        files: Vec<SessionFile>,
    ) -> Result<Vec<Option<DeliveredFile>>> {
        self.targets.lock().unwrap().push(target);
        let not_taken = self.not_taken.lock().unwrap().clone();
        let delivered = files.into_iter().map(|SessionFile { name, content }| {
            if not_taken.iter().any(|start| name.starts_with(start)) {
                return None;
            }
            let content = String::from_utf8(content).unwrap();
            self.there.lock().unwrap().push((name.clone(), content));
            let there = self.there.clone();
            Some(DeliveredFile {
                agent_path: format!("/captures/{name}"),
                remove: async move { there.lock().unwrap().retain(|(kept, _)| *kept != name) }
                    .boxed(),
            })
        });
        Ok(delivered.collect())
    }
}

/// Every path in `/pasted` is an image the app saved. The content is the path.
struct FakeImages;

#[async_trait]
impl PastedImages for FakeImages {
    fn is_pasted_image(&self, path: &str) -> bool {
        path.starts_with("/pasted/")
    }

    async fn read(&self, path: &str) -> Option<Vec<u8>> {
        (!path.ends_with("gone.png")).then(|| path.as_bytes().to_vec())
    }
}

#[derive(Default)]
struct FakeServes {
    answer: Mutex<Option<String>>,
    asked: Mutex<Vec<(Option<String>, String)>>,
}

#[async_trait]
impl ServeLines for FakeServes {
    async fn line(&self, project_path: Option<&str>, task_id: &str) -> Option<String> {
        let asked = (project_path.map(str::to_owned), task_id.to_owned());
        self.asked.lock().unwrap().push(asked);
        self.answer.lock().unwrap().clone()
    }
}

pub struct Rig {
    pub folder: TempDir,
    memory: Arc<MemoryFs>,
    pub databases: Arc<FakeDatabases>,
    agents: Arc<FakeAgents>,
    sessions: Arc<FakeSessions>,
    pub terminals: Arc<FakeTerminals>,
    windows: Arc<FakeWindows>,
    held: Arc<FakeHeld>,
    files: Arc<FakeFiles>,
    serves: Arc<FakeServes>,
    settings: Arc<FakeSettings>,
    builds: Arc<ArtifactBuilds>,
    answers: Arc<AnswerTurns>,
    briefs: Arc<DesignAgentBriefs>,
    order: DeliveryOrder,
    pub artifacts: LocalArtifacts,
    pub deliveries: Arc<ArtifactDeliveries>,
    pub reports: Arc<FakeReports>,
}

impl Rig {
    /// An app whose tasks each have a running agent of their own.
    pub fn new() -> Self {
        let databases = FakeDatabases::new();
        let agents = Arc::new(FakeAgents::default());
        agents.set(|state| {
            state.live = Some("session-1");
            state.is_writable = true;
            state.takes_paste_at_tool_result = true;
        });
        let sessions = Arc::new(FakeSessions::default());
        let terminals = Arc::new(FakeTerminals::default());
        let windows = Arc::new(FakeWindows::default());
        let held = Arc::new(FakeHeld {
            databases: databases.clone(),
            refusal: Mutex::default(),
            held: Mutex::default(),
            handed_over: Mutex::default(),
            is_claimed: Mutex::default(),
        });
        let files = Arc::new(FakeFiles::default());
        let serves = Arc::new(FakeServes::default());
        let settings = Arc::new(FakeSettings::default());
        let builds = Arc::new(ArtifactBuilds::default());
        let answers = Arc::new(AnswerTurns::new(agents.clone(), windows.clone(), |_| false));
        let briefs = Arc::new(DesignAgentBriefs::default());
        let reports = Arc::new(FakeReports::default());
        let hosts = ProjectHosts {
            platform: Platform::current(),
            remote_of_project: Arc::new(|path| {
                Ok(
                    (path == REMOTE_PROJECT || path == "/p").then(|| ProjectRemote {
                        host_id: "host-1".to_owned(),
                        path: "/home/dev/lab".to_owned(),
                    }),
                )
            }),
            access: Arc::new(|_| None),
        };
        let artifacts = LocalArtifacts::new(hosts, local_disk(), reports.clone());
        let conversations = (sessions.clone(), agents.clone());
        let guides = DesignGuideDeliveries::new(
            databases.clone(),
            sessions.clone(),
            Box::new(move |session| {
                Ok(guide_conversation_of(
                    &*conversations.0,
                    &*conversations.1,
                    session,
                ))
            }),
            reports.clone(),
        );
        let order = DeliveryOrder::default();
        let deliveries = ArtifactDeliveries::new(DeliveryParts {
            order: order.clone(),
            artifacts: artifacts.clone(),
            builds: builds.clone(),
            answers: answers.clone(),
            agents: agents.clone(),
            sessions: sessions.clone(),
            terminals: terminals.clone(),
            held: held.clone(),
            files: files.clone(),
            images: Arc::new(FakeImages),
            serves: serves.clone(),
            databases: databases.clone(),
            settings: settings.clone(),
            briefs: briefs.clone(),
            guides: Arc::new(guides),
            machine: machine(),
            reports: reports.clone(),
        });
        Self {
            folder: tempfile::tempdir().unwrap(),
            memory: Arc::default(),
            databases,
            agents,
            sessions,
            terminals,
            windows,
            held,
            files,
            serves,
            settings,
            builds,
            answers,
            briefs,
            order,
            artifacts,
            deliveries,
            reports,
        }
    }

    /// A task with an artifact that has one version, changed as the test wants it.
    fn task_with(&self, change: impl FnOnce(&mut Value)) -> String {
        let task_id = self.databases.add_task("Pricing");
        let mut record = json!({
            "id": ARTIFACT, "taskId": task_id, "name": "Pricing page", "kind": "page", "original": null,
            "versions": [{ "number": 1, "savedAt": "2026-01-01T00:00:00.000Z", "bytes": 10 }], "nextVersion": 2,
            "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z",
        });
        change(&mut record);
        self.put(&task_id, "artifact.json", &record.to_string());
        task_id
    }

    fn task(&self) -> String {
        self.task_with(|_| {})
    }

    fn put(&self, task_id: &str, file: &str, text: &str) {
        self.memory
            .put(&format!("{ROOT}/{task_id}/{ARTIFACT}/{file}"), text);
    }

    /// The notes kept for the next version, and who sent each.
    fn kept(&self, task_id: &str) -> Value {
        let tree = self.memory.tree();
        let record = &tree[&format!("{ROOT}/{task_id}/{ARTIFACT}/artifact.json")];
        let record: Value = serde_json::from_str(record).unwrap();
        json!([record["pendingPrompt"], record["pendingPromptFrom"]])
    }

    fn project_path(&self) -> String {
        self.folder.path().to_string_lossy().into_owned()
    }

    fn scope(&self, task_id: &str, design_session: Option<&str>) -> DeliveryScope {
        let session = design_session.map(str::to_owned);
        DeliveryScope {
            project_id: "project-1".to_owned(),
            project_path: self.project_path(),
            task_id: task_id.to_owned(),
            store: LocalArtifactStore::new(self.memory.clone(), Arc::default(), machine()),
            design_session: Box::new(move || ready(Ok(session)).boxed()),
            drawing_folder: Box::new(|| Ok(None)),
        }
    }

    async fn deliver(&self, scope: DeliveryScope, input: Value) -> Result<Value, String> {
        let sending = self
            .deliveries
            .send(scope, input, ArtifactNoteSender::Owner);
        let sent = sending.await.map_err(|error| error.to_string())?;
        Ok(json!(sent))
    }

    async fn send(
        &self,
        task_id: &str,
        design_session: Option<&str>,
        input: Value,
    ) -> Result<Value, String> {
        self.deliver(self.scope(task_id, design_session), input)
            .await
    }

    async fn relay(&self, task_id: &str, input: Value) -> Result<Value, String> {
        let scope = self.scope(task_id, DESIGNER);
        let sending = self
            .deliveries
            .send(scope, input, ArtifactNoteSender::TaskAgent);
        let sent = sending.await.map_err(|error| error.to_string())?;
        Ok(json!(sent))
    }

    pub fn pasted(&self) -> Vec<String> {
        let pastes = self.terminals.pastes.lock().unwrap();
        pastes.iter().map(|paste| paste.text.clone()).collect()
    }

    fn held(&self) -> Vec<(HeldFor, String)> {
        self.held.held.lock().unwrap().clone()
    }

    /// The next paste fails before its Enter.
    pub fn next_paste_fails(&self) {
        self.terminals.ends.lock().unwrap().push_back(PasteEnd {
            is_entered: false,
            failure: Some(PasteFailure::Other(plain_error(CLOSED))),
        });
    }

    /// The next paste goes on until the answer is used.
    pub fn hold_next_paste(&self) -> oneshot::Sender<()> {
        let (go_on, hold) = oneshot::channel();
        self.terminals.holds.lock().unwrap().push_back(hold);
        go_on
    }

    /// How many builds the windows were told ended.
    fn ended(&self) -> usize {
        self.windows.told.lock().unwrap().len()
    }
}

/// Waits for something that happens on another task.
pub async fn until(is_so: impl Fn() -> bool) {
    let waiting = async {
        while !is_so() {
            sleep(Duration::from_millis(1)).await;
        }
    };
    timeout(Duration::from_secs(20), waiting).await.unwrap();
}

fn notes(text: &str) -> Value {
    json!({
        "kind": "notes", "artifactId": ARTIFACT, "version": 1, "notes": [{ "number": 1, "text": text, "board": null }],
    })
}

fn with(mut input: Value, more: Value) -> Value {
    let Value::Object(more) = more else {
        return input;
    };
    input.as_object_mut().unwrap().extend(more);
    input
}

fn image(number: usize, path: &str) -> Value {
    json!({ "number": number, "path": path })
}

fn sent(session_id: &str) -> Result<Value, String> {
    Ok(json!({ "outcome": "sent", "sessionId": session_id }))
}

fn sent_without(session_id: &str, images: &[usize]) -> Result<Value, String> {
    Ok(json!({ "outcome": "sent", "sessionId": session_id, "imagesNotSent": images }))
}

fn held() -> Result<Value, String> {
    Ok(json!({ "outcome": "held", "sessionId": null }))
}

fn is_guided(message: &str) -> bool {
    message.contains("<design_guide>")
}

#[tokio::test]
async fn goes_into_the_running_agent_of_the_task() {
    let rig = Rig::new();
    let task = rig.task();
    assert_eq!(
        rig.send(&task, OWN, notes("bluer")).await,
        sent("session-1")
    );
    let pastes = rig.terminals.pastes.lock().unwrap().clone();
    assert_eq!(pastes.len(), 1);
    assert_eq!(
        (pastes[0].source, pastes[0].is_from_person),
        ("artifact-notes", true)
    );
    assert!(pastes[0].text.starts_with("bluer\n"));
    assert_eq!(rig.agents.state().retired, [""; 0]);
}

#[tokio::test]
async fn waits_for_the_next_agent_once_the_last_one_left_its_shell() {
    let rig = Rig::new();
    let task = rig.task();
    rig.agents.set(|state| state.has_left = true);
    assert_eq!(rig.send(&task, OWN, notes("bluer")).await, held());
    assert_eq!(rig.held().len(), 1);
    assert_eq!(rig.held()[0].0.sent_to_session, None);
    assert_eq!(rig.pasted(), [""; 0]);
    assert_eq!(rig.agents.state().retired, ["session-1"]);

    rig.agents.set(|state| {
        state.live = Some("session-2");
        state.is_writable = true;
        state.stays_writable = true;
    });
    let refusal = "The agent just exited. Try again in a minute.";
    assert_eq!(
        rig.send(&task, OWN, notes("bluer")).await,
        Err(refusal.to_owned())
    );
    assert_eq!(rig.held().len(), 1);
}

/// The shell of a slow start has no agent yet, and keeps its session. It may run the line during the look.
#[tokio::test]
async fn is_refused_while_a_slow_shell_has_not_started_its_agent() {
    for runs_line_in_look in [false, true] {
        let rig = Rig::new();
        let task = rig.task();
        rig.agents.set(|state| {
            state.has_left = true;
            state.stays_writable = true;
            state.is_line_pending = true;
            state.runs_line_in_look = runs_line_in_look;
        });
        let refusal = "The agent is still starting. Try again in a moment.";
        assert_eq!(
            rig.send(&task, OWN, notes("bluer")).await,
            Err(refusal.to_owned())
        );
        assert_eq!(rig.pasted(), [""; 0]);
        assert!(rig.held().is_empty());
    }
}

#[tokio::test]
async fn is_held_for_an_agent_that_starts_and_said_to_be_sent() {
    let rig = Rig::new();
    let task = rig.task();
    rig.agents.set(|state| state.is_starting = true);
    assert_eq!(
        rig.send(&task, OWN, notes("bluer")).await,
        sent("session-1")
    );
    let (held_for, message) = rig.held().remove(0);
    assert_eq!(held_for.sent_to_session.as_deref(), Some("session-1"));
    assert_eq!(
        (held_for.project_id.as_str(), &held_for.task_id),
        ("project-1", &task)
    );
    assert!(message.contains("bluer"));

    // The same again is one message, handed over.
    assert_eq!(
        rig.send(&task, OWN, notes("bluer")).await,
        sent("session-1")
    );
    assert_eq!(rig.held().len(), 1);
    assert_eq!(*rig.held.handed_over.lock().unwrap(), [held_for]);

    // A held message carries no image.
    let image_too = with(
        notes("greener"),
        json!({ "images": [image(1, "elsewhere.png")] }),
    );
    assert_eq!(
        rig.send(&task, OWN, image_too).await,
        sent_without("session-1", &[1])
    );
    let image_only = with(
        notes(""),
        json!({ "notes": [], "images": [image(1, "/pasted/1.png")] }),
    );
    let refusal = "The agent is still starting. Try again in a moment.";
    assert_eq!(
        rig.send(&task, OWN, image_only.clone()).await,
        Err(refusal.to_owned())
    );
    assert_eq!(rig.held().len(), 2);
    assert_eq!(rig.pasted(), [""; 0]);

    // A session that takes no paste gets it too, and the owner hears that it waits.
    rig.agents.set(|state| state.is_writable = false);
    assert_eq!(rig.send(&task, OWN, notes("rounder")).await, held());
    assert_eq!(
        rig.held()[2].0.sent_to_session.as_deref(),
        Some("session-1")
    );
    let refusal = "An image needs a running agent. Start the task first.";
    assert_eq!(
        rig.send(&task, OWN, image_only).await,
        Err(refusal.to_owned())
    );
}

#[tokio::test]
async fn a_message_that_is_not_held_leaves_no_note_behind() {
    let rig = Rig::new();
    let task = rig.task();
    rig.agents.set(|state| state.is_starting = true);
    *rig.held.refusal.lock().unwrap() = Some("Too many messages wait.");
    let refused = Err("Too many messages wait.".to_owned());
    assert_eq!(rig.send(&task, OWN, notes("bluer")).await, refused);
    assert_eq!(rig.kept(&task), json!([null, null]));
    rig.answers.on_session_gone("session-1");
    assert_eq!(rig.ended(), 0);

    *rig.held.refusal.lock().unwrap() = None;
    rig.send(&task, OWN, notes("bluer")).await.unwrap();
    // No name of a sender means the owner.
    assert_eq!(rig.kept(&task), json!([["bluer"], null]));
}

fn board(file: &str, title: &str, fidelity: Option<&str>) -> CanvasBoard {
    let mut board = json!({ "file": file, "title": title, "width": 1280 });
    if let Some(fidelity) = fidelity {
        board["fidelity"] = json!(fidelity);
    }
    serde_json::from_value(board).unwrap()
}

fn canvas_of(boards: &[CanvasBoard]) -> CanvasManifest {
    CanvasManifest {
        boards: boards.to_vec(),
    }
}

fn manifest(boards: &[CanvasBoard]) -> String {
    let file = canvas_manifest_file(&canvas_of(boards)).unwrap();
    String::from_utf8(file.as_bytes().unwrap().to_vec()).unwrap()
}

fn note_on_payment() -> Value {
    with(
        notes(""),
        json!({ "notes": [{ "number": 1, "text": "bluer", "board": 1, "boardTitle": "Payment" }] }),
    )
}

#[tokio::test]
async fn says_where_the_files_of_the_version_are() {
    let rig = Rig::new();
    let task = rig.task();
    let boards = [
        board("cart.html", "Cart", None),
        board("payment.html", "Payment", None),
    ];
    rig.put(&task, "v1/canvas.json", &manifest(&boards));
    rig.send(&task, OWN, note_on_payment()).await.unwrap();
    let message = rig.pasted().remove(0);
    assert!(
        message.contains(&format!("Its files are in {ROOT}/{task}/{ARTIFACT}/v1.")),
        "{message}"
    );
    assert!(message.contains("[board B \"Payment\" in payment.html]"));
    assert!(!message.contains("kangentic_artifact_read"));

    // A wireframe is named by its place on the canvas.
    let boards = [
        board("cart.html", "Cart", None),
        board("payment.html", "Payment", Some("wireframe")),
    ];
    rig.put(&task, "v1/canvas.json", &manifest(&boards));
    rig.send(&task, OWN, note_on_payment()).await.unwrap();
    let message = rig.pasted().remove(1);
    assert!(message.contains("Board B \"Payment\" is a wireframe"));
    assert!(!message.contains("Board A") && !message.contains("\"Cart\" is a wireframe"));

    // Files that cannot be read stop no note.
    rig.memory.fail_at("readFile:/canvas.json");
    rig.send(&task, OWN, note_on_payment()).await.unwrap();
    assert!(rig.pasted()[2].contains("[board B \"Payment\"] bluer"));
    rig.memory.mend();

    let gone = with(note_on_payment(), json!({ "version": 9 }));
    rig.send(&task, OWN, gone).await.unwrap();
    let message = rig.pasted().remove(3);
    assert!(message.contains("Read it with kangentic_artifact_read"));
    assert!(!message.contains("Its files are in"));

    // No version is the newest one, and a part of one is the whole one.
    let newest = with(note_on_payment(), json!({ "version": null }));
    rig.send(&task, OWN, newest).await.unwrap();
    assert!(rig.pasted()[4].contains("Its files are in"));
    let part = with(note_on_payment(), json!({ "version": 1.5 }));
    rig.send(&task, OWN, part).await.unwrap();
    assert!(rig.pasted()[5].contains("version=\"1\"") && !rig.pasted()[5].contains("1.5"));
}

#[tokio::test]
async fn only_a_design_agent_is_told_where_to_draw_and_what_is_served() {
    let rig = Rig::new();
    let task = rig.task();
    let line = "SERVED http://127.0.0.1:7123/";
    *rig.serves.answer.lock().unwrap() = Some(line.to_owned());
    for session in [DESIGNER, OWN] {
        let scope = DeliveryScope {
            drawing_folder: Box::new(|| Ok(Some("/work/drawings/task".to_owned()))),
            ..rig.scope(&task, session)
        };
        rig.deliver(scope, note_on_payment()).await.unwrap();
    }
    let [to_design, to_task] = rig.pasted().try_into().unwrap();
    assert!(to_design.contains("Copy them into /work/drawings/task,"));
    assert!(to_design.contains(line));
    assert!(to_task.contains("Copy them, make the changes in the copy"));
    assert!(!to_task.contains(line));
    assert_eq!(
        *rig.serves.asked.lock().unwrap(),
        [(Some(rig.project_path()), task.clone())]
    );

    *rig.serves.answer.lock().unwrap() = None;
    rig.send(&task, DESIGNER, notes("bluer")).await.unwrap();
    assert!(!rig.pasted()[2].contains("SERVED"));

    // The agent of a project on a host reads the folder there.
    let folder = Platform::current().join(&[REMOTE_PROJECT, ".kangentic", "drawings", &task]);
    let scope = DeliveryScope {
        project_path: REMOTE_PROJECT.to_owned(),
        drawing_folder: Box::new(|| Ok(Some(folder))),
        ..rig.scope(&task, DESIGNER)
    };
    rig.deliver(scope, note_on_payment()).await.unwrap();
    let there = format!("Copy them into /home/dev/lab/.kangentic/drawings/{task},");
    assert!(rig.pasted()[3].contains(&there), "{}", rig.pasted()[3]);
}

#[tokio::test]
async fn an_edit_names_the_boards_of_a_canvas() {
    let rig = Rig::new();
    let original = json!({
        "kind": "claude", "url": "https://claude.ai/design/canvas-1", "bytes": 10,
        "savedAt": "2026-01-01T00:00:00.000Z",
    });
    let task = rig.task_with(|record| record["original"] = original);
    let boards = [1, 2, 3].map(|number| {
        board(
            &format!("board-{number}.html"),
            &format!("Board {number}"),
            None,
        )
    });
    rig.put(&task, "original/canvas.json", &manifest(&boards));
    let edit = json!({ "kind": "edit", "artifactId": ARTIFACT, "version": null, "notes": [] });
    let names_boards = |message: &str| message.contains("canvas.json lists its 3 boards in order");

    rig.send(&task, OWN, edit.clone()).await.unwrap();
    assert!(names_boards(&rig.pasted()[0]));
    // The app wrote it, so nobody typed it.
    assert!(!rig.terminals.pastes.lock().unwrap()[0].is_from_person);
    assert_eq!(rig.kept(&task), json!([null, null]));

    rig.memory.fail_at("readFile:/canvas.json");
    rig.send(&task, OWN, edit.clone()).await.unwrap();
    assert!(!names_boards(&rig.pasted()[1]));
    assert!(rig.pasted()[1].contains("Its Original is a saved web page"));
    rig.memory.mend();

    // A second press while the first is held keeps one message, and hands that one over.
    rig.agents.set(|state| state.has_left = true);
    assert_eq!(rig.send(&task, OWN, edit.clone()).await, held());
    assert!(names_boards(&rig.held()[0].1));
    assert_eq!(rig.send(&task, OWN, edit.clone()).await, held());
    assert_eq!(rig.held().len(), 1);
    assert_eq!(rig.held.handed_over.lock().unwrap().len(), 1);

    let refusal = "That artifact has no Original to build from.";
    assert_eq!(
        rig.send(&rig.task(), OWN, edit).await,
        Err(refusal.to_owned())
    );
}

#[tokio::test]
async fn refuses_what_is_no_message() {
    let rig = Rig::new();
    let task = rig.task();
    for (input, refusal) in [
        (Value::Null, "Write a note first"),
        (json!("notes"), "Write a note first"),
        (
            with(notes("a"), json!({ "kind": "canvas" })),
            "Write a note first",
        ),
        (
            with(notes("a"), json!({ "notes": [] })),
            "Write a note first",
        ),
        (
            with(notes("a"), json!({ "artifactId": 5 })),
            "That artifact is gone.",
        ),
        (
            with(notes("a"), json!({ "artifactId": "artifact0009" })),
            "That artifact is gone.",
        ),
        // Nothing outside the folder of pasted images is ever read.
        (
            with(
                notes("a"),
                json!({ "notes": [], "images": [image(1, "/home/dev/secret.png")] }),
            ),
            "Write a note first",
        ),
    ] {
        assert_eq!(
            rig.send(&task, DESIGNER, input).await,
            Err(refusal.to_owned())
        );
    }
    assert_eq!(rig.pasted(), [""; 0]);
}

#[tokio::test]
async fn gives_the_design_guide_to_each_conversation_once() {
    let rig = Rig::new();
    let task = rig.task();
    rig.send(&task, OWN, notes("first")).await.unwrap();
    rig.send(&task, OWN, notes("second")).await.unwrap();
    // An agent that has the guide keeps it when the owner changes it.
    let rule = "Draw every option side by side on one board.";
    let change = json!({ "id": "added-1", "at": null, "text": rule, "after": null });
    *rig.settings.0.lock().unwrap() = vec![serde_json::from_value(change).unwrap()];
    rig.send(&task, OWN, notes("third")).await.unwrap();
    rig.agents.set(|state| state.live = Some("session-2"));
    rig.send(&task, OWN, notes("fourth")).await.unwrap();
    let guided: Vec<bool> = rig
        .pasted()
        .iter()
        .map(|message| is_guided(message))
        .collect();
    assert_eq!(guided, [true, false, false, true]);
    assert!(!rig.pasted()[0].contains(rule) && rig.pasted()[3].contains(rule));

    // An agent that never read it gets it again.
    let rig = Rig::new();
    rig.next_paste_fails();
    let task = rig.task();
    assert_eq!(
        rig.send(&task, DESIGNER, notes("lost")).await,
        Err(CLOSED.to_owned())
    );
    rig.send(&task, DESIGNER, notes("kept")).await.unwrap();
    assert!(rig.pasted().iter().all(|message| is_guided(message)));

    // So does a terminal that moved to a new conversation.
    let rig = Rig::new();
    let task = rig.task();
    for (conversation, text) in [("a", "first"), ("a", "second"), ("b", "third")] {
        rig.sessions
            .add("design-session", &task, "claude", |session| {
                session.agent_session_id = Some(conversation.to_owned());
            });
        rig.send(&task, DESIGNER, notes(text)).await.unwrap();
    }
    let guided: Vec<bool> = rig
        .pasted()
        .iter()
        .map(|message| is_guided(message))
        .collect();
    assert_eq!(guided, [true, false, true]);

    // A held message is the first of the next agent.
    let rig = Rig::new();
    rig.agents.set(|state| state.has_left = true);
    rig.send(&rig.task(), OWN, notes("bluer")).await.unwrap();
    assert!(is_guided(&rig.held()[0].1));
}

#[tokio::test]
async fn a_relay_is_marked_as_the_agents_own() {
    let rig = Rig::new();
    let task = rig.task();
    rig.send(&task, DESIGNER, notes("Recommended first"))
        .await
        .unwrap();
    rig.relay(&task, notes("Recommended first")).await.unwrap();
    let id = note_id_of(ARTIFACT, "Recommended first");
    let line = format!("When unsure, save nothing. Its noteId: the text above is {id}.");
    assert!(rig.pasted()[0].contains(&line));
    assert!(!rig.pasted()[1].contains(&id));
    let kept = json!([
        ["Recommended first", "Recommended first"],
        ["owner", "task_agent"]
    ]);
    assert_eq!(rig.kept(&task), kept);

    // A relay that failed takes back only its own copy.
    rig.next_paste_fails();
    assert!(rig.relay(&task, notes("lost")).await.is_err());
    assert_eq!(rig.kept(&task), kept);
    let typed: Vec<bool> = rig
        .terminals
        .pastes
        .lock()
        .unwrap()
        .iter()
        .map(|paste| paste.is_from_person)
        .collect();
    assert_eq!(typed, [true, false, false]);
}

const CAPTURE: &str = "cG5nLWJ5dGVz";

#[tokio::test]
async fn puts_the_picture_of_the_view_beside_the_session() {
    let rig = Rig::new();
    let task = rig.task();
    let input = with(notes("bluer"), json!({ "capturePngBase64": CAPTURE }));
    let name = format!("artifact-{NOW_MS}.png");
    assert_eq!(
        rig.send(&task, DESIGNER, input.clone()).await,
        sent("design-session")
    );
    assert_eq!(
        *rig.files.there.lock().unwrap(),
        [(name.clone(), "png-bytes".to_owned())]
    );
    assert!(rig.pasted()[0].contains(&format!("/captures/{name}")));
    let target = SessionFileTarget {
        project_path: rig.project_path(),
        session_id: "design-session".to_owned(),
        agent_folder: rig.project_path(),
    };
    assert_eq!(*rig.files.targets.lock().unwrap(), [target]);

    // One the host does not take is left out, and the notes still go. Nobody is told.
    rig.files.not_taken.lock().unwrap().push("artifact-1");
    assert_eq!(
        rig.send(&task, DESIGNER, input).await,
        sent("design-session")
    );
    assert!(rig.pasted()[1].contains("bluer") && !rig.pasted()[1].contains("/captures/"));
}

#[tokio::test]
async fn names_each_image_and_counts_those_that_did_not_go() {
    let rig = Rig::new();
    let task = rig.task();
    let images = |images: &[Value]| json!({ "images": images });
    let alone = with(
        notes(""),
        json!({ "notes": [], "images": [image(1, "/pasted/1.png")] }),
    );
    assert_eq!(
        rig.send(&task, DESIGNER, alone).await,
        sent("design-session")
    );
    let name = format!("artifact-image-1-{NOW_MS}.png");
    assert!(rig.pasted()[0].contains(&format!("Image 1: @/captures/{name}")));
    assert_eq!(
        *rig.files.there.lock().unwrap(),
        [(name, "/pasted/1.png".to_owned())]
    );

    // One is gone, one is no pasted image, and one the host does not take.
    rig.files
        .not_taken
        .lock()
        .unwrap()
        .push("artifact-image-3-");
    let mixed = [
        image(1, "/pasted/gone.png"),
        image(2, "/pasted/2.png"),
        image(3, "/pasted/3.png"),
        image(4, "/home/dev/secret.png"),
        json!({ "number": null, "path": "/pasted/5.png" }),
    ];
    let result = rig
        .send(&task, DESIGNER, with(notes("bluer"), images(&mixed)))
        .await;
    assert_eq!(result, sent_without("design-session", &[4, 1, 3]));
    let message = rig.pasted().remove(1);
    assert!(message.contains("Image 2: @") && message.contains("bluer"));
    for number in [1, 3, 4] {
        assert!(!message.contains(&format!("Image {number}: @")));
    }

    let too_many: Vec<Value> = (1..=MAX_MESSAGE_IMAGES + 1)
        .map(|number| image(number, "/pasted/ok.png"))
        .collect();
    rig.files.not_taken.lock().unwrap().clear();
    let result = rig
        .send(&task, DESIGNER, with(notes("bluer"), images(&too_many)))
        .await;
    assert_eq!(
        result,
        sent_without("design-session", &[MAX_MESSAGE_IMAGES + 1])
    );

    // A held message carries none, and says so for each.
    rig.agents.set(|state| state.has_left = true);
    let mut with_refused = vec![image(1, "/home/dev/secret.png")];
    with_refused.extend((2..=MAX_MESSAGE_IMAGES + 2).map(|number| image(number, "/pasted/ok.png")));
    let result = rig
        .send(&task, OWN, with(notes("bluer"), images(&with_refused)))
        .await
        .unwrap();
    let mut numbers: Vec<usize> = serde_json::from_value(result["imagesNotSent"].clone()).unwrap();
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=MAX_MESSAGE_IMAGES + 2).collect::<Vec<_>>());
}

#[tokio::test]
async fn refuses_a_message_whose_every_image_is_gone() {
    let rig = Rig::new();
    let task = rig.task();
    let gone = image(1, "/pasted/gone.png");
    let input = |images: &[Value]| {
        with(
            notes(""),
            json!({ "notes": [], "images": images, "capturePngBase64": CAPTURE }),
        )
    };
    let one = "The image could not be sent. Paste it again.";
    assert_eq!(
        rig.send(&task, DESIGNER, input(std::slice::from_ref(&gone)))
            .await,
        Err(one.to_owned())
    );
    let two = "The images could not be sent. Paste them again.";
    assert_eq!(
        rig.send(&task, DESIGNER, input(&[gone.clone(), gone]))
            .await,
        Err(two.to_owned())
    );
    // The picture of the view is taken back, for no message names it.
    assert_eq!(rig.files.targets.lock().unwrap().len(), 2);
    assert_eq!(*rig.files.there.lock().unwrap(), []);
    assert_eq!(rig.pasted(), [""; 0]);
}

#[tokio::test]
async fn a_paste_that_failed_takes_everything_back() {
    let rig = Rig::new();
    let task = rig.task();
    rig.next_paste_fails();
    let input = with(
        notes("lost"),
        json!({ "capturePngBase64": CAPTURE, "images": [image(1, "/pasted/1.png"), image(2, "/pasted/2.png")] }),
    );
    assert_eq!(
        rig.send(&task, DESIGNER, input).await,
        Err(CLOSED.to_owned())
    );
    assert_eq!(rig.files.targets.lock().unwrap().len(), 1);
    assert_eq!(*rig.files.there.lock().unwrap(), []);
    assert_eq!(rig.kept(&task), json!([null, null]));
    rig.answers.on_session_gone("design-session");
    assert_eq!(rig.ended(), 0);
}

#[tokio::test]
async fn says_why_the_agent_did_not_take_a_paste() {
    let rig = Rig::new();
    let refusal = "Paste timed out - the agent may be busy. Try again.";
    rig.terminals.ends.lock().unwrap().push_back(PasteEnd {
        is_entered: false,
        failure: Some(PasteFailure::Submit {
            message: refusal.to_owned(),
            cause: plain_error("paste-engine: timed out"),
        }),
    });
    let scope = rig.scope(&rig.task(), DESIGNER);
    let sending = rig
        .deliveries
        .send(scope, notes("lost"), ArtifactNoteSender::Owner);
    let error = sending.await.unwrap_err();
    assert!(
        matches!(&error, PartError::Refused(text) if text == refusal),
        "{error}"
    );
}

#[tokio::test(start_paused = true)]
async fn pastes_one_at_a_time_in_the_order_of_the_calls() {
    let rig = Rig::new();
    let task = rig.task();
    let (start, started) = oneshot::channel::<Result<Option<String>>>();
    let first = DeliveryScope {
        design_session: Box::new(|| async { started.await.unwrap() }.boxed()),
        ..rig.scope(&task, OWN)
    };
    let first = rig
        .deliveries
        .send(first, notes("first"), ArtifactNoteSender::Owner);
    let second = rig.deliveries.send(
        rig.scope(&task, DESIGNER),
        notes("second"),
        ArtifactNoteSender::Owner,
    );
    // The second is asked first, and still waits. Another task's does not.
    let second = tokio::spawn(second);
    let first = tokio::spawn(first);
    let elsewhere = rig.task();
    assert!(rig.order.is_in_flight("project-1", &task));
    rig.send(&elsewhere, DESIGNER, notes("other task"))
        .await
        .unwrap();
    assert_eq!(rig.pasted().len(), 1);

    let go_on = rig.hold_next_paste();
    start.send(Ok(Some("design-session".to_owned()))).unwrap();
    until(|| rig.pasted().len() == 2).await;
    assert!(rig.pasted()[1].contains("first"));
    sleep(Duration::from_millis(20)).await;
    assert_eq!(rig.pasted().len(), 2);
    go_on.send(()).unwrap();
    assert_eq!(
        json!(first.await.unwrap().unwrap()),
        sent("design-session").unwrap()
    );
    second.await.unwrap().unwrap();
    assert!(rig.pasted()[2].contains("second"));
    assert!(!rig.order.is_in_flight("project-1", &task));
}

#[tokio::test]
async fn one_that_failed_stops_no_other() {
    let rig = Rig::new();
    let task = rig.task();
    let failing = DeliveryScope {
        design_session: Box::new(|| ready(Err(plain_error("no agent"))).boxed()),
        ..rig.scope(&task, OWN)
    };
    let first = rig.deliver(failing, notes("first"));
    let second = rig.send(&task, DESIGNER, notes("second"));
    let (first, second) = join(first, second).await;
    assert_eq!(first, Err("no agent".to_owned()));
    assert_eq!(second, sent("design-session"));
    assert_eq!(rig.pasted().len(), 1);
}

#[tokio::test]
async fn tells_a_design_agent_its_whole_job_once() {
    let rig = Rig::new();
    let task = rig.task();
    rig.briefs.brief_in_first_message("design-session");
    rig.next_paste_fails();
    assert!(rig.send(&task, DESIGNER, notes("lost")).await.is_err());
    rig.send(&task, DESIGNER, notes("first")).await.unwrap();
    rig.send(&task, DESIGNER, notes("second")).await.unwrap();
    let pasted = rig.pasted();
    let whole = |message: &String| message.contains("You are the Design agent for this task.");
    assert_eq!(
        pasted.iter().map(whole).collect::<Vec<_>>(),
        [true, true, false]
    );
    assert!(pasted[2].contains(DESIGN_AGENT_REMINDER));
    // The owner's words open the message, so a column that looks for them finds them.
    let openings: Vec<&str> = pasted
        .iter()
        .filter_map(|message| message.lines().next())
        .collect();
    assert_eq!(openings, ["lost", "first", "second"]);
}

fn build_turn(session_id: &str) -> BuildTurn {
    BuildTurn {
        session_id: session_id.to_owned(),
        turn_started_at: 1000,
    }
}

#[tokio::test]
async fn keeps_the_notes_and_closes_the_build_before_the_paste() {
    let rig = Rig::new();
    let task = rig.task();
    let turn = build_turn("design-session");
    let note_save = |task: &str| {
        rig.builds
            .note_save("project-1", task, ARTIFACT, Some(&turn), 1);
    };
    let version_for = |task: &str| {
        rig.builds
            .version_for("project-1", task, ARTIFACT, Some(&turn))
    };
    note_save(&task);
    let seen = Arc::new(Mutex::new(None));
    let (memory, builds) = (rig.memory.clone(), rig.builds.clone());
    let (in_paste, open_turn, own_task) = (seen.clone(), turn.clone(), task.clone());
    *rig.terminals.at_paste.lock().unwrap() = Some(Box::new(move |_| {
        let record = memory.tree()[&format!("{ROOT}/{own_task}/{ARTIFACT}/artifact.json")].clone();
        let version = builds.version_for("project-1", &own_task, ARTIFACT, Some(&open_turn));
        *in_paste.lock().unwrap() = Some((record.contains("\"bluer\""), version));
    }));
    rig.send(&task, DESIGNER, notes("  bluer ")).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), Some((true, None)));

    // A message for an agent that starts closes the build too. One for the next agent does not.
    rig.agents.set(|state| state.is_starting = true);
    note_save(&task);
    rig.send(&task, OWN, notes("rounder")).await.unwrap();
    assert_eq!(version_for(&task), None);
    rig.agents.set(|state| state.is_writable = false);
    note_save(&task);
    rig.send(&task, OWN, notes("wider")).await.unwrap();
    assert_eq!(version_for(&task), Some(1));
}

#[tokio::test]
async fn a_note_that_cannot_be_kept_is_reported_and_still_goes() {
    let rig = Rig::new();
    let task = rig.task();
    rig.memory.fail_at("writeFile:/artifact.json");
    assert_eq!(
        rig.send(&task, DESIGNER, notes("bluer")).await,
        sent("design-session")
    );
    assert_eq!(*rig.reports.errors.lock().unwrap(), ["prompt"]);
}

#[tokio::test]
async fn the_build_ends_with_the_turn_that_answers() {
    let stop = |rig: &Rig, session: &str| rig.answers.on_agent_event(session, AgentTurnEvent::Stop);

    // The send is over, and its Enter never went in, so no stop answers it.
    let rig = Rig::new();
    let task = rig.task();
    rig.terminals.ends.lock().unwrap().push_back(PasteEnd {
        is_entered: false,
        failure: None,
    });
    rig.send(&task, DESIGNER, notes("bluer")).await.unwrap();
    stop(&rig, "design-session");
    assert_eq!(rig.ended(), 0);
    rig.send(&task, DESIGNER, notes("rounder")).await.unwrap();
    stop(&rig, "design-session");
    assert_eq!(rig.ended(), 1);

    // It is noted before the paste, inside of which the answer can come.
    let answers = rig.answers.clone();
    *rig.terminals.at_paste.lock().unwrap() = Some(Box::new(move |paste| {
        answers.on_session_gone(&paste.session_id)
    }));
    rig.send(&task, DESIGNER, notes("wider")).await.unwrap();
    assert_eq!(rig.ended(), 2);

    // For an agent that starts, it lands with the row that carries it.
    let rig = Rig::new();
    let task = rig.task();
    rig.agents.set(|state| state.is_starting = true);
    let row_of = || {
        rig.databases.connection(|connection| {
            let messages = SentSessionMessageRepository::new(connection, &SystemStamps);
            messages
                .list_held_for_task(&task)
                .unwrap()
                .remove(0)
                .message
                .id
        })
    };
    for ended in [1, 2] {
        // The second time the message is held already, and its row is the one that counts.
        rig.send(&task, OWN, notes("bluer")).await.unwrap();
        stop(&rig, "session-1");
        assert_eq!(rig.ended(), ended - 1);
        rig.answers.note_held_landed("session-1", &[row_of()]);
        stop(&rig, "session-1");
        assert_eq!(rig.ended(), ended);
    }

    // A delivery on its way carries the row, so this send starts no build.
    *rig.held.is_claimed.lock().unwrap() = true;
    let no_session = Ok(json!({ "outcome": "sent", "sessionId": null }));
    assert_eq!(rig.send(&task, OWN, notes("bluer")).await, no_session);
    assert_eq!(rig.held.handed_over.lock().unwrap().len(), 1);
    // Neither does one that waits for the next agent.
    rig.agents.set(|state| state.is_writable = false);
    assert_eq!(rig.send(&task, OWN, notes("rounder")).await, held());
    rig.answers.on_session_gone("session-1");
    assert_eq!(rig.ended(), 2);
}

#[tokio::test]
async fn names_the_design_kit_of_the_project() {
    let rig = Rig::new();
    let task = rig.task();
    let place = rig.artifacts.place(&rig.project_path()).unwrap();
    let kit = rig.artifacts.design_kit(&place).unwrap();
    let capture = KitCapture {
        url: "http://localhost:5173/board".to_owned(),
        kit: PageKit {
            sheets: vec![".a{}".to_owned()],
            page: "<main></main>".to_owned(),
            fragments: Vec::new(),
            assets: indexmap::IndexMap::new(),
        },
        picks: Vec::new(),
    };
    let key = KitKey {
        key: "origin-localhost-5173".to_owned(),
        build: None,
    };
    write_design_kit(kit.as_ref(), &capture, &key, NOW_MS)
        .await
        .unwrap();
    let line = "This project has a design kit, captured from http://localhost:5173/board";
    rig.send(&task, OWN, notes("bluer")).await.unwrap();
    assert!(rig.pasted()[0].contains(line));
    let kit_line = rig.deliveries.kit_line(&rig.project_path()).await;
    assert!(kit_line.unwrap().starts_with(line));
}

/// What the brief of a task's own agent takes from here. The tests of its own path are in `tests/design`.
#[tokio::test]
async fn a_brief_waits_in_the_same_line() {
    let rig = Rig::new();
    let task = rig.task();
    let deliveries: Arc<dyn DesignDeliveries> = rig.deliveries.clone();
    assert!(!deliveries.in_flight("project-1", &task));
    let go_on = rig.hold_next_paste();
    let scope = rig.scope(&task, DESIGNER);
    let sending = rig
        .deliveries
        .send(scope, notes("from the view"), ArtifactNoteSender::Owner);
    let sending = tokio::spawn(sending);
    let mut brief = deliveries.take_turn("project-1", &task);
    until(|| !rig.pasted().is_empty()).await;
    assert!((&mut brief).now_or_never().is_none());
    go_on.send(()).unwrap();
    sending.await.unwrap().unwrap();
    let turn = brief.await;
    assert!(deliveries.in_flight("project-1", &task));
    drop(turn);
    assert!(!deliveries.in_flight("project-1", &task));

    *rig.serves.answer.lock().unwrap() = Some("SERVED".to_owned());
    assert_eq!(
        deliveries.serve_line("/repos/app", &task).await.as_deref(),
        Some("SERVED")
    );
    let message = deliveries.brief_message(
        "Draw the settings page.",
        &BriefAbout {
            brief: DESIGN_AGENT_REMINDER,
            guide: Some("A guide"),
            design_kit: Some("SERVED"),
            wireframe_boards: &[],
        },
    );
    assert!(message.starts_with(DESIGN_AGENT_REMINDER));
    assert!(message.contains("SERVED") && message.ends_with("\n\nDraw the settings page."));

    let turn = build_turn("design-session");
    rig.builds
        .note_save("project-1", &task, "one", Some(&turn), 1);
    rig.builds
        .note_save("project-1", "task-other", "two", Some(&turn), 5);
    deliveries.close_task_builds("project-1", &task);
    let open = |task: &str, artifact: &str| {
        rig.builds
            .version_for("project-1", task, artifact, Some(&turn))
    };
    assert_eq!(
        (open(&task, "one"), open("task-other", "two")),
        (None, Some(5))
    );
}

#[tokio::test]
async fn a_brief_names_the_newest_wireframes_of_the_task() {
    let rig = Rig::new();
    let project = project(&rig.project_path());
    let store = rig
        .artifacts
        .store(&rig.artifacts.place_of(&project))
        .unwrap();
    let none = rig
        .deliveries
        .newest_wireframe_boards(&project, "task-1")
        .await;
    assert!(none.unwrap().is_empty());
    let boards = [board("cart.html", "Cart", Some("wireframe"))];
    let files = vec![
        canvas_manifest_file(&canvas_of(&boards)).unwrap(),
        ArtifactFileInput::bytes("cart.html", "<p>cart</p>"),
    ];
    let input = SaveVersionInput {
        task_id: "task-1".to_owned(),
        name: Some("Shop".to_owned()),
        files,
        ..SaveVersionInput::default()
    };
    store.save_version(&input).await.unwrap();
    let named = rig
        .deliveries
        .newest_wireframe_boards(&project, "task-1")
        .await;
    assert_eq!(named.unwrap().len(), 1);
}

pub fn project(path: &str) -> Project {
    serde_json::from_value(json!({
        "id": "project-1", "name": "App", "path": path, "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0,
        "last_opened": "2026-01-01T00:00:00.000Z", "created_at": "2026-01-01T00:00:00.000Z",
    }))
    .unwrap()
}

#[tokio::test]
async fn a_delivery_is_in_flight_from_the_call_to_its_end() {
    let order = DeliveryOrder::default();
    assert!(!order.is_in_flight("project-1", "task-1"));
    let (end_first, first_ends) = oneshot::channel::<&str>();
    let (end_second, second_ends) = oneshot::channel::<&str>();
    let first = order.run("project-1", "task-1", first_ends);
    let second = order.run("project-1", "task-1", second_ends);
    assert!(order.is_in_flight("project-1", "task-1"));
    assert!(!order.is_in_flight("project-1", "task-2"));
    assert!(!order.is_in_flight("project-2", "task-1"));
    end_second.send("second").unwrap();
    let mut second = Box::pin(second);
    assert!((&mut second).now_or_never().is_none());
    end_first.send("first").unwrap();
    assert_eq!(first.await, Ok("first"));
    assert!(order.is_in_flight("project-1", "task-1"));
    assert_eq!(second.await, Ok("second"));
    assert!(!order.is_in_flight("project-1", "task-1"));

    // One that is called off leaves the line.
    let called_off = order.run("project-1", "task-1", ready(()));
    let next = order.run("project-1", "task-1", ready("next"));
    drop(called_off);
    assert_eq!(next.await, "next");
    assert!(!order.is_in_flight("project-1", "task-1"));
}

/// Notes on the Original name no version's folder, because no version holds what was marked.
#[tokio::test]
async fn notes_on_the_original_send_the_agent_to_no_version() {
    let rig = Rig::new();
    let original = json!({
        "kind": "image", "url": null, "bytes": 10, "savedAt": "2026-01-01T00:00:00.000Z",
    });
    let task = rig.task_with(|record| record["original"] = original);
    let folder = format!("{ARTIFACT}/v1");
    rig.send(&task, OWN, notes("bluer")).await.unwrap();
    assert!(rig.pasted()[0].contains(&folder), "{}", rig.pasted()[0]);
    let on_original = with(notes("greener"), json!({ "version": "original" }));
    rig.send(&task, OWN, on_original).await.unwrap();
    assert!(!rig.pasted()[1].contains(&folder), "{}", rig.pasted()[1]);
}

/// A delivery that is called off does not let the one behind it pass the one before it.
#[tokio::test]
async fn a_delivery_still_waits_for_the_first_when_the_one_between_is_called_off() {
    let order = DeliveryOrder::default();
    let (end_first, first_ends) = oneshot::channel::<&str>();
    let first = order.run("project-1", "task-1", first_ends);
    let second = order.run("project-1", "task-1", ready("second"));
    let third = order.run("project-1", "task-1", ready("third"));
    drop(second);
    let mut third = Box::pin(third);
    assert!((&mut third).now_or_never().is_none());
    end_first.send("first").unwrap();
    assert_eq!(first.await, Ok("first"));
    assert_eq!(third.await, "third");
}

/// The store of a host names the host's own paths, so they are not turned into the host's a second time.
#[tokio::test]
async fn a_folder_that_the_store_of_a_host_names_is_sent_as_it_is() {
    let rig = Rig::new();
    let task = rig.task_with(|_| {});
    rig.memory.is_on_host();
    let scope = DeliveryScope {
        project_path: "/p".to_owned(),
        ..rig.scope(&task, OWN)
    };
    rig.deliver(scope, notes("bluer")).await.unwrap();
    let there = format!("Its files are in {ROOT}/{task}/{ARTIFACT}/v1.");
    assert!(rig.pasted()[0].contains(&there), "{}", rig.pasted()[0]);
}
