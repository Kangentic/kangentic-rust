//! An app around the retrieval service. It has no process, no disk and no clock of its own.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::prompt::answer_session::AnswerSession;
use kangentic_agent_common::clock::Clock;
use kangentic_analytics::analytics::caught::Caught as ReportedError;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_config::outside::Later;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_protocol::events::event::BoardChange;
use kangentic_retrieval_index::answer::answer_run::{
    AnswerAgent, AnswerRequest, AnswerRuns, AnswerSessionInput,
};
use kangentic_retrieval_index::app::{Caught, KnownProjects, SearchSettings};
use kangentic_retrieval_index::remote_targets::RemoteExecutionAgents;
use kangentic_retrieval_index::retrieval_service::{
    BackgroundCall, BoardListener, BoardNews, BranchReading, CodeStatus, CodeStatusInput,
    EmbedEngine, EmbedEngineState, EmbeddingModels, IndexedSession, IndexedSessions,
    OnDownloadProgress, RetrievalService, RetrievalServiceParts, SessionListener, SessionNews,
    SummaryScheduler, SummarySchedulerStatus, SummaryWork,
};
use kangentic_retrieval_index::search::retrieval_queries::RetrievalQueries;
use kangentic_retrieval_index::types::Embedder;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls};
use kangentic_retrieval_index::worker::graph_facade::GraphService;
use kangentic_retrieval_index::worker::retrieval_client::{
    RetrievalEvent, RetrievalEvents, RetrievalListener,
};
use kangentic_shared_content::retrieval::embedding_models::EmbeddingModelDef;
use kangentic_shared_types::{
    AgentCallUsage, AgentCapabilities, AnswerCapabilities, AppConfig, KnowledgeGraphCodeStatus,
    KnowledgeGraphSummaryCountsState, Number, Project, ResolvedExecutionTarget, SessionStatus,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::folders::Folders;

/// 15 January 2026, 12:00 UTC.
const START_MS: i64 = 1_768_478_400_000;

/// Follows the paused clock of the test.
struct TestClock(Instant);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        START_MS + i64::try_from(self.0.elapsed().as_millis()).unwrap()
    }
}

/// Lets time pass. The paused clock goes on only once every task waits, those on other threads too.
pub async fn pass(time: Duration) {
    tokio::time::sleep(time).await;
}

/// Ends when nothing is left to do now.
pub async fn settle() {
    pass(Duration::from_millis(1)).await;
}

pub fn caught(message: &str) -> Caught {
    Box::new(CaughtError {
        name: Some("Error".to_owned()),
        message: message.to_owned(),
        ..CaughtError::default()
    })
}

pub type Answer = Result<Value, CallError>;

/// What else happens at a certain moment, as another thread of the app could do it.
pub type Hook = Box<dyn FnOnce() + Send>;

