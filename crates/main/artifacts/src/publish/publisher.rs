//! The Publishes that are under way, one for each session of a Design agent.
//!
//! The request holds the task's line of deliveries only while it is pasted, because a publish can take minutes. A
//! Publish is on the list before the paste, so a link that comes first is still its own. It ends on:
//!
//! - as many results of the publish tool naming one link as the adapter says a whole page takes;
//! - the end of a turn short of that, after a grace for a late read. Only a turn that began after the paste
//!   counts. A page left half filled is kept, and the next Publish fills it;
//! - the end of its session, or no answer in [`PUBLISH_DEADLINE`].

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use kangentic_shared_content::artifacts::platforms::{ArtifactDetection, artifact_platform_of};
use kangentic_shared_types::{
    ArtifactPublishEndedEvent, ArtifactPublishEndedEventOutcome, ArtifactPublishFailure,
    ArtifactPublishing, LocalArtifact, LocalArtifactPublishedForm, Number,
};
use tokio::task::AbortHandle;
use tokio::time::sleep;

use super::build::{PublishBuild, UnfinishedPage};
use super::report::PublishToolOutcome;
use crate::delivery::delivery_order::DeliveryOrder;
use crate::delivery::messages::build_publish_message;
use crate::error::{Result, refused};
use crate::lock;
use crate::store::LocalArtifactStore;
use kangentic_app_access::PartError;

/// With no link and no turn end by then, the agent is stuck, or it answered where nobody reads.
pub const PUBLISH_DEADLINE: Duration = Duration::from_mins(10);
/// The tool's hook is normally read before the end of the turn. This covers a late read.
pub const PUBLISH_LINK_GRACE: Duration = Duration::from_secs(5);

pub const NO_PUBLISHING_AGENT: &str =
    "Publishing needs a Design agent that can publish. Choose one in Settings > Artifacts.";
pub const ALREADY_PUBLISHING: &str = "This artifact is already publishing.";
pub const AGENT_BUSY_PUBLISHING: &str =
    "The Design agent is publishing another artifact. Try again once it is done.";

/// Writes the files for the Design agent to upload.
pub type WritePublish = Box<
    dyn FnOnce(LocalArtifact, Option<UnfinishedPage>) -> BoxFuture<'static, Result<PublishBuild>>
        + Send,
>;

pub struct PublishRequest {
    pub project_id: String,
    pub task_id: String,
    pub artifact_id: String,
    pub version: Number,
    pub store: LocalArtifactStore,
    /// `None` when no Design agent is set, or the one that is cannot publish.
    pub build: Option<WritePublish>,
    /// The session of the Design agent, started when there is none. `None` when no Design agent is set.
    pub design_agent_session: BoxFuture<'static, Result<Option<String>>>,
}

/// A link to keep, and the Publish that made it.
#[derive(Clone)]
pub struct BoundPublish {
    pub project_id: String,
    pub task_id: String,
    pub artifact_id: String,
    pub version: Number,
    pub store: LocalArtifactStore,
    pub url: String,
    pub form: LocalArtifactPublishedForm,
    pub files: Vec<String>,
    pub account_id: Option<String>,
}

/// What a Publish needs from the app: `ArtifactPublisherDeps`.
#[async_trait]
pub trait PublishHost: Send + Sync {
    /// `Date.now()`
    fn now_ms(&self) -> i64;
    /// Pastes the request into the session. A refusal is in words for the view.
    async fn submit(&self, session_id: &str, message: String) -> Result<()>;
    /// What the message says of the agent's job.
    fn brief_for(&self, session_id: &str) -> &'static str;
    /// The agent has been told of its job.
    fn briefed(&self, session_id: &str);
    /// The account the session runs on, by its id.
    fn account_of(&self, session_id: &str) -> Option<String>;
    /// `None` when the task is gone.
    ///
    /// # Errors
    /// When the project's database cannot be read.
    fn task_title_of(&self, project_id: &str, task_id: &str) -> Result<Option<String>>;
    /// Whether the Publish button of the version is on a screen, so that the end needs no toast.
    fn button_shown(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
        version: Number,
    ) -> bool;
    /// Writes the link to the artifact's record and says so.
    async fn bind(&self, publish: BoundPublish) -> Result<()>;
    fn ended(&self, event: ArtifactPublishEndedEvent);
    fn report(&self, error: &PartError, stage: &str);
    /// A Publish that waited for the publish tool ended with no link.
    fn report_no_link(
        &self,
        session_id: &str,
        failure: ArtifactPublishFailure,
        publish_tool: PublishToolOutcome,
    );
}

