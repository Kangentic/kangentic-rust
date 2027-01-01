//! A Publish from its press to its end, with the cases of `artifact-publish.test.ts`,
//! `artifact-publish-wiring.test.ts`, `artifact-publish-report.test.ts` and `publish-buttons-shown.test.ts`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::ready;
use kangentic_agent_common::agent::artifact_publishing::PublishCalls;
use kangentic_agent_launch::board_prompts::PasteFailure;
use kangentic_app_access::PartError;
use kangentic_artifacts::artifacts::design_agent_prompt::DesignAgentBriefs;
use kangentic_artifacts::delivery::delivery_order::DeliveryOrder;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::publish::build::{PublishBuild, UnfinishedPage};
use kangentic_artifacts::publish::buttons::PublishButtonsShown;
use kangentic_artifacts::publish::publisher::{
    AGENT_BUSY_PUBLISHING, ALREADY_PUBLISHING, ArtifactPublisher, BoundPublish,
    NO_PUBLISHING_AGENT, PUBLISH_DEADLINE, PUBLISH_LINK_GRACE, PublishHost, PublishRequest,
    WritePublish,
};
use kangentic_artifacts::publish::report::{PublishReports, PublishToolOutcome};
use kangentic_artifacts::publish::wiring::{AppPublishHost, AppPublishParts};
use kangentic_artifacts::store::{ArtifactFileInput, LocalArtifactStore, SaveVersionInput};
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_content::artifacts::local_artifacts::publish_button_key;
use kangentic_shared_types::{
    ArtifactPublishEndedEvent, ArtifactPublishEndedEventOutcome, ArtifactPublishFailure,
    ArtifactPublishing, LocalArtifactPublishedForm, LocalArtifactsChangedEvent, Number, ipc,
};
use serde_json::json;
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, yield_now};
use tokio::time::{Instant, sleep};

use super::app::{
    FakeDatabases, FakeReports, FakeSessions, FakeTerminals, FakeWindows, PasteEnd, Pasted,
    local_artifacts,
};
use super::support::{MemoryFs, NOW_MS, ROOT, machine, plain_error};

const PAGE: &str = "https://claude.ai/public/artifacts/0000aaaa-1111-2222-3333-444455556666";
const OTHER_PAGE: &str = "https://claude.ai/public/artifacts/7777cccc-1111-2222-3333-444455556666";
const AGENT: &str = "design-1";
const MS: Duration = Duration::from_millis(1);

fn calls(lines: &[&str], results_to_create: u32) -> PublishCalls {
    PublishCalls {
        lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        results_to_update: 1,
        results_to_create,
    }
}

fn page_build() -> PublishBuild {
    PublishBuild {
        form: LocalArtifactPublishedForm::Page,
        files: vec!["index.html".to_owned()],
        previous_url: None,
        calls: calls(&["CALL ONE"], 1),
    }
}

/// A canvas: made empty, then filled by one upload.
fn canvas_build(previous_url: Option<&str>) -> PublishBuild {
    PublishBuild {
        form: LocalArtifactPublishedForm::Canvas,
        files: vec!["project/canvas.json".to_owned()],
        previous_url: previous_url.map(str::to_owned),
        calls: calls(&["CREATE", "UPLOAD"], 2),
    }
}

fn writes(build: PublishBuild) -> Option<WritePublish> {
    Some(Box::new(move |_, _| Box::pin(ready(Ok(build)))))
}

/// Files that are done when the test says so.
fn writes_later() -> (oneshot::Sender<Result<PublishBuild>>, Option<WritePublish>) {
    let (finish, built) = oneshot::channel();
    let write: WritePublish = Box::new(move |_, _| Box::pin(async move { built.await.unwrap() }));
    (finish, Some(write))
}

struct Host {
    started: Instant,
    order: DeliveryOrder,
    pastes: Mutex<Vec<(String, String)>>,
    paste_fails: bool,
    bind_fails: bool,
    /// The project's database cannot be read.
    title_fails: AtomicBool,
    /// The database is gone once the link was written.
    bind_breaks_title: bool,
    /// What happens while a Publish with no link is reported.
    on_no_link: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// The paste waits for it.
    hold: Mutex<Option<oneshot::Receiver<()>>>,
    shown_button: Option<&'static str>,
    bound: Mutex<Vec<BoundPublish>>,
    ended: Mutex<Vec<ArtifactPublishEndedEvent>>,
    reports: Mutex<Vec<String>>,
    no_link: Mutex<Vec<String>>,
}

#[async_trait]
impl PublishHost for Host {
    fn now_ms(&self) -> i64 {
        1_000 + i64::try_from(self.started.elapsed().as_millis()).unwrap()
    }

    async fn submit(&self, session_id: &str, message: String) -> Result<()> {
        let paste = (session_id.to_owned(), message);
        self.pastes.lock().unwrap().push(paste);
        if self.paste_fails {
            return Err(plain_error("paste failed"));
        }
        let hold = self.hold.lock().unwrap().take();
        if let Some(hold) = hold {
            hold.await.unwrap();
        }
        Ok(())
    }