/// Plays the search worker.
#[derive(Default)]
pub struct Worker {
    answers: Mutex<HashMap<&'static str, Answer>>,
    held: Mutex<HashMap<&'static str, oneshot::Receiver<Answer>>>,
    calls: Mutex<Vec<(&'static str, Value, CallTimeout)>>,
    pub notes: Mutex<Vec<(&'static str, Value)>>,
    /// What the index holds, for each project that has a conversation.
    index: Mutex<HashMap<String, Value>>,
    /// Runs just before the next call of the method reaches the worker.
    before: Mutex<HashMap<&'static str, Hook>>,
    pub unavailable: Mutex<Option<String>>,
    listeners: Mutex<Vec<RetrievalListener>>,
}

impl Worker {
    pub fn answers(&self, method: &'static str, answer: Answer) {
        self.answers.lock().unwrap().insert(method, answer);
    }

    /// The next call of the method is answered when the test says so.
    pub fn hold(&self, method: &'static str) -> oneshot::Sender<Answer> {
        let (answer, held) = oneshot::channel();
        self.held.lock().unwrap().insert(method, held);
        answer
    }

    pub fn before(&self, method: &'static str, hook: impl FnOnce() + Send + 'static) {
        self.before.lock().unwrap().insert(method, Box::new(hook));
    }

    /// The jobs the worker was told to cancel.
    pub fn cancelled(&self) -> Vec<Value> {
        let notes = self.notes.lock().unwrap();
        let cancels = notes.iter().filter(|(method, _)| *method == "job.cancel");
        cancels.map(|(_, params)| params["jobId"].clone()).collect()
    }

    pub fn indexes(&self, project_id: &str, held: &Held) {
        let read = held.read(project_id);
        self.index
            .lock()
            .unwrap()
            .insert(project_id.to_owned(), read);
    }

    pub fn tells(&self, event: &RetrievalEvent) {
        let listeners = self.listeners.lock().unwrap().clone();
        for listener in listeners {
            listener(event);
        }
    }

    pub fn methods(&self) -> Vec<&'static str> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|call| call.0)
            .collect()
    }

    /// What was asked with this method. The work of the background may take as long as it takes.
    pub fn asked(&self, method: &str) -> Vec<Value> {
        let calls = self.calls.lock().unwrap();
        let interactive = [
            "status.indexAll",
            "index.rebuildPlan",
            "summary.forTask",
            "search.commandTerminalConversations",
            "graph.requestRegionNames",
        ];
        calls
            .iter()
            .filter(|call| call.0 == method)
            .map(|(_, params, timeout)| {
                let expected = if interactive.contains(&method) {
                    CallTimeout::Interactive
                } else {
                    CallTimeout::Never
                };
                assert_eq!(*timeout, expected, "{method}");
                params.clone()
            })
            .collect()
    }

    pub fn forget(&self) {
        self.calls.lock().unwrap().clear();
    }

    fn usual_answer(&self, method: &str, params: &Value) -> Value {
        match method {
            "status.indexAll" => {
                let index = self.index.lock().unwrap();
                let asked = params["projectIds"].as_array().unwrap();
                let projects: Vec<&Value> = asked
                    .iter()
                    .filter_map(|id| index.get(id.as_str().unwrap()))
                    .collect();
                json!({ "hasVec": true, "vecError": null, "projects": projects })
            }
            "index.rebuild" => json!({ "summariesToRewrite": 0, "reset": params["projectIds"] }),
            "index.rebuildPlan" => json!({ "summariesToRewrite": 4 }),
            "search.commandTerminalConversations" => json!([]),
            "summary.fingerprint" | "summary.forTask" | "graph.requestRegionNames" => Value::Null,
            _ => json!({}),
        }
    }
}

impl RetrievalCalls for Worker {
    fn send(&self, method: &'static str, params: Value, timeout: CallTimeout) -> Later<Answer> {
        let before = self.before.lock().unwrap().remove(method);
        if let Some(before) = before {
            before();
        }
        let set = self.answers.lock().unwrap().get(method).cloned();
        let answer = set.unwrap_or_else(|| Ok(self.usual_answer(method, &params)));
        self.calls.lock().unwrap().push((method, params, timeout));
        let held = self.held.lock().unwrap().remove(method);
        Box::pin(async move {
            match held {
                Some(held) => held.await.unwrap(),
                None => answer,
            }
        })
    }

    fn notify_running(&self, method: &'static str, params: Value) {
        self.notes.lock().unwrap().push((method, params));
    }