/// A project, a task and an artifact.
type ArtifactKey = (String, String, String);

#[derive(Clone)]
struct PendingPublish {
    /// No other Publish has it.
    id: u64,
    session_id: String,
    key: ArtifactKey,
    artifact_name: String,
    version: Number,
    store: LocalArtifactStore,
    /// What was written for the agent.
    build: Option<PublishBuild>,
    /// When the agent was asked to upload it.
    submitted_at: Option<i64>,
    /// How many results named each link so far.
    results: IndexMap<String, u32>,
    is_confirmed: bool,
    /// A turn that began after the paste ended before the paste was confirmed.
    turn_ended_early: bool,
    publish_tool: PublishToolOutcome,
    grace_timer: Option<AbortHandle>,
    deadline_timer: Option<AbortHandle>,
}

#[derive(Default)]
struct State {
    last_id: u64,
    /// By session.
    pending: IndexMap<String, PendingPublish>,
    /// The links each session made for a Publish, kept while it lives, so that a message which quotes one adds
    /// no link to the task.
    bound: HashMap<String, HashSet<String>>,
    /// The sessions whose Publish timed out while the agent still worked on it, until that turn ends. Its link
    /// can still come, and a new Publish would take it for another artifact.
    finishing_timed_out: HashSet<String>,
    /// The page that the last Publish of each artifact left unfinished.
    unfinished: HashMap<ArtifactKey, UnfinishedPage>,
}

impl State {
    fn is_publishing(&self, key: &ArtifactKey) -> bool {
        self.pending.values().any(|record| record.key == *key)
    }

    fn held(&mut self, session_id: &str, id: u64) -> Option<&mut PendingPublish> {
        self.pending
            .get_mut(session_id)
            .filter(|record| record.id == id)
    }

    /// Takes a Publish off the list, and stops its timers. `None` when it had ended.
    fn settle(&mut self, session_id: &str, id: u64) -> Option<PendingPublish> {
        self.held(session_id, id)?;
        let record = self.pending.shift_remove(session_id)?;
        for timer in [&record.grace_timer, &record.deadline_timer]
            .into_iter()
            .flatten()
        {
            timer.abort();
        }
        Some(record)
    }
}

/// `isPublishedPageLink(url)`: a link to a platform the app knows, and never one of a tracker.
#[must_use]
pub fn is_published_page_link(url: &str) -> bool {
    let is_web = ["http://", "https://"].iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    });
    is_web
        && artifact_platform_of(url)
            .is_some_and(|platform| platform.detection != ArtifactDetection::Manual)
}

/// Notes a Publish whose end nobody was told of.
fn untold(error: &PartError) {
    tracing::error!(%error, "the end of a publish was not announced");
}

pub struct ArtifactPublisher {
    host: Arc<dyn PublishHost>,
    order: DeliveryOrder,
    state: Mutex<State>,
}

impl ArtifactPublisher {
    /// `order` is the one of the app.
    #[must_use]
    pub fn new(host: Arc<dyn PublishHost>, order: DeliveryOrder) -> Arc<Self> {
        Arc::new(Self {
            host,
            order,
            state: Mutex::default(),
        })
    }