    fn brief_for(&self, _session_id: &str) -> &'static str {
        "Only draw."
    }

    fn briefed(&self, _session_id: &str) {}

    fn account_of(&self, _session_id: &str) -> Option<String> {
        Some("account-1".to_owned())
    }

    fn task_title_of(&self, _project_id: &str, _task_id: &str) -> Result<Option<String>> {
        if self.title_fails.load(Ordering::SeqCst) {
            return Err(plain_error("database is locked"));
        }
        Ok(Some("Redesign the checkout".to_owned()))
    }

    fn button_shown(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
        version: Number,
    ) -> bool {
        let key = format!("{project_id}:{task_id}:{artifact_id}:{version}");
        self.shown_button == Some(key.as_str())
    }

    async fn bind(&self, publish: BoundPublish) -> Result<()> {
        if self.bind_fails {
            return Err(plain_error("disk full"));
        }
        self.bound.lock().unwrap().push(publish);
        if self.bind_breaks_title {
            self.title_fails.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn ended(&self, event: ArtifactPublishEndedEvent) {
        self.ended.lock().unwrap().push(event);
    }

    fn report(&self, _error: &PartError, stage: &str) {
        self.reports.lock().unwrap().push(stage.to_owned());
    }

    fn report_no_link(
        &self,
        session_id: &str,
        failure: ArtifactPublishFailure,
        publish_tool: PublishToolOutcome,
    ) {
        let report = format!(
            "{session_id} {} {}",
            failure.as_str(),
            publish_tool.as_str()
        );
        self.no_link.lock().unwrap().push(report);
        if let Some(meanwhile) = self.on_no_link.lock().unwrap().take() {
            meanwhile();
        }
    }
}

struct Rig {
    host: Arc<Host>,
    publisher: Arc<ArtifactPublisher>,
    store: LocalArtifactStore,
}

impl Rig {
    fn with(change: impl FnOnce(&mut Host)) -> Self {
        let mut host = Host {
            started: Instant::now(),
            order: DeliveryOrder::default(),
            pastes: Mutex::default(),
            paste_fails: false,
            bind_fails: false,
            title_fails: AtomicBool::new(false),
            bind_breaks_title: false,
            on_no_link: Mutex::default(),
            hold: Mutex::default(),
            shown_button: None,
            bound: Mutex::default(),
            ended: Mutex::default(),
            reports: Mutex::default(),
            no_link: Mutex::default(),
        };
        change(&mut host);
        let host = Arc::new(host);
        let memory = MemoryFs::default();
        for id in ["art000000001", "art000000002"] {
            let record = json!({
                "id": id, "taskId": "task-1", "name": "Pricing page", "kind": "page", "original": null,
                "versions": [
                    { "number": 1, "savedAt": "2026-12-08T00:00:00.000Z", "bytes": 10 },
                    { "number": 2, "savedAt": "2026-12-09T00:00:00.000Z", "bytes": 10 },
                ],
                "nextVersion": 3,
                "createdAt": "2026-12-08T00:00:00.000Z", "updatedAt": "2026-12-09T00:00:00.000Z",
            });
            memory.put(
                &format!("{ROOT}/task-1/{id}/artifact.json"),
                &record.to_string(),
            );
        }
        Self {
            publisher: ArtifactPublisher::new(host.clone(), host.order.clone()),
            store: LocalArtifactStore::new(Arc::new(memory), Arc::default(), machine()),
            host,
        }
    }

    fn new() -> Self {
        Self::with(|_| {})
    }

    /// A rig whose paste waits for the sender.
    fn held() -> (oneshot::Sender<()>, Self) {
        let (confirm, confirmed) = oneshot::channel();
        (
            confirm,
            Self::with(|host| *host.hold.get_mut().unwrap() = Some(confirmed)),
        )
    }

    fn request(&self) -> PublishRequest {
        PublishRequest {
            project_id: "project-1".to_owned(),
            task_id: "task-1".to_owned(),
            artifact_id: "art000000001".to_owned(),
            version: Number::from(2),
            store: self.store.clone(),
            build: writes(page_build()),
            design_agent_session: Box::pin(ready(Ok(Some(AGENT.to_owned())))),
        }
    }

    async fn publish(&self, change: impl FnOnce(&mut PublishRequest)) {
        assert_eq!(self.refusal(change).await, None);
    }

    /// Why a Publish was refused.
    async fn refusal(&self, change: impl FnOnce(&mut PublishRequest)) -> Option<String> {
        let mut request = self.request();
        change(&mut request);
        let done = self.publisher.publish(request).await;
        done.err().map(|error| error.to_string())
    }

    /// A Publish that goes on while the test does.
    async fn start(&self, build: Option<WritePublish>) -> JoinHandle<Result<()>> {
        let request = PublishRequest {
            build,
            ..self.request()
        };
        let publisher = self.publisher.clone();
        let publishing = tokio::spawn(async move { publisher.publish(request).await });
        settled().await;
        publishing
    }

    async fn links(&self, urls: &[&str]) {
        let urls: Vec<String> = urls.iter().map(|url| (*url).to_owned()).collect();
        self.publisher.on_links(AGENT, &urls);
        settled().await;
    }

    fn turn_ended(&self, started_at: i64) {
        self.publisher.on_turn_ended(AGENT, Some(started_at));
    }

    fn running(&self) -> Vec<ArtifactPublishing> {
        self.publisher.publishing("project-1", "task-1")
    }

    fn pasted(&self) -> usize {
        self.host.pastes.lock().unwrap().len()
    }

    fn bound(&self) -> Vec<String> {
        let bound = self.host.bound.lock().unwrap();
        bound.iter().map(|publish| publish.url.clone()).collect()
    }

    /// How each Publish ended: its link, or its failure.
    fn ends(&self) -> Vec<String> {
        let ended = self.host.ended.lock().unwrap();
        let shown = ended.iter().map(|event| match event.outcome {
            ArtifactPublishEndedEventOutcome::Published => event.url.clone().unwrap(),
            ArtifactPublishEndedEventOutcome::Failed => event.failure.unwrap().as_str().to_owned(),
        });
        shown.collect()
    }

    fn no_link(&self) -> Vec<String> {
        self.host.no_link.lock().unwrap().clone()
    }
}

/// Lets everything run that waits for nothing.
async fn settled() {
    for _ in 0..50 {
        yield_now().await;
    }
}

async fn advance(time: Duration) {
    sleep(time).await;
    settled().await;
}

const NONE: [&str; 0] = [];

#[tokio::test(start_paused = true)]
async fn is_refused_when_no_design_agent_can_publish_or_the_version_is_gone() {
    let rig = Rig::new();
    let refused = rig.refusal(|request| request.build = None).await;
    assert_eq!(refused.as_deref(), Some(NO_PUBLISHING_AGENT));
    let refused = rig
        .refusal(|request| request.design_agent_session = Box::pin(ready(Ok(None))))
        .await;
    assert_eq!(refused.as_deref(), Some(NO_PUBLISHING_AGENT));
    let refused = rig
        .refusal(|request| request.version = Number::from(5))
        .await;
    assert_eq!(refused.as_deref(), Some("That version is gone."));
    let refused = rig
        .refusal(|request| "art000000009".clone_into(&mut request.artifact_id))
        .await;
    assert_eq!(refused.as_deref(), Some("That artifact is gone."));
    assert_eq!(rig.pasted(), 0);
}

#[tokio::test(start_paused = true)]
async fn pastes_the_fixed_request_and_shows_as_running_until_it_ends() {
    let rig = Rig::new();
    rig.publish(|_| {}).await;
    let (session_id, message) = rig.host.pastes.lock().unwrap()[0].clone();
    assert_eq!(session_id, AGENT);
    assert!(message.contains("pressed Publish on v2 of the local artifact \"Pricing page\""));
    assert!(message.contains("CALL ONE"));
    let running = ArtifactPublishing {
        artifact_id: "art000000001".to_owned(),
        version: Number::from(2),
    };
    assert_eq!(rig.running(), [running]);
    assert_eq!(rig.publisher.publishing("project-1", "task-2"), []);

    let refused = rig.refusal(|_| {}).await;
    assert_eq!(refused.as_deref(), Some(ALREADY_PUBLISHING));
    let refused = rig
        .refusal(|request| "art000000002".clone_into(&mut request.artifact_id))
        .await;
    assert_eq!(refused.as_deref(), Some(AGENT_BUSY_PUBLISHING));
    assert_eq!(rig.pasted(), 1);
}

#[tokio::test(start_paused = true)]
async fn forgets_a_publish_whose_paste_or_files_failed() {
    let rig = Rig::with(|host| host.paste_fails = true);
    assert_eq!(rig.refusal(|_| {}).await.as_deref(), Some("paste failed"));
    assert_eq!((rig.running(), rig.ends()), (vec![], vec![]));

    let rig = Rig::new();
    let (finish, build) = writes_later();
    let publishing = rig.start(build).await;
    assert_eq!(rig.running().len(), 1);
    assert!(
        finish
            .send(Err(plain_error("The boards could not be drawn.")))
            .is_ok()
    );
    let failed = publishing.await.unwrap().unwrap_err();
    assert_eq!(failed.to_string(), "The boards could not be drawn.");
    assert_eq!((rig.running(), rig.pasted()), (vec![], 0));
}

#[tokio::test(start_paused = true)]
async fn takes_no_link_and_no_turn_end_from_before_the_request() {
    let rig = Rig::new();
    let (finish, build) = writes_later();
    let publishing = rig.start(build).await;
    rig.links(&[OTHER_PAGE]).await;
    rig.publisher.on_turn_ended(AGENT, None);
    assert!(finish.send(Ok(page_build())).is_ok());
    publishing.await.unwrap().unwrap();
    advance(PUBLISH_LINK_GRACE * 2).await;
    assert_eq!(rig.ends(), NONE);
    rig.links(&[PAGE]).await;
    assert_eq!(rig.bound(), [PAGE]);
}

#[tokio::test(start_paused = true)]
async fn lets_a_note_that_was_sent_meanwhile_go_first() {
    let rig = Rig::new();
    let note = rig.host.order.take_turn("project-1", "task-1").await;
    let publishing = rig.start(writes(page_build())).await;
    let note_turn_started_at = rig.host.now_ms();
    assert_eq!(rig.pasted(), 0);
    rig.links(&[OTHER_PAGE]).await;
    advance(MS * 1_000).await;
    drop(note);
    publishing.await.unwrap().unwrap();
    assert_eq!(rig.pasted(), 1);
    rig.turn_ended(note_turn_started_at);
    advance(PUBLISH_LINK_GRACE * 2).await;
    assert_eq!((rig.ends(), rig.bound()), (vec![], vec![]));
}

#[tokio::test(start_paused = true)]
async fn asks_nothing_of_an_agent_that_exited_before_its_turn_or_its_files() {
    let rig = Rig::new();
    let note = rig.host.order.take_turn("project-1", "task-1").await;
    let publishing = rig.start(writes(page_build())).await;
    rig.publisher.on_session_gone(AGENT, false);
    drop(note);
    publishing.await.unwrap().unwrap();
    assert_eq!(
        (rig.pasted(), rig.ends()),
        (0, vec!["agent-exited".to_owned()])
    );

    let rig = Rig::new();
    let (finish, build) = writes_later();
    let publishing = rig.start(build).await;
    rig.publisher.on_session_gone(AGENT, false);
    assert!(finish.send(Ok(page_build())).is_ok());
    publishing.await.unwrap().unwrap();
    assert_eq!(
        (rig.pasted(), rig.ends()),
        (0, vec!["agent-exited".to_owned()])
    );
}

#[tokio::test(start_paused = true)]
async fn a_canvas_ends_at_its_last_upload_and_an_updated_one_at_its_first() {
    let rig = Rig::new();
    rig.publish(|request| request.build = writes(canvas_build(None)))
        .await;
    rig.links(&[PAGE]).await;
    assert_eq!(rig.ends(), NONE);
    rig.links(&[PAGE]).await;
    assert_eq!(rig.ends(), [PAGE]);
    let bound = rig.host.bound.lock().unwrap()[0].clone();
    assert_eq!(bound.form, LocalArtifactPublishedForm::Canvas);
    assert_eq!(bound.files, ["project/canvas.json"]);

    let rig = Rig::new();
    rig.publish(|request| request.build = writes(canvas_build(Some(PAGE))))
        .await;
    rig.links(&[PAGE]).await;
    assert_eq!(rig.ends(), [PAGE]);
}

#[tokio::test(start_paused = true)]
async fn the_next_try_fills_the_page_that_one_left_halfway() {
    let rig = Rig::new();
    let handed = Arc::new(Mutex::new(Vec::new()));
    let build = || -> Option<WritePublish> {
        let handed = handed.clone();
        Some(Box::new(move |_, unfinished: Option<UnfinishedPage>| {
            let build = canvas_build(unfinished.as_ref().map(|page| page.url.as_str()));
            handed.lock().unwrap().push(unfinished);
            Box::pin(ready(Ok(build)))
        }))
    };
    rig.publish(|request| request.build = build()).await;
    rig.links(&[PAGE]).await;
    rig.turn_ended(rig.host.now_ms());
    advance(PUBLISH_LINK_GRACE).await;
    assert_eq!(rig.ends(), ["no-link"]);
    assert_eq!(rig.no_link(), ["design-1 no-link unfinished"]);
    assert_eq!(rig.bound(), NONE);

    rig.publish(|request| request.build = build()).await;
    rig.links(&[PAGE]).await;
    assert_eq!(rig.bound(), [PAGE]);

    // It is filled, so a later publish goes by the artifact's own record.
    rig.publish(|request| request.build = build()).await;
    let page = UnfinishedPage {
        url: PAGE.to_owned(),
        form: LocalArtifactPublishedForm::Canvas,
        files: vec!["project/canvas.json".to_owned()],
    };
    assert_eq!(*handed.lock().unwrap(), [None, Some(page), None]);
}

#[tokio::test(start_paused = true)]
async fn the_link_becomes_the_artifacts_page_and_never_a_link_of_the_task() {
    let rig = Rig::with(|host| host.shown_button = Some("project-1:task-1:art000000001:2"));
    rig.publish(|_| {}).await;
    assert!(rig.publisher.is_publish_link(AGENT, PAGE));
    rig.links(&[PAGE]).await;
    let bound = rig.host.bound.lock().unwrap()[0].clone();
    assert_eq!(
        (
            bound.artifact_id.as_str(),
            bound.version,
            bound.url.as_str()
        ),
        ("art000000001", Number::from(2), PAGE)
    );
    assert_eq!(bound.account_id.as_deref(), Some("account-1"));
    let event = serde_json::to_value(&rig.host.ended.lock().unwrap()[0]).unwrap();
    assert_eq!(
        event,
        json!({
            "projectId": "project-1", "taskId": "task-1", "artifactId": "art000000001", "version": 2,
            "artifactName": "Pricing page", "taskTitle": "Redesign the checkout", "buttonShown": true,
            "outcome": "published", "url": PAGE,
        })
    );
    assert_eq!(rig.running(), []);
    // The agent's words can quote the link later.
    assert!(rig.publisher.is_publish_link(AGENT, PAGE));
    assert!(!rig.publisher.is_publish_link(AGENT, OTHER_PAGE));
}

#[tokio::test(start_paused = true)]
async fn a_link_counts_before_the_paste_is_confirmed() {
    let (confirm, rig) = Rig::held();
    let publishing = rig.start(writes(page_build())).await;
    rig.links(&[PAGE]).await;
    confirm.send(()).unwrap();
    publishing.await.unwrap().unwrap();
    // No deadline is set after the fact.
    advance(PUBLISH_DEADLINE * 2).await;
    assert_eq!(rig.ends(), [PAGE]);
}

#[tokio::test(start_paused = true)]
async fn takes_the_right_link_of_those_it_is_given() {
    let rig = Rig::new();
    rig.publish(|_| {}).await;
    let issue = "https://github.com/example/project/issues/12";
    assert!(!rig.publisher.is_publish_link(AGENT, issue));
    rig.links(&[issue]).await;
    assert_eq!(rig.running().len(), 1);
    let link = "https://claude.ai/code/artifact/0000aaaa-1111-2222-3333-444455556666";
    rig.links(&[issue, link]).await;
    assert_eq!(rig.ends(), [link]);

    let rig = Rig::new();
    let build = PublishBuild {
        previous_url: Some(PAGE.to_owned()),
        ..page_build()
    };
    rig.publish(|request| request.build = writes(build)).await;
    rig.links(&[OTHER_PAGE, PAGE]).await;
    assert_eq!(rig.bound(), [PAGE]);
}

#[tokio::test(start_paused = true)]
async fn a_link_that_cannot_be_written_fails_and_is_reported() {
    let rig = Rig::with(|host| host.bind_fails = true);
    rig.publish(|_| {}).await;
    rig.links(&[PAGE]).await;
    assert_eq!(rig.ends(), ["not-saved"]);
    assert_eq!(*rig.host.reports.lock().unwrap(), ["bind"]);
    assert_eq!(rig.no_link(), NONE);
}

#[tokio::test(start_paused = true)]
async fn fails_a_grace_after_the_turn_that_read_the_request() {
    let rig = Rig::new();
    let begun_before = rig.host.now_ms() - 30_000;
    rig.publish(|_| {}).await;
    rig.turn_ended(begun_before);
    advance(PUBLISH_LINK_GRACE * 2).await;
    assert_eq!(rig.ends(), NONE);
    rig.turn_ended(rig.host.now_ms() - 4_000);
    advance(PUBLISH_LINK_GRACE - MS).await;
    assert_eq!(rig.ends(), NONE);
    advance(MS).await;
    assert_eq!(rig.ends(), ["no-link"]);

    let rig = Rig::new();
    rig.publish(|_| {}).await;
    rig.turn_ended(rig.host.now_ms());
    advance(PUBLISH_LINK_GRACE / 2).await;
    rig.links(&[PAGE]).await;
    advance(PUBLISH_LINK_GRACE).await;
    assert_eq!(rig.ends(), [PAGE]);
}

#[tokio::test(start_paused = true)]
async fn fails_when_its_turn_ended_before_the_paste_was_confirmed() {
    let (confirm, rig) = Rig::held();
    let publishing = rig.start(writes(page_build())).await;
    rig.turn_ended(rig.host.now_ms());
    advance(PUBLISH_LINK_GRACE * 2).await;
    assert_eq!(rig.ends(), NONE);
    confirm.send(()).unwrap();
    publishing.await.unwrap().unwrap();
    advance(PUBLISH_LINK_GRACE).await;
    assert_eq!(rig.ends(), ["no-link"]);
}

#[tokio::test(start_paused = true)]
async fn ends_once_when_its_session_does() {
    let rig = Rig::new();
    rig.publish(|_| {}).await;
    rig.publisher.on_session_gone(AGENT, false);
    assert!(!rig.publisher.is_publish_link(AGENT, PAGE));
    rig.links(&[PAGE]).await;
    assert_eq!(
        (rig.ends(), rig.bound()),
        (vec!["agent-exited".to_owned()], vec![])
    );
    assert_eq!(rig.no_link(), NONE);
}

#[tokio::test(start_paused = true)]
async fn takes_no_other_publish_until_the_turn_it_timed_out_in_ends() {
    let rig = Rig::new();
    rig.publish(|_| {}).await;
    advance(PUBLISH_DEADLINE).await;
    assert_eq!(rig.ends(), ["timed-out"]);

    let second = |request: &mut PublishRequest| "art000000002".clone_into(&mut request.artifact_id);
    assert_eq!(
        rig.refusal(second).await.as_deref(),
        Some(AGENT_BUSY_PUBLISHING)
    );
    rig.links(&[PAGE]).await;
    assert_eq!(rig.bound(), NONE);
    rig.turn_ended(1_000);
    rig.publish(second).await;
    assert_eq!(rig.pasted(), 2);
}

#[tokio::test(start_paused = true)]
async fn reports_what_the_publish_tool_did_when_no_link_came() {
    let quiet = Rig::new();
    // Nothing waits yet, so it marks nothing.
    quiet.publisher.on_publish_without_link(AGENT);
    quiet.publish(|_| {}).await;
    quiet.turn_ended(quiet.host.now_ms());
    advance(PUBLISH_LINK_GRACE).await;
    assert_eq!(quiet.no_link(), ["design-1 no-link not_seen"]);

    let bare = Rig::new();
    bare.publish(|_| {}).await;
    bare.publisher.on_publish_without_link(AGENT);
    bare.turn_ended(bare.host.now_ms());
    advance(PUBLISH_LINK_GRACE).await;
    assert_eq!(bare.no_link(), ["design-1 no-link no_link"]);

    let unknown = Rig::new();
    unknown.publish(|_| {}).await;
    unknown.links(&["https://example.com/page"]).await;
    unknown.links(&[]).await;
    advance(PUBLISH_DEADLINE).await;
    assert_eq!(unknown.no_link(), ["design-1 timed-out unrecognised_link"]);

    let died = Rig::new();
    died.publish(|_| {}).await;
    died.publisher.on_publish_without_link(AGENT);
    died.publisher.on_session_gone(AGENT, true);
    died.publisher.on_session_gone(AGENT, true);
    assert_eq!(died.no_link(), ["design-1 agent-exited no_link"]);
    assert_eq!(died.ends(), ["agent-exited"]);

    let published = Rig::new();
    published.publish(|_| {}).await;
    published.publisher.on_publish_without_link(AGENT);
    published.links(&[PAGE]).await;
    advance(PUBLISH_DEADLINE).await;
    assert_eq!(published.no_link(), NONE);
}

/// The original reads the title before it keeps the link, and throws there.
#[tokio::test(start_paused = true)]
async fn a_publish_whose_task_cannot_be_read_ends_without_a_word() {
    let linked = Rig::new();
    linked.publish(|_| {}).await;
    linked.host.title_fails.store(true, Ordering::SeqCst);
    linked.links(&[PAGE]).await;
    assert_eq!((linked.bound(), linked.ends()), (vec![], vec![]));
    assert_eq!(linked.running(), []);

    let timed_out = Rig::new();
    timed_out.publish(|_| {}).await;
    timed_out.host.title_fails.store(true, Ordering::SeqCst);
    advance(PUBLISH_DEADLINE).await;
    assert_eq!((timed_out.running(), timed_out.ends()), (vec![], vec![]));
}

/// The press that waited longer for its agent finds the other one's Publish on the list.
#[tokio::test(start_paused = true)]
async fn two_presses_that_waited_for_agents_publish_the_artifact_once() {
    let rig = Rig::new();
    let (agent_up, waits) = oneshot::channel::<()>();
    let mut slow = rig.request();
    slow.design_agent_session = Box::pin(async move {
        waits.await.unwrap();
        Ok(Some("design-2".to_owned()))
    });
    let publisher = rig.publisher.clone();
    let first = tokio::spawn(async move { publisher.publish(slow).await });
    settled().await;
    rig.publish(|_| {}).await;
    agent_up.send(()).unwrap();
    let refused = first.await.unwrap().unwrap_err();
    assert_eq!(refused.to_string(), ALREADY_PUBLISHING);
    assert_eq!(rig.pasted(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_link_that_lands_as_the_agent_dies_is_kept_and_told_once() {
    let rig = Rig::new();
    rig.publish(|_| {}).await;
    let publisher = rig.publisher.clone();
    *rig.host.on_no_link.lock().unwrap() = Some(Box::new(move || {
        publisher.on_links(AGENT, &[PAGE.to_owned()]);
    }));
    rig.publisher.on_session_gone(AGENT, true);
    settled().await;
    assert_eq!(rig.bound(), [PAGE]);
    assert_eq!(rig.ends(), [PAGE]);
}

#[tokio::test(start_paused = true)]
async fn a_task_that_cannot_be_read_after_the_link_keeps_it_and_tells_nothing() {
    let rig = Rig::with(|host| host.bind_breaks_title = true);
    rig.publish(|_| {}).await;
    rig.links(&[PAGE]).await;
    assert_eq!((rig.bound(), rig.ends()), (vec![PAGE.to_owned()], vec![]));
}

/// The original's error leaves before it forgets the session.
#[tokio::test(start_paused = true)]
async fn a_session_that_goes_while_its_task_cannot_be_read_keeps_its_links() {
    let rig = Rig::new();
    rig.publish(|_| {}).await;
    rig.links(&[PAGE]).await;
    rig.publish(|request| "art000000002".clone_into(&mut request.artifact_id))
        .await;
    rig.host.title_fails.store(true, Ordering::SeqCst);
    rig.publisher.on_session_gone(AGENT, false);
    assert!(rig.publisher.is_publish_link(AGENT, PAGE));
    assert_eq!(rig.running(), []);
}

#[tokio::test]
async fn the_app_tells_every_window_how_a_publish_ended_and_when_it_is() {
    let app = App::new().await;
    assert_eq!(app.host.now_ms(), NOW_MS);
    let event: ArtifactPublishEndedEvent = serde_json::from_value(json!({
        "projectId": "project-1", "taskId": "task-1", "artifactId": "art000000001", "version": 2,
        "artifactName": "Pricing page", "taskTitle": null, "buttonShown": false,
        "outcome": "failed", "failure": "no-link",
    }))
    .unwrap();
    let sent = serde_json::to_value(&event).unwrap();
    app.host.ended(event);
    let told = [(ipc::ARTIFACTS_PUBLISH_ENDED.to_owned(), sent)];
    assert_eq!(*app.windows.told.lock().unwrap(), told);
}

#[test]
fn a_failed_publish_is_reported_once_for_each_kind() {
    let reports = Arc::new(FakeReports::default());
    // Reporting is off the first time.
    reports.sends.lock().unwrap().push_back(false);
    let publishes = PublishReports::new(reports.clone());
    for _ in 0..3 {
        publishes.without_link(
            ArtifactPublishFailure::NoLink,
            "claude",
            PublishToolOutcome::NoLink,
        );
    }
    publishes.without_link(
        ArtifactPublishFailure::TimedOut,
        "claude",
        PublishToolOutcome::NotSeen,
    );
    let sent = reports.messages.lock().unwrap();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], sent[1]);
    let (message, tags, fingerprint) = &sent[1];
    assert_eq!(message, "Artifact publish ended with no link");
    assert_eq!(
        serde_json::to_string(tags).unwrap(),
        r#"{"publish_failure":"no-link","agent":"claude","publish_tool":"no_link"}"#
    );
    assert_eq!(
        fingerprint,
        &["artifact-publish-no-link", "no-link", "claude", "no_link"]
    );
}

#[test]
fn the_publish_button_is_found_in_whichever_window_shows_it() {
    let key = |version: u32| {
        publish_button_key("project-1", "task-1", "art000000001", Number::from(version))
    };
    let shown = PublishButtonsShown::default();
    shown.sync(1, vec![]);
    shown.sync(7, vec![key(2)]);
    assert_eq!(shown.windows_showing(&key(2)), [7]);
    assert_eq!(shown.windows_showing(&key(3)), [0; 0]);
    shown.sync(7, vec![key(3)]);
    assert_eq!(shown.windows_showing(&key(2)), [0; 0]);
    shown.sync(9, vec![key(3)]);
    shown.sync(7, vec![]);
    assert_eq!(shown.windows_showing(&key(3)), [9]);
}

/// A Publish in the app, with a task whose artifact has one version.
struct App {
    host: AppPublishHost,
    task_id: String,
    artifact_id: String,
    store: LocalArtifactStore,
    databases: Arc<FakeDatabases>,
    terminals: Arc<FakeTerminals>,
    windows: Arc<FakeWindows>,
    reports: Arc<FakeReports>,
    briefs: Arc<DesignAgentBriefs>,
    buttons: Arc<PublishButtonsShown>,
    announced: Arc<Mutex<Vec<(String, String)>>>,
    changed: kangentic_artifacts::listeners::Listeners<LocalArtifactsChangedEvent>,
}

impl App {
    async fn new() -> Self {
        let databases = FakeDatabases::new();
        let task_id = databases.add_task("Redesign the checkout");
        let store =
            LocalArtifactStore::new(Arc::new(MemoryFs::default()), Arc::default(), machine());
        let page = SaveVersionInput {
            task_id: task_id.clone(),
            name: Some("Pricing page".to_owned()),
            files: vec![ArtifactFileInput::bytes("index.html", "x")],
            ..SaveVersionInput::default()
        };
        let artifact_id = store.save_version(&page).await.unwrap().artifact.id;
        let sessions = FakeSessions::default();
        sessions.add(AGENT, "design-task", "claude", |session| {
            session.account_id = Some("account-1".to_owned());
        });
        let terminals = Arc::new(FakeTerminals::default());
        let windows = Arc::new(FakeWindows {
            on_screen: vec![7],
            ..FakeWindows::default()
        });
        let reports = Arc::new(FakeReports::default());
        let briefs = Arc::new(DesignAgentBriefs::default());
        let buttons = Arc::new(PublishButtonsShown::default());
        let announced = Arc::new(Mutex::new(Vec::new()));
        let artifacts = local_artifacts(reports.clone());
        let heard = announced.clone();
        let changed = artifacts.changed().clone();
        let host = AppPublishHost::new(AppPublishParts {
            sessions: Arc::new(sessions),
            databases: databases.clone(),
            terminals: terminals.clone(),
            windows: windows.clone(),
            buttons: buttons.clone(),
            briefs: briefs.clone(),
            artifacts,
            announce: Box::new(move |project_id, task_id| {
                let change = (project_id.to_owned(), task_id.to_owned());
                heard.lock().unwrap().push(change);
            }),
            machine: machine(),
            reports: reports.clone(),
            messages: reports.clone(),
        });
        Self {
            host,
            task_id,
            artifact_id,
            store,
            databases,
            terminals,
            windows,
            reports,
            briefs,
            buttons,
            announced,
            changed,
        }
    }

    fn bound(&self, artifact_id: &str) -> BoundPublish {
        BoundPublish {
            project_id: "project-1".to_owned(),
            task_id: self.task_id.clone(),
            artifact_id: artifact_id.to_owned(),
            version: Number::from(1),
            store: self.store.clone(),
            url: "https://claude.ai/artifact/AbC123".to_owned(),
            form: LocalArtifactPublishedForm::Canvas,
            files: vec!["project/canvas.json".to_owned()],
            account_id: Some("account-1".to_owned()),
        }
    }
}

#[tokio::test]
async fn a_published_link_is_kept_with_the_artifact_and_on_the_board() {
    let app = App::new().await;
    let gone = app.host.bind(app.bound("zzzzzzzzzzzz")).await.unwrap_err();
    assert_eq!(gone.to_string(), "That artifact is gone.");
    assert_eq!(app.announced.lock().unwrap().len(), 0);

    let events = Arc::new(Mutex::new(Vec::new()));
    let heard = events.clone();
    let _listening = app
        .changed
        .listen(move |event: &LocalArtifactsChangedEvent| {
            heard.lock().unwrap().push(event.clone())
        });
    app.host.bind(app.bound(&app.artifact_id)).await.unwrap();
    let artifact = app
        .store
        .get(&app.task_id, &app.artifact_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(artifact.published.unwrap()).unwrap(),
        json!({
            "url": "https://claude.ai/artifact/AbC123", "version": 1, "form": "canvas",
            "files": ["project/canvas.json"], "accountId": "account-1",
            "publishedAt": "2026-01-02T03:04:05.678Z",
        })
    );
    let task = app.databases.connection(|connection| {
        let tasks = TaskRepository::new(connection, &kangentic_database::SystemStamps);
        tasks.get_by_id(&app.task_id).unwrap().unwrap()
    });
    let summary = task.local_artifacts.unwrap().remove(0);
    assert_eq!(
        summary.published.unwrap().url,
        "https://claude.ai/artifact/AbC123"
    );
    let announced = [("project-1".to_owned(), app.task_id.clone())];
    assert_eq!(*app.announced.lock().unwrap(), announced);
    assert_eq!(
        serde_json::to_value(&*events.lock().unwrap()).unwrap(),
        json!([{
            "projectId": "project-1", "taskId": app.task_id, "artifactId": app.artifact_id, "version": null,
        }])
    );
}

#[tokio::test]
async fn the_app_says_what_a_publish_asks_it() {
    let app = App::new().await;
    assert_eq!(app.host.account_of(AGENT).as_deref(), Some("account-1"));
    let title = app.host.task_title_of("project-1", &app.task_id).unwrap();
    assert_eq!(title.as_deref(), Some("Redesign the checkout"));
    assert_eq!(app.host.task_title_of("project-1", "gone").unwrap(), None);

    app.briefs.brief_in_first_message(AGENT);
    let whole = app.host.brief_for(AGENT);
    app.host.briefed(AGENT);
    assert_ne!(app.host.brief_for(AGENT), whole);

    // Window 9 is minimized.
    let version = Number::from(1);
    let shows = || {
        app.host
            .button_shown("project-1", "task-1", "art000000001", version)
    };
    let key = publish_button_key("project-1", "task-1", "art000000001", version);
    app.buttons.sync(9, vec![key.clone()]);
    assert!(!shows());
    app.buttons.sync(7, vec![key]);
    assert!(shows());

    let failure = PasteFailure::Submit {
        message: "The agent never took it.".to_owned(),
        cause: plain_error("stuck"),
    };
    app.terminals.ends.lock().unwrap().push_back(PasteEnd {
        is_entered: true,
        failure: Some(failure),
    });
    let refused = app
        .host
        .submit(AGENT, "Publish it".to_owned())
        .await
        .unwrap_err();
    assert!(
        matches!(refused, PartError::Refused(message) if message == "The agent never took it.")
    );
    let pasted = Pasted {
        session_id: AGENT.to_owned(),
        text: "Publish it".to_owned(),
        source: "artifact-publish",
        is_from_person: false,
    };
    assert_eq!(*app.terminals.pastes.lock().unwrap(), [pasted]);

    app.host.report(&plain_error("disk full"), "bind");
    assert_eq!(*app.reports.errors.lock().unwrap(), ["bind"]);
    let (failure, tool) = (ArtifactPublishFailure::NoLink, PublishToolOutcome::NotSeen);
    app.host.report_no_link(AGENT, failure, tool);
    app.host.report_no_link("gone", failure, tool);
    let messages = app.reports.messages.lock().unwrap();
    let agents = messages.iter().map(|(_, tags, _)| tags["agent"].as_str());
    assert_eq!(agents.collect::<Vec<_>>(), ["claude", "unknown"]);
    assert_eq!(app.windows.told.lock().unwrap().len(), 0);
}