    fn unavailable_reason(&self) -> Option<String> {
        self.unavailable.lock().unwrap().clone()
    }
}

impl RetrievalEvents for Worker {
    fn listen(&self, listener: RetrievalListener) {
        self.listeners.lock().unwrap().push(listener);
    }
}

/// What the index holds of a project.
#[derive(Clone, Copy)]
pub struct Held {
    pub conversations: u32,
    pub chunks: u32,
    /// Conversation passages that wait for a vector.
    pub waiting: u32,
    pub written: u32,
    pub finished: u32,
    /// Files, passages, and those that wait.
    pub code: Option<(u32, u32, u32)>,
}

/// Five conversations, and all of their passages have a vector.
pub const CAUGHT_UP: Held = Held {
    conversations: 5,
    chunks: 50,
    waiting: 0,
    written: 0,
    finished: 0,
    code: None,
};

impl Held {
    fn read(&self, project_id: &str) -> Value {
        let mut corpora = vec![json!({
            "corpus": "conversation", "documents": self.conversations, "chunks": self.chunks,
            "embeddedChunks": self.chunks - self.waiting, "embeds": true,
        })];
        if let Some((files, chunks, waiting)) = self.code {
            corpora.push(json!({
                "corpus": "code", "documents": files, "chunks": chunks, "embeddedChunks": chunks - waiting,
                "embeds": true,
            }));
        }
        json!({
            "projectId": project_id,
            "corpora": corpora,
            "summaries": { "written": self.written, "finishedTasks": self.finished, "awaitingRewrite": 0,
                           "writtenWith": [], "skipped": 0, "state": "idle", "retryInMs": null, "choice": null },
        })
    }
}

/// The settings and the projects.
pub struct Desk {
    pub knowledge_graph: Mutex<Value>,
    pub projects: Mutex<Vec<&'static str>>,
    pub open: Mutex<Option<&'static str>>,
    /// The list cannot be read.
    pub list_fails: AtomicBool,
    /// No single project can be read.
    pub get_fails: AtomicBool,
    /// A read takes long enough for a job on another thread to start.
    pub is_slow: AtomicBool,
    /// Runs while the base branch of a project is read.
    pub on_branch: Mutex<Option<Hook>>,
    /// Runs when the settings have just been read.
    pub on_settings: Mutex<Option<Hook>>,
    /// The folders of the projects whose own settings were read.
    pub settings_read_of: Mutex<Vec<String>>,
}

impl Desk {
    fn read(&self) {
        if self.is_slow.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

pub fn project(id: &str) -> Project {
    let project = json!({
        "id": id, "name": id, "path": format!("/mock/{id}"), "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0, "last_opened": "",
        "created_at": "",
    });
    serde_json::from_value(project).unwrap()
}

impl SearchSettings for Desk {
    fn app(&self) -> AppConfig {
        self.read();
        let knowledge_graph = self.knowledge_graph.lock().unwrap().clone();
        let hook = self.on_settings.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        AppConfig {
            knowledge_graph: Some(serde_json::from_value(knowledge_graph).unwrap()),
            ..AppConfig::default()
        }
    }

    fn of_project(&self, project_path: &str) -> AppConfig {
        self.settings_read_of
            .lock()
            .unwrap()
            .push(project_path.to_owned());
        self.app()
    }
}

impl KnownProjects for Desk {
    fn list(&self) -> Result<Vec<Project>, Caught> {
        self.read();
        if self.list_fails.load(Ordering::Relaxed) {
            return Err(caught("the registry could not be read"));
        }
        Ok(self
            .projects
            .lock()
            .unwrap()
            .iter()
            .map(|id| project(id))
            .collect())
    }

    fn get(&self, project_id: &str) -> Result<Option<Project>, Caught> {
        if self.get_fails.load(Ordering::Relaxed) {
            return Err(caught("the registry could not be read"));
        }
        let projects = self.projects.lock().unwrap();
        Ok(projects
            .iter()
            .find(|id| **id == project_id)
            .map(|id| project(id)))
    }

    fn open_project_id(&self) -> Option<String> {
        self.open.lock().unwrap().map(str::to_owned)
    }
}

/// The sessions and the boards.
#[derive(Default)]
pub struct Sessions {
    known: Mutex<HashMap<String, (IndexedSession, String)>>,
    settled: Mutex<HashMap<String, oneshot::Receiver<()>>>,
    listeners: Mutex<Vec<SessionListener>>,
    board_listeners: Mutex<Vec<BoardListener>>,
}

impl Sessions {
    pub fn add(&self, session_id: &str, project_id: &str) {
        self.add_as(session_id, project_id, IndexedSession::default());
    }

    pub fn add_as(&self, session_id: &str, project_id: &str, session: IndexedSession) {
        let entry = (session, project_id.to_owned());
        self.known
            .lock()
            .unwrap()
            .insert(session_id.to_owned(), entry);
    }

    pub fn remove(&self, session_id: &str) {
        self.known.lock().unwrap().remove(session_id);
    }

    /// The session runs on a server, and its last text is here when the test says so.
    pub fn hold_transcript(&self, session_id: &str) -> oneshot::Sender<()> {
        let (settle, settled) = oneshot::channel();
        self.settled
            .lock()
            .unwrap()
            .insert(session_id.to_owned(), settled);
        settle
    }

    pub fn tells(&self, news: SessionNews<'_>) {
        let listeners = self.listeners.lock().unwrap().clone();
        for listener in listeners {
            listener(news);
        }
    }

    pub fn exits(&self, session_id: &str) {
        self.tells(SessionNews::Exited { session_id });
    }

    pub fn suspends(&self, session_id: &str) {
        self.tells(SessionNews::Changed {
            session_id,
            status: SessionStatus::Suspended,
        });
    }

    pub fn board_changes(&self, project_id: &str, change: BoardChange) {
        let event = BoardChanged {
            project_id: project_id.to_owned(),
            change,
            ids: vec!["id".to_owned()],
        };
        let listeners = self.board_listeners.lock().unwrap().clone();
        for listener in listeners {
            listener(&event);
        }
    }
}

impl IndexedSessions for Sessions {
    fn session(&self, session_id: &str) -> Option<IndexedSession> {
        let known = self.known.lock().unwrap();
        known.get(session_id).map(|(session, _)| session.clone())
    }

    fn project_id_of(&self, session_id: &str) -> Option<String> {
        let known = self.known.lock().unwrap();
        known
            .get(session_id)
            .map(|(_, project_id)| project_id.clone())
    }

    fn remote_transcript_settled(&self, session_id: &str) -> Option<Later<()>> {
        let settled = self.settled.lock().unwrap().remove(session_id)?;
        Some(Box::pin(async move {
            let _ = settled.await;
        }))
    }

    fn listen(&self, listener: SessionListener) {
        self.listeners.lock().unwrap().push(listener);
    }
}

impl BoardNews for Sessions {
    fn listen(&self, listener: BoardListener) {
        self.board_listeners.lock().unwrap().push(listener);
    }
}

type OnEmbedded = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
pub struct Engine {
    marked: Mutex<Vec<String>>,
    pub prewarmed: Mutex<usize>,
    pub state: Mutex<EmbedEngineState>,
    pub on_embedded: Mutex<Option<OnEmbedded>>,
}

impl Engine {
    /// The projects that were marked since the last time.
    pub fn marked(&self) -> Vec<String> {
        std::mem::take(&mut self.marked.lock().unwrap())
    }
}

impl EmbedEngine for Engine {
    fn attach(&self) {}

    fn set_on_records_embedded(&self, listener: OnEmbedded) {
        *self.on_embedded.lock().unwrap() = Some(listener);
    }

    fn mark_dirty(&self, project_id: &str) {
        self.marked.lock().unwrap().push(project_id.to_owned());
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        None
    }

    fn reconcile(&self) {}

    fn prewarm(&self) {
        *self.prewarmed.lock().unwrap() += 1;
    }

    fn state(&self) -> EmbedEngineState {
        self.state.lock().unwrap().clone()
    }

    fn dispose(&self) {}
}

pub struct Models {
    pub supported: AtomicBool,
    pub present: AtomicBool,
    /// Runs while somebody looks for the model, after so many others did.
    pub on_look: Mutex<Option<(usize, Hook)>>,
    pub downloads: Mutex<Vec<(&'static str, OnDownloadProgress)>>,
    /// How the next downloads end. Without one, a download is done at once.
    pub ends: Mutex<VecDeque<oneshot::Receiver<Result<(), Caught>>>>,
}

impl Models {
    pub fn hold_download(&self) -> oneshot::Sender<Result<(), Caught>> {
        let (end, ends) = oneshot::channel();
        self.ends.lock().unwrap().push_back(ends);
        end
    }
}

impl EmbeddingModels for Models {
    fn is_supported(&self) -> bool {
        self.supported.load(Ordering::Relaxed)
    }

    fn is_present(&self, _: &EmbeddingModelDef) -> bool {
        let is_present = self.present.load(Ordering::Relaxed);
        let mut on_look = self.on_look.lock().unwrap();
        let hook = match on_look.take() {
            Some((0, hook)) => Some(hook),
            Some((others, hook)) => {
                *on_look = Some((others - 1, hook));
                None
            }
            None => None,
        };
        drop(on_look);
        if let Some(hook) = hook {
            hook();
        }
        is_present
    }

    fn download(
        &self,
        model: &'static EmbeddingModelDef,
        on_progress: OnDownloadProgress,
    ) -> Later<Result<(), Caught>> {
        self.downloads.lock().unwrap().push((model.id, on_progress));
        let end = self.ends.lock().unwrap().pop_front();
        Box::pin(async move {
            match end {
                Some(end) => end.await.unwrap(),
                None => Ok(()),
            }
        })
    }
}

/// Keeps what the Source code line is made of.
#[derive(Default)]
pub struct Code {
    /// The projects whose branch was sized.
    pub sized: Mutex<Vec<String>>,
    pub inputs: Mutex<Vec<CodeStatusInput>>,
}

impl CodeStatus for Code {
    fn branch_size(
        &self,
        project_id: &str,
        project_path: &str,
        base_branch: &str,
    ) -> BranchReading {
        self.sized
            .lock()
            .unwrap()
            .push(format!("{project_id} {project_path} {base_branch}"));
        BranchReading::NoCommit
    }

    fn status(&self, input: &CodeStatusInput) -> Option<KnowledgeGraphCodeStatus> {
        self.inputs.lock().unwrap().push(input.clone());
        let status = json!({ "state": "ready", "files": 0, "passages": 0, "embedded": 0, "minutesLeft": null });
        Some(serde_json::from_value(status).unwrap())
    }
}

/// Keeps what the scheduler of the summaries is told.
#[derive(Default)]
pub struct Scheduler {
    told: Mutex<Vec<String>>,
    pub statuses: Mutex<HashMap<String, SummarySchedulerStatus>>,
    pub skips: Mutex<HashMap<String, usize>>,
    pub per_minute: Mutex<Option<Number>>,
}

impl Scheduler {
    /// What it was told since the last time.
    pub fn told(&self) -> Vec<String> {
        std::mem::take(&mut self.told.lock().unwrap())
    }

    pub fn is(
        &self,
        project_id: &str,
        state: KnowledgeGraphSummaryCountsState,
        retry_at_ms: Option<i64>,
    ) {
        let status = SummarySchedulerStatus { state, retry_at_ms };
        self.statuses
            .lock()
            .unwrap()
            .insert(project_id.to_owned(), status);
    }

    fn tell(&self, what: &str, project_id: &str) {
        self.told
            .lock()
            .unwrap()
            .push(format!("{what} {project_id}"));
    }
}

impl SummaryScheduler for Scheduler {
    fn request(&self, project_id: &str) {
        self.tell("request", project_id);
    }

    fn skipped(&self, project_id: &str) -> usize {
        let skips = self.skips.lock().unwrap();
        skips.get(project_id).copied().unwrap_or(0)
    }

    fn status(&self, project_id: &str) -> SummarySchedulerStatus {
        let statuses = self.statuses.lock().unwrap();
        statuses
            .get(project_id)
            .copied()
            .unwrap_or(SummarySchedulerStatus {
                state: KnowledgeGraphSummaryCountsState::Idle,
                retry_at_ms: None,
            })
    }

    fn written_per_minute(&self) -> Option<Number> {
        *self.per_minute.lock().unwrap()
    }

    fn invalidate(&self, project_id: &str) {
        self.tell("invalidate", project_id);
    }

    fn end_backoff(&self, project_id: &str) {
        self.tell("end backoff", project_id);
    }

    fn dispose(&self) {
        self.tell("dispose", "");
    }
}

/// The CLI that writes the summaries. No process starts.
pub struct Cli {
    pub installed: AtomicBool,
    pub efforts: Mutex<Vec<&'static str>>,
    /// How often it was looked for, which is how often a writer was resolved.
    pub resolves: Mutex<usize>,
    /// The next times it is looked for wait for the test, which says whether it is there.
    pub held: Mutex<VecDeque<oneshot::Receiver<bool>>>,
    /// What it is asked: the prompt, the CLI, the folder, the model, the effort and the run's own folder.
    pub prompts: Mutex<Vec<[String; 6]>>,
    pub usage: Mutex<Option<AgentCallUsage>>,
    pub fails: Mutex<Option<&'static str>>,
}

impl Cli {
    pub fn hold(&self) -> oneshot::Sender<bool> {
        let (found, held) = oneshot::channel();
        self.held.lock().unwrap().push_back(held);
        found
    }

    pub fn resolves(&self) -> usize {
        std::mem::take(&mut self.resolves.lock().unwrap())
    }
}

struct Agent {
    name: &'static str,
    capabilities: AnswerCapabilities,
    cli: Arc<Cli>,
}

impl AnswerAgent for Agent {
    fn name(&self) -> &str {
        self.name
    }

    fn display_name(&self) -> &str {
        self.name
    }

    fn supports_answer_from_context(&self) -> bool {
        true
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        Some(&self.capabilities)
    }

    fn detect(&self, _: Option<&str>) -> Later<AgentInfo> {
        *self.cli.resolves.lock().unwrap() += 1;
        let installed = self.cli.installed.load(Ordering::Relaxed);
        let held = self.cli.held.lock().unwrap().pop_front();
        Box::pin(async move {
            let found = match held {
                Some(held) => held.await.unwrap(),
                None => installed,
            };
            AgentInfo {
                found,
                path: found.then(|| "/usr/bin/agent".to_owned()),
                ..AgentInfo::default()
            }
        })
    }

    fn discover_capabilities(&self, _: &str) -> Later<Option<AgentCapabilities>> {
        let levels = json!({ "effortLevels": *self.cli.efforts.lock().unwrap() });
        Box::pin(async move { serde_json::from_value(levels).ok() })
    }

    fn answer_from_context(&self, request: AnswerRequest) -> Later<Result<String, Caught>> {
        self.cli.prompts.lock().unwrap().push([
            request.prompt,
            request.cli_path,
            request.cwd,
            request.model.unwrap_or_default(),
            request.effort.unwrap_or_default(),
            request.run_directory.unwrap_or_default(),
        ]);
        if let (Some(usage), Some(on_usage)) =
            (self.cli.usage.lock().unwrap().clone(), request.on_usage)
        {
            on_usage(usage);
        }
        let fails = *self.cli.fails.lock().unwrap();
        Box::pin(async move {
            match fails {
                Some(message) => Err(caught(message)),
                None => Ok("summaries".to_owned()),
            }
        })
    }

    fn open_answer_session(
        &self,
        _: AnswerSessionInput,
    ) -> Result<Option<Arc<dyn AnswerSession>>, Caught> {
        Ok(None)
    }
}

struct NoServers(Arc<Mutex<Option<Hook>>>);

impl RemoteExecutionAgents for NoServers {
    fn names(&self) -> Vec<String> {
        let hook = self.0.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        Vec::new()
    }

    fn known_targets(&self, _: &str) -> Vec<(String, ResolvedExecutionTarget)> {
        Vec::new()
    }

    fn adopt_targets(&self, _: &str, _: Vec<(String, ResolvedExecutionTarget)>) {}
}

/// Each report, as the message and the tags.
#[derive(Default)]
pub struct Reports(pub Mutex<Vec<Value>>);

impl ErrorReports for Reports {
    fn report_handled_error(&self, error: &ReportedError, details: ReportDetails) -> bool {
        assert!(details.contexts.is_empty());
        let tag = |name: &str| details.tags.get(name).cloned();
        self.0.lock().unwrap().push(json!({
            "message": error.error().message,
            "source": tag("source"),
            "stage": tag("stage"),
            "error_name": tag("error_name"),
        }));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

pub type Recorded = (
    BackgroundCall,
    Option<AgentCallUsage>,
    Result<String, String>,
);

pub struct App {
    pub worker: Arc<Worker>,
    pub desk: Arc<Desk>,
    pub sessions: Arc<Sessions>,
    pub engine: Arc<Engine>,
    pub models: Arc<Models>,
    pub code: Arc<Code>,
    pub scheduler: Arc<Scheduler>,
    pub cli: Arc<Cli>,
    pub reports: Arc<Reports>,
    pub graph: Arc<GraphService>,
    /// The projects whose map changed.
    changed: Arc<Mutex<Vec<String>>>,
    /// The calls of agents that were recorded.
    pub ledger: Arc<Mutex<Vec<Recorded>>>,
    pub work: Arc<dyn SummaryWork>,
    pub clock: Arc<dyn Clock>,
    pub service: Arc<RetrievalService>,
    pub files: Arc<Folders>,
    /// Runs when the agents that run on servers are asked for.
    pub on_servers: Arc<Mutex<Option<Hook>>>,
}

/// Every switch of the Knowledge Graph is on.
pub fn switches_on() -> Value {
    json!({ "indexingEnabled": true, "enabled": true, "agent": "claude", "model": "model-1",
            "taskSummaries": true, "sourceCode": true })
}

fn answer_capabilities() -> AnswerCapabilities {
    AnswerCapabilities {
        streaming: false,
        search: false,
        model: true,
        effort: true,
        default_effort: Some("low".to_owned()),
    }
}

impl App {
    /// An app that knows these projects. The first one is open.
    pub fn new(projects: &[&'static str]) -> Self {
        let desk = Arc::new(Desk {
            knowledge_graph: Mutex::new(switches_on()),
            projects: Mutex::new(projects.to_vec()),
            open: Mutex::new(projects.first().copied()),
            list_fails: AtomicBool::new(false),
            get_fails: AtomicBool::new(false),
            is_slow: AtomicBool::new(false),
            on_branch: Mutex::default(),
            on_settings: Mutex::default(),
            settings_read_of: Mutex::default(),
        });
        let on_servers: Arc<Mutex<Option<Hook>>> = Arc::default();
        let worker = Arc::new(Worker::default());
        let calls: Arc<dyn RetrievalCalls> = worker.clone();
        let sessions = Arc::new(Sessions::default());
        let engine = Arc::new(Engine::default());
        let models = Arc::new(Models {
            supported: AtomicBool::new(true),
            present: AtomicBool::new(true),
            on_look: Mutex::default(),
            downloads: Mutex::default(),
            ends: Mutex::default(),
        });
        let code = Arc::new(Code::default());
        let scheduler = Arc::new(Scheduler::default());
        let cli = Arc::new(Cli {
            installed: AtomicBool::new(true),
            efforts: Mutex::new(vec!["low"]),
            resolves: Mutex::default(),
            held: Mutex::default(),
            prompts: Mutex::default(),
            usage: Mutex::default(),
            fails: Mutex::default(),
        });
        let agents = ["claude", "codex"].map(|name| {
            Arc::new(Agent {
                name,
                capabilities: answer_capabilities(),
                cli: Arc::clone(&cli),
            }) as Arc<dyn AnswerAgent>
        });
        let clock: Arc<dyn Clock> = Arc::new(TestClock(Instant::now()));
        // Every project's folder is there, except that of `moved`.
        let folders = projects.iter().filter(|id| **id != "moved");
        let files = Arc::new(Folders::new(folders.map(|id| format!("/mock/{id}"))));
        let answer_runs = AnswerRuns {
            agents: Arc::new(move || agents.to_vec()),
            settings: desk.clone(),
            projects: desk.clone(),
            search: Arc::new(|_, _| None),
            accounts: Arc::new(|_, _| Box::pin(std::future::ready(None))),
            directories: Arc::new(AnswerDirectories::new(
                files.clone(),
                Arc::clone(&clock),
                Platform::Linux,
                None,
                "/tmp",
            )),
        };
        let graph = Arc::new(GraphService::new(
            Arc::clone(&calls),
            &*worker,
            Handle::current(),
        ));
        let changed: Arc<Mutex<Vec<String>>> = Arc::default();
        let hears = Arc::clone(&changed);
        graph.set_on_changed(Arc::new(move |project_id| {
            hears.lock().unwrap().push(project_id.to_owned());
        }));
        let reports = Arc::new(Reports::default());
        let ledger: Arc<Mutex<Vec<Recorded>>> = Arc::default();
        let records = Arc::clone(&ledger);
        let work: Arc<Mutex<Option<Arc<dyn SummaryWork>>>> = Arc::default();
        let (takes_work, keeps) = (Arc::clone(&work), Arc::clone(&scheduler));
        let parts = RetrievalServiceParts {
            queries: RetrievalQueries::new(Arc::clone(&calls), Arc::new(|| {})),
            calls,
            events: worker.clone(),
            graph: Arc::clone(&graph),
            settings: desk.clone(),
            projects: desk.clone(),
            sessions: sessions.clone(),
            board: sessions.clone(),
            remote_agents: Arc::new(NoServers(Arc::clone(&on_servers))),
            embed_engine: engine.clone(),
            embedding_models: models.clone(),
            code_status: code.clone(),
            summary_scheduler: Box::new(move |work| {
                *takes_work.lock().unwrap() = Some(work);
                keeps
            }),
            answer_runs,
            record_call: Arc::new(move |call, run| {
                let records = Arc::clone(&records);
                Box::pin(async move {
                    let usage = Arc::new(Mutex::new(None));
                    let told = Arc::clone(&usage);
                    let answer =
                        run(Box::new(move |usage| *told.lock().unwrap() = Some(usage))).await;
                    let outcome = answer.clone().map_err(|error| error.message);
                    let usage = usage.lock().unwrap().take();
                    records.lock().unwrap().push((call, usage, outcome));
                    answer
                })
            }),
            base_branch: Arc::new({
                let desk = Arc::clone(&desk);
                move |path| {
                    let hook = desk.on_branch.lock().unwrap().take();
                    if let Some(hook) = hook {
                        hook();
                    }
                    match path {
                        "/mock/trunk" => Ok("trunk".to_owned()),
                        _ => Err(caught("no settings")),
                    }
                }
            }),
            files: files.clone(),
            clock: Arc::clone(&clock),
            reports: reports.clone(),
        };
        let service = Arc::new(RetrievalService::new(parts, Handle::current()));
        let work = work.lock().unwrap().take().unwrap();
        Self {
            worker,
            desk,
            sessions,
            engine,
            models,
            code,
            scheduler,
            cli,
            reports,
            graph,
            changed,
            ledger,
            work,
            clock,
            service,
            files,
            on_servers,
        }
    }

    pub fn set(&self, name: &str, value: impl Into<Value>) {
        self.desk.knowledge_graph.lock().unwrap()[name] = value.into();
    }

    pub fn opens(&self, project_id: &'static str) {
        *self.desk.open.lock().unwrap() = Some(project_id);
        self.service.start_for_project(&project(project_id));
    }

    /// The projects whose map changed since the last time.
    pub fn changed(&self) -> Vec<String> {
        std::mem::take(&mut self.changed.lock().unwrap())
    }
}