    /// How a Publish ended, for the view.
    ///
    /// Fails when the task's title cannot be read. The original throws there, so the view never hears of the end and
    /// waits for good. Kept as it is.
    fn event_of(
        &self,
        record: &PendingPublish,
        end: Result<String, ArtifactPublishFailure>,
    ) -> Result<ArtifactPublishEndedEvent> {
        let (project_id, task_id, artifact_id) = record.key.clone();
        let (outcome, url, failure) = match end {
            Ok(url) => (ArtifactPublishEndedEventOutcome::Published, Some(url), None),
            Err(failure) => (
                ArtifactPublishEndedEventOutcome::Failed,
                None,
                Some(failure),
            ),
        };
        Ok(ArtifactPublishEndedEvent {
            task_title: self.host.task_title_of(&project_id, &task_id)?,
            button_shown: self.host.button_shown(
                &project_id,
                &task_id,
                &artifact_id,
                record.version,
            ),
            project_id,
            task_id,
            artifact_id,
            version: record.version,
            artifact_name: record.artifact_name.clone(),
            outcome,
            url,
            failure,
        })
    }

    fn fail(&self, session_id: &str, id: u64, failure: ArtifactPublishFailure) -> Result<()> {
        let record = {
            let mut state = lock(&self.state);
            let Some(record) = state.settle(session_id, id) else {
                return Ok(());
            };
            if failure == ArtifactPublishFailure::TimedOut {
                state.finishing_timed_out.insert(session_id.to_owned());
            }
            if let (Some((url, _)), Some(build)) = (record.results.first(), &record.build)
                && build.previous_url.as_ref() != Some(url)
            {
                let page = UnfinishedPage {
                    url: url.clone(),
                    form: build.form,
                    files: build.files.clone(),
                };
                state.unfinished.insert(record.key.clone(), page);
            }
            record
        };
        if matches!(
            failure,
            ArtifactPublishFailure::NoLink | ArtifactPublishFailure::TimedOut
        ) {
            self.host
                .report_no_link(session_id, failure, record.publish_tool);
        }
        self.host.ended(self.event_of(&record, Err(failure))?);
        Ok(())
    }

    fn fail_after(
        self: &Arc<Self>,
        record: &PendingPublish,
        wait: Duration,
        failure: ArtifactPublishFailure,
    ) -> AbortHandle {
        let publisher = Arc::clone(self);
        let (session_id, id) = (record.session_id.clone(), record.id);
        let timer = tokio::spawn(async move {
            sleep(wait).await;
            if let Err(error) = publisher.fail(&session_id, id, failure) {
                untold(&error);
            }
        });
        timer.abort_handle()
    }

    fn await_link(self: &Arc<Self>, record: &mut PendingPublish) {
        if record.grace_timer.is_none() {
            let timer = self.fail_after(record, PUBLISH_LINK_GRACE, ArtifactPublishFailure::NoLink);
            record.grace_timer = Some(timer);
        }
    }

    /// `publish(request)`: ends once the request is in the agent's terminal. How it came out follows as an event.
    ///
    /// # Errors
    /// When it cannot be published now, the files cannot be written, or the request does not go in.
    pub async fn publish(self: &Arc<Self>, request: PublishRequest) -> Result<()> {
        let PublishRequest {
            project_id,
            task_id,
            artifact_id,
            version,
            store,
            build,
            design_agent_session,
        } = request;
        let key = (project_id, task_id, artifact_id);
        let Some(write) = build else {
            return refused(NO_PUBLISHING_AGENT);
        };
        if lock(&self.state).is_publishing(&key) {
            return refused(ALREADY_PUBLISHING);
        }
        let Some(artifact) = store.get(&key.1, &key.2).await? else {
            return refused("That artifact is gone.");
        };
        if !artifact
            .versions
            .iter()
            .any(|entry| entry.number == version)
        {
            return refused("That version is gone.");
        }
        let session_id = design_agent_session.await?.filter(|id| !id.is_empty());
        let Some(session_id) = session_id else {
            return refused(NO_PUBLISHING_AGENT);
        };
        let (id, unfinished) = {
            let mut state = lock(&self.state);
            if state.pending.contains_key(&session_id)
                || state.finishing_timed_out.contains(&session_id)
            {
                return refused(AGENT_BUSY_PUBLISHING);
            }
            // The waits above let another press of Publish in.
            if state.is_publishing(&key) {
                return refused(ALREADY_PUBLISHING);
            }
            state.last_id += 1;
            let id = state.last_id;
            let record = PendingPublish {
                id,
                session_id: session_id.clone(),
                key: key.clone(),
                artifact_name: artifact.name.clone(),
                version,
                store,
                build: None,
                submitted_at: None,
                results: IndexMap::new(),
                is_confirmed: false,
                turn_ended_early: false,
                publish_tool: PublishToolOutcome::NotSeen,
                grace_timer: None,
                deadline_timer: None,
            };
            state.pending.insert(session_id.clone(), record);
            (id, state.unfinished.get(&key).cloned())
        };
        match self.ask(&session_id, id, artifact, unfinished, write).await {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(error) => {
                lock(&self.state).settle(&session_id, id);
                return Err(error);
            }
        }
        self.host.briefed(&session_id);
        // Its link may have come before the paste was confirmed.
        if let Some(record) = lock(&self.state).held(&session_id, id) {
            record.is_confirmed = true;
            let timer = self.fail_after(record, PUBLISH_DEADLINE, ArtifactPublishFailure::TimedOut);
            record.deadline_timer = Some(timer);
            if record.turn_ended_early {
                self.await_link(record);
            }
        }
        Ok(())
    }

    /// Writes the files, and pastes the request in the task's line of deliveries. False when the agent exited
    /// before that, which its end has said already.
    async fn ask(
        &self,
        session_id: &str,
        id: u64,
        artifact: LocalArtifact,
        unfinished: Option<UnfinishedPage>,
        write: WritePublish,
    ) -> Result<bool> {
        let build = write(artifact.clone(), unfinished).await?;
        let lines = build.calls.lines.clone();
        let (project_id, task_id, version) = {
            let mut state = lock(&self.state);
            let Some(record) = state.held(session_id, id) else {
                return Ok(false);
            };
            record.build = Some(build);
            (record.key.0.clone(), record.key.1.clone(), record.version)
        };
        let _turn = self.order.take_turn(&project_id, &task_id).await;
        // Only now: a note that was sent while the files were written has a turn of its own, whose end is not
        // the end of this one.
        let now = self.host.now_ms();
        match lock(&self.state).held(session_id, id) {
            Some(record) => record.submitted_at = Some(now),
            None => return Ok(false),
        }
        let brief = self.host.brief_for(session_id);
        let message = build_publish_message(&artifact, version, &lines, Some(brief));
        self.host.submit(session_id, message).await?;
        Ok(true)
    }

    /// `publishing(projectId, taskId)`: what is being published, for a view that opens in the middle of it.
    #[must_use]
    pub fn publishing(&self, project_id: &str, task_id: &str) -> Vec<ArtifactPublishing> {
        let state = lock(&self.state);
        let records = state.pending.values();
        records
            .filter(|record| record.key.0 == project_id && record.key.1 == task_id)
            .map(|record| ArtifactPublishing {
                artifact_id: record.key.2.clone(),
                version: record.version,
            })
            .collect()
    }

    /// `isPublishLink(sessionId, url)`: a link that the session made for a Publish is the artifact's, and no new
    /// link of the task.
    #[must_use]
    pub fn is_publish_link(&self, session_id: &str, url: &str) -> bool {
        let state = lock(&self.state);
        // A link to a tracker that the agent names meanwhile stays the task's.
        (state.pending.contains_key(session_id) && is_published_page_link(url))
            || state
                .bound
                .get(session_id)
                .is_some_and(|links| links.contains(url))
    }

    /// `onLinks(sessionId, urls)`: a result of the session's publish tool named these links.
    pub fn on_links(self: &Arc<Self>, session_id: &str, urls: &[String]) {
        let (record, url) = {
            let mut state = lock(&self.state);
            let Some(record) = state.pending.get_mut(session_id) else {
                return;
            };
            // A link from before the request is of something else that the agent published.
            let (Some(build), Some(_)) = (&record.build, record.submitted_at) else {
                return;
            };
            let mut links = urls.iter().filter(|url| is_published_page_link(url));
            let Some(first) = links.next() else {
                if !urls.is_empty() {
                    record.publish_tool = PublishToolOutcome::UnrecognisedLink;
                }
                return;
            };
            let previous = build.previous_url.as_ref();
            let updates =
                previous.filter(|previous| *previous == first || links.any(|url| url == *previous));
            let needed = if updates.is_some() {
                build.calls.results_to_update
            } else {
                build.calls.results_to_create
            };
            let url = updates.unwrap_or(first).clone();
            let results = record.results.entry(url.clone()).or_default();
            *results += 1;
            if *results < needed {
                record.publish_tool = PublishToolOutcome::Unfinished;
                return;
            }
            let id = record.id;
            let Some(record) = state.settle(session_id, id) else {
                return;
            };
            state.unfinished.remove(&record.key);
            let links = state.bound.entry(session_id.to_owned()).or_default();
            links.insert(url.clone());
            (record, url)
        };
        let Some(PublishBuild { form, files, .. }) = record.build.clone() else {
            return;
        };
        let (project_id, task_id, artifact_id) = record.key.clone();
        let bound = BoundPublish {
            project_id,
            task_id,
            artifact_id,
            version: record.version,
            store: record.store.clone(),
            url: url.clone(),
            form,
            files,
            account_id: self.host.account_of(session_id),
        };
        // The original reads the title for the link too, and keeps no link when it cannot.
        if let Err(error) = self.host.task_title_of(&bound.project_id, &bound.task_id) {
            untold(&error);
            return;
        }
        let publisher = Arc::clone(self);
        tokio::spawn(async move {
            let end = match publisher.host.bind(bound).await {
                Ok(()) => Ok(url),
                Err(error) => {
                    publisher.host.report(&error, "bind");
                    Err(ArtifactPublishFailure::NotSaved)
                }
            };
            match publisher.event_of(&record, end) {
                Ok(event) => publisher.host.ended(event),
                Err(error) => untold(&error),
            }
        });
    }

    /// `onPublishWithoutLink(sessionId)`: the publish tool ran a publish, and its result has no link.
    pub fn on_publish_without_link(&self, session_id: &str) {
        if let Some(record) = lock(&self.state).pending.get_mut(session_id) {
            record.publish_tool = PublishToolOutcome::NoLink;
        }
    }

    /// `onTurnEnded(sessionId, turnStartedAt)`
    pub fn on_turn_ended(self: &Arc<Self>, session_id: &str, turn_started_at: Option<i64>) {
        let mut state = lock(&self.state);
        state.finishing_timed_out.remove(session_id);
        let Some(record) = state.pending.get_mut(session_id) else {
            return;
        };
        // The agent has not read the request in a turn that began before it.
        let read_it = record
            .submitted_at
            .is_some_and(|submitted| turn_started_at.is_none_or(|started| started >= submitted));
        if !read_it {
            return;
        }
        if record.is_confirmed {
            self.await_link(record);
        } else {
            record.turn_ended_early = true;
        }
    }

    /// `onSessionGone(sessionId, agentDied)`. An agent that ended with nobody asking it to is a failure to report.
    pub fn on_session_gone(&self, session_id: &str, agent_died: bool) {
        let pending = {
            let state = lock(&self.state);
            let record = state.pending.get(session_id);
            record.map(|record| (record.id, record.publish_tool))
        };
        if let Some((id, publish_tool)) = pending {
            let failure = ArtifactPublishFailure::AgentExited;
            if agent_died {
                self.host.report_no_link(session_id, failure, publish_tool);
            }
            if let Err(error) = self.fail(session_id, id, failure) {
                // The original's error leaves here too, before it forgets the session.
                untold(&error);
                return;
            }
        }
        let mut state = lock(&self.state);
        state.bound.remove(session_id);
        state.finishing_timed_out.remove(session_id);
    }
}
