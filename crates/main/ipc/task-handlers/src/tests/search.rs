//! `fixtures/record/search.ts`

use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::{self, BoxFuture};
use kangentic_agent_common::SharedAnswer;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::prompt::answer_session::stdin_json_session::AnswerSessionError;
use kangentic_agent_common::agent::prompt::answer_session::{
    AnswerSession, AnswerStreamEvent, OnAnswerEvent,
};
use kangentic_agent_common::process::NodeError;
use kangentic_agent_mcp_http::tools::answer_searches::AnswerSearchEvent;
use kangentic_config::outside::Later;
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_git_worktrees::state::search_core::{
    ConversationSearchRequest, SearchError, SearchEverythingInput, TranscriptSearchHit,
};
use kangentic_retrieval_index::answer::answer_run::{
    AnswerAgent, AnswerRequest, AnswerRun, AnswerRunError, AnswerSearch, AnswerSessionInput,
    BackgroundRunAccount, NoAnswerRun,
};
use kangentic_retrieval_index::answer::answer_session_pool::RunDirectories;
use kangentic_retrieval_index::app::{Caught as AppError, KnownProjects, SearchSettings};
use kangentic_retrieval_index::retrieval_service::{
    EmbeddingModels, OnDownloadProgress, RebuildError,
};
use kangentic_retrieval_index::search::retrieval_queries::RetrievalQueries;
use kangentic_retrieval_index::types::{EmbedError, EmbedOptions, Embedded, Embedder};
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_retrieval_index::worker::graph_facade::GraphService;
use kangentic_retrieval_index::worker::retrieval_client::{
    RetrievalEvent, RetrievalEvents, RetrievalListener,
};
use kangentic_shared_content::retrieval::embedding_models::EmbeddingModelDef;
use kangentic_shared_types::{
    AgentCapabilities, AnswerCapabilities, AppConfig, KnowledgeGraphAnswerContext,
    KnowledgeGraphAnswerStreamPush, KnowledgeGraphBuildProgress, KnowledgeGraphRebuildPlan,
    KnowledgeGraphStatus, Number, Project, SearchHit, SearchRequest,
};
use kangentic_workflows::app::Projects as _;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::runtime::Runtime;

use super::bench::{Answer, Bench, Values, replay};
use super::sendable::{app as fake, later, set_app};
use super::windows::typed;
use super::world::{FakeApp, World};
use crate::app::{Failure, MainWindow as _, OpenProject as _};
use crate::search::{
    AnswerQuestion, AnswerSessions, AnswerTraces, Answerers, AskError, Everything, GraphWindows,
    SearchIndex, SearchMessageParts, SearchMessages,
};

/// The code an error's text starts with, such as `ENOENT: no such file`.
fn code_of(message: &str) -> Option<String> {
    let (code, _) = message.split_once(": ")?;
    let is_code = code
        .bytes()
        .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
    is_code.then(|| code.to_owned())
}

fn failed(message: String) -> AppError {
    Box::new(CaughtError {
        name: Some("Error".to_owned()),
        code: code_of(&message).map(ErrorCode::Text),
        message,
        ..CaughtError::default()
    })
}

/// `down: ...` is what the client says while there is no worker.
fn call_failed(message: String) -> CallError {
    match message.strip_prefix("down: ") {
        Some(reason) => CallError::Unavailable(reason.to_owned()),
        None => CallError::Failed(WorkerFailure {
            name: Some("Error".to_owned()),
            code: code_of(&message),
            message,
        }),
    }
}

/// Tells of the events of a recorded answer, and gives the rest.
fn said(answer: &Value, on_event: &mut OnAnswerEvent) -> Result<String, AnswerSessionError> {
    for event in answer["events"].as_array().into_iter().flatten() {
        let text = |name: &str| typed::<String>(event[name].clone());
        on_event(match event["kind"].as_str() {
            Some("text") => AnswerStreamEvent::Text { text: text("text") },
            _ => AnswerStreamEvent::Tool { name: text("name") },
        });
    }
    let fails = &answer["fails"];
    if !fails.is_null() {
        return Err(AnswerSessionError {
            message: typed(fails["message"].clone()),
            failure: typed(fails["failure"].clone()),
            before_text: fails["beforeText"] == true,
        });
    }
    Ok(answer["raw"].as_str().unwrap_or_default().to_owned())
}

/// What a run was started with, as the original names it.
fn options(
    search: Option<&AnswerSearch>,
    account_env: Option<&impl Serialize>,
    others: Value,
) -> Value {
    let mut options = others;
    if let Some(AnswerSearch { url, token }) = search {
        options["retrieval"] = json!({ "url": url, "token": token });
    }
    if let Some(env) = account_env {
        options["accountEnv"] = json!(env);
    }
    options
}

/// An agent's program that waits for questions.
struct Session(String);

impl AnswerSession for Session {
    fn ready(&self) -> SharedAnswer<Result<(), NodeError>> {
        future::ready(Ok(())).boxed().shared()
    }

    fn exited(&self) -> SharedAnswer<()> {
        future::pending().boxed().shared()
    }

    fn is_alive(&self) -> bool {
        fake().quiet("alive", &self.0).unwrap_or(true)
    }

    fn is_busy(&self) -> bool {
        fake().quiet("busy", &self.0).unwrap_or(false)
    }

    fn ask(
        &self,
        prompt: &str,
        on_event: Option<OnAnswerEvent>,
    ) -> BoxFuture<'static, Result<String, AnswerSessionError>> {
        let answer = later("ask", json!([self.0, prompt]));
        let mut on_event = on_event.unwrap();
        Box::pin(async move { said(&answer.await.unwrap(), &mut on_event) })
    }

    fn dispose(&self) {
        fake().bench.log(json!(["dispose", self.0]));
    }
}

struct Agent {
    has_sessions: bool,
    opened: Arc<AtomicUsize>,
}

impl AnswerAgent for Agent {
    /// Tells the fake that made the run whether it has sessions.
    fn name(&self) -> &str {
        if self.has_sessions { "stays" } else { "once" }
    }

    fn display_name(&self) -> &str {
        "Claude Code"
    }

    fn supports_answer_from_context(&self) -> bool {
        unreachable!()
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        unreachable!()
    }

    fn detect(&self, _: Option<&str>) -> Later<AgentInfo> {
        unreachable!()
    }

    fn discover_capabilities(&self, _: &str) -> Later<Option<AgentCapabilities>> {
        unreachable!()
    }

    fn answer_from_context(&self, _: AnswerRequest) -> Later<Result<String, AppError>> {
        unreachable!()
    }

    fn open_answer_session(
        &self,
        input: AnswerSessionInput,
    ) -> Result<Option<Arc<dyn AnswerSession>>, AppError> {
        if !self.has_sessions {
            return Ok(None);
        }
        let others = json!({
            "cliPath": input.cli_path, "cwd": input.cwd, "runDirectory": input.run_directory, "model": input.model,
            "effort": input.effort,
        });
        let values = options(input.search.as_ref(), input.account_env.as_ref(), others);
        let opened = fake().ask("open", json!([values]));
        opened.map_err(|error| failed(error.to_string()))?;
        let number = self.opened.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(Some(Arc::new(Session(number.to_string()))))
    }
}

struct FakeEmbedder;

impl Embedder for FakeEmbedder {
    fn embed(&self, texts: Vec<String>, options: EmbedOptions) -> Later<Embedded> {
        let asked =
            json!([texts, { "timeoutMs": options.timeout_ms, "isQuery": options.is_query }]);
        let embedded = later("embed", asked);
        Box::pin(async move {
            embedded.await.map_err(EmbedError)?;
            #[expect(clippy::cast_precision_loss, reason = "a few texts")]
            let vectors = (0..texts.len()).map(|index| vec![0.5, index as f32]);
            Ok(Some(vectors.collect()))
        })
    }

    fn dimensions(&self) -> usize {
        2
    }

    fn model_tag(&self) -> &str {
        "model"
    }

    fn noise_floor(&self) -> f64 {
        0.25
    }
}

type SearchListener = Arc<dyn Fn(&AnswerSearchEvent) + Send + Sync>;

/// The parts of the app that are asked from any thread. They find [`FakeApp`] by themselves.
#[derive(Default)]
struct Around {
    opened: Arc<AtomicUsize>,
    /// Hears of the searches of the agent that answers.
    watching: Mutex<Option<SearchListener>>,
    /// Hears of the search worker.
    listening: Mutex<Option<RetrievalListener>>,
}

impl KnownProjects for Around {
    fn list(&self) -> Result<Vec<Project>, AppError> {
        if fake().quiet("projects-broken", "") == Some(true) {
            return Err(failed("SQLITE_IOERR: disk I/O error".to_owned()));
        }
        Ok(fake().list().unwrap())
    }

    fn get(&self, _: &str) -> Result<Option<Project>, AppError> {
        unreachable!()
    }

    fn open_project_id(&self) -> Option<String> {
        fake().id()
    }
}

impl SearchSettings for Around {
    fn app(&self) -> AppConfig {
        AppConfig {
            knowledge_graph: fake().quiet("knowledge-graph", ""),
            ..AppConfig::default()
        }
    }

    fn of_project(&self, _: &str) -> AppConfig {
        unreachable!()
    }
}

fn shown_hit(hit: &TranscriptSearchHit) -> Value {
    json!({
        "chunkId": hit.chunk_id, "projectId": hit.project_id, "projectName": hit.project_name,
        "sessionId": hit.session_id, "taskId": hit.task_id, "taskTitle": hit.task_title, "agentName": hit.agent_name,
        "role": hit.role, "turnUuid": hit.turn_uuid, "turnTs": hit.turn_ts, "snippet": hit.snippet,
        "matchStart": hit.match_start, "matchEnd": hit.match_end, "score": hit.score, "matchKind": hit.match_kind,
        "matchCount": hit.match_count,
    })
}

impl Everything for Around {
    fn search(&self, input: SearchEverythingInput) -> Later<Result<Vec<SearchHit>, SearchError>> {
        let ids = |projects: &[Project]| -> Vec<String> {
            projects.iter().map(|project| project.id.clone()).collect()
        };
        let conversations = input.conversation_search;
        let values = json!([
            input.query,
            ids(&input.projects),
            input.include_project_hits,
            input.projects_for_project_hits.as_deref().map(ids),
            conversations.is_some(),
            conversations
                .as_ref()
                .and_then(|search| search.embed_wait_ms),
            conversations
                .as_ref()
                .and_then(|search| search.task_id.clone()),
        ]);
        fake().tell::<()>("everything", values);
        let found = conversations.map(|conversations| {
            (conversations.search)(ConversationSearchRequest {
                query: input.query,
                projects: input.projects,
                limit: 20,
                task_id: None,
                embed_wait_ms: 400,
            })
        });
        Box::pin(async move {
            if let Some(found) = found {
                let hits = found.await.unwrap();
                let hits: Vec<Value> = hits.iter().map(shown_hit).collect();
                fake().bench.log(json!(["found", hits]));
            }
            let hits = later("hits", json!([])).await;
            hits.map(typed).map_err(|message| {
                let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR);
                rusqlite::Error::SqliteFailure(code, Some(message)).into()
            })
        })
    }
}

async fn rebuilt(name: &str) -> Result<KnowledgeGraphRebuildPlan, RebuildError> {
    let plan = later(name, json!([])).await;
    Ok(typed(plan.map_err(call_failed)?))
}

impl SearchIndex for Around {
    fn status(&self) -> BoxFuture<'_, KnowledgeGraphStatus> {
        Box::pin(async { typed(later("status", json!([])).await.unwrap()) })
    }

    fn prewarm_embed_worker(&self) {
        fake().tell("prewarm", json!([]))
    }

    fn rebuild_plan(&self) -> BoxFuture<'_, Result<KnowledgeGraphRebuildPlan, RebuildError>> {
        Box::pin(rebuilt("rebuild-plan"))
    }

    fn rebuild_everything(&self) -> BoxFuture<'_, Result<KnowledgeGraphRebuildPlan, RebuildError>> {
        Box::pin(rebuilt("rebuild"))
    }

    fn task_summary<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> BoxFuture<'a, Option<String>> {
        let summary = later("summary", json!([project_id, task_id]));
        Box::pin(async move { typed(summary.await.unwrap()) })
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        let is_ready = fake().quiet("embedder", "") == Some(true);
        is_ready.then(|| Arc::new(FakeEmbedder) as _)
    }

    fn refresh_records(&self, project_id: &str) {
        fake().tell("refresh", json!([project_id]))
    }
}

impl EmbeddingModels for Around {
    fn is_supported(&self) -> bool {
        fake().quiet("supported", "").unwrap_or(true)
    }

    fn is_present(&self, _: &EmbeddingModelDef) -> bool {
        unreachable!()
    }

    fn download(
        &self,
        _: &'static EmbeddingModelDef,
        _: OnDownloadProgress,
    ) -> Later<Result<(), AppError>> {
        unreachable!()
    }
}

impl RetrievalCalls for Around {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        let timeout = match timeout {
            CallTimeout::Interactive => None,
            CallTimeout::After(wait) => Some(wait.as_millis()),
            CallTimeout::Never => unreachable!(),
        };
        let answer = later("index", json!([method, params, timeout]));
        Box::pin(async move { answer.await.map_err(call_failed) })
    }

    fn notify_running(&self, _: &'static str, _: Value) {
        unreachable!()
    }

    fn unavailable_reason(&self) -> Option<String> {
        unreachable!()
    }
}

impl RetrievalEvents for Around {
    fn listen(&self, listener: RetrievalListener) {
        *self.listening.lock().unwrap() = Some(listener);
    }
}

impl Answerers for Around {
    fn resolve(
        &self,
        home_project_id: &str,
        chat_id: &str,
    ) -> Later<Result<Result<AnswerRun, NoAnswerRun>, AnswerRunError>> {
        let resolved = later("resolve", json!([home_project_id, chat_id]));
        let opened = self.opened.clone();
        Box::pin(async move {
            let resolved = resolved.await;
            let how = resolved.map_err(|message| AnswerRunError::Projects(failed(message)))?;
            if let Some(reason) = how["reason"].as_str() {
                let missing = match how.get("setup") {
                    Some(gap) => NoAnswerRun::Setup(typed(gap.clone())),
                    None => NoAnswerRun::CliNotFound(
                        reason.strip_suffix(" CLI not found").unwrap().to_owned(),
                    ),
                };
                assert_eq!(missing.to_string(), reason);
                return Ok(Err(missing));
            }
            let is = |name: &str| how[name] == true;
            Ok(Ok(AnswerRun {
                agent: Arc::new(Agent {
                    has_sessions: is("sessions"),
                    opened,
                }),
                cli_path: "/bin/claude".to_owned(),
                model: Some("opus".to_owned()),
                effort: Some("high".to_owned()),
                search: is("search").then(|| AnswerSearch {
                    url: "http://127.0.0.1/mcp".to_owned(),
                    token: "token".to_owned(),
                }),
                session_key: how["key"].as_str().unwrap_or("key").to_owned(),
                answer_home: "/answers".to_owned(),
                account: is("account").then(|| BackgroundRunAccount {
                    id: "a".to_owned(),
                    env: typed(json!({ "AGENT_HOME": "/accounts/a" })),
                }),
            }))
        })
    }

    fn has_sessions(&self, run: &AnswerRun) -> bool {
        run.agent.name() == "stays"
    }

    fn ask_once(
        &self,
        run: &AnswerRun,
        prompt: String,
        mut on_event: OnAnswerEvent,
    ) -> Later<Result<String, AskError>> {
        let AnswerRequest {
            prompt,
            cli_path,
            cwd,
            model,
            effort,
            search,
            run_directory,
            account_env,
            ..
        } = run.request(prompt, "/run".to_owned());
        let others = json!({
            "cliPath": cli_path, "cwd": cwd, "runDirectory": run_directory, "model": model, "effort": effort,
        });
        let options = options(search.as_ref(), account_env.as_ref(), others);
        let answer = later("answer", json!([prompt, options]));
        Box::pin(async move {
            let answer = answer.await;
            let answer = answer.map_err(|message| AskError::Agent(failed(message)))?;
            Ok(said(&answer, &mut on_event)?)
        })
    }

    fn stop_runs_of(&self, chat_id: &str) {
        fake().tell("stop-runs", json!([chat_id]))
    }
}

impl AnswerTraces for Around {
    fn watch(
        &self,
        caller_id: &str,
        listener: SearchListener,
        project_ids: &[String],
    ) -> Box<dyn FnOnce() + Send> {
        fake().tell::<()>("watch", json!([caller_id, project_ids]));
        *self.watching.lock().unwrap() = Some(listener);
        Box::new(|| fake().tell("unwatch", json!([])))
    }
}

impl GraphWindows for Around {
    fn is_main_destroyed(&self) -> bool {
        fake().is_destroyed()
    }

    fn changed(&self, project_id: &str) {
        fake().tell(
            "broadcast",
            json!(["knowledgeGraph:graphChanged", project_id]),
        )
    }

    fn build_progress(&self, project_id: &str, progress: &KnowledgeGraphBuildProgress) {
        let values = json!(["knowledgeGraph:graphBuildProgress", project_id, progress]);
        fake().tell("broadcast", values)
    }

    fn answer_stream(&self, push: &KnowledgeGraphAnswerStreamPush) {
        fake().tell(
            "broadcast",
            json!(["knowledgeGraph:graphAnswerStream", push]),
        )
    }
}

struct Directories;

impl RunDirectories for Directories {
    fn make(&self) -> io::Result<String> {
        Ok("/run".to_owned())
    }

    fn remove(&self, _: &str) {}

    fn sweep_stale(&self) -> Later<()> {
        Box::pin(async {})
    }
}

struct App {
    fake: Rc<FakeApp>,
    around: Arc<Around>,
    graph: Arc<GraphService>,
    messages: Rc<SearchMessages>,
    /// Holds what the pool starts on it. It never runs, so no session ends by waiting.
    _runtime: Runtime,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let app = FakeApp::new(bench, world);
    set_app(&app);
    let around = Arc::new(Around::default());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let handle = runtime.handle().clone();
    let graph = Arc::new(GraphService::new(around.clone(), &*around, handle.clone()));
    let used = || fake().tell("used", json!(["semantic_memory"]));
    let messages = SearchMessages::new(SearchMessageParts {
        projects: around.clone(),
        settings: around.clone(),
        everything: around.clone(),
        queries: RetrievalQueries::new(around.clone(), Arc::new(used)),
        index: around.clone(),
        models: around.clone(),
        graph: graph.clone(),
        calls: around.clone(),
        answerers: around.clone(),
        sessions: Arc::new(AnswerSessions::new(Arc::new(Directories), handle)),
        traces: around.clone(),
        windows: around.clone(),
        report: Arc::new(|error, tags| {
            let tags: serde_json::Map<String, Value> = tags
                .iter()
                .map(|(name, value)| ((*name).to_owned(), json!(value)))
                .collect();
            let message = &error.error().message;
            fake()
                .bench
                .log(json!(["report", "handler_step", message, tags, {}]));
        }),
        now_ms: Arc::new(|| Number::new(fake().bench.timers.now_ms())),
        background: bench.clone(),
    });
    App {
        fake: app,
        around,
        graph,
        messages: Rc::new(messages),
        _runtime: runtime,
    }
}

/// Has the handler answer later. It gets the messages of the app.
macro_rules! later {
    ($app:ident, $messages:ident => $answer:expr) => {{
        let $messages = $app.messages.clone();
        Answer::later(async move { Ok::<_, Failure>(json!($answer)) })
    }};
}

fn send(app: &App, values: &Values<'_>) -> Answer {
    let project = values.get::<Value>(1).as_str().map(str::to_owned);
    match values.text(0).as_str() {
        "status" => later!(app, messages => messages.status().await),
        "rebuildPlan" => later!(app, messages => messages.rebuild_plan().await?),
        "rebuildIndex" => later!(app, messages => messages.rebuild_index().await?),
        "taskSummary" => {
            let (project, task) = (values.text(1), values.text(2));
            later!(app, messages => messages.task_summary(&project, &task).await?)
        }
        "graphSnapshot" => {
            let key: Option<String> = values.get(2);
            later!(app, messages => messages.snapshot(project, key.as_deref()).await?)
        }
        "graphRefresh" => later!(app, messages => messages.refresh(project).await?),
        "graphProjects" => later!(app, messages => messages.projects().await?),
        "graphAnswer" => {
            let context: Option<KnowledgeGraphAnswerContext> = values.get(5);
            let question = AnswerQuestion {
                question: values.text(1),
                project_id: values.get(2),
                granularity: values.get(3),
                request_id: values.text(4),
                context: context.unwrap_or_default(),
            };
            later!(app, messages => messages.answer(question).await)
        }
        "prewarm" => {
            // The original's failure goes to whoever listens for the channel (`onReported`), and not to the page.
            let is_broken = app.fake.quiet("projects-broken", "") == Some(true);
            assert_eq!(app.messages.prewarm(values.get(1)).is_err(), is_broken);
            Answer::Nothing
        }
        "graphEndChat" => {
            app.messages.end_chat(&values.text(1));
            Answer::Nothing
        }
        other => panic!("nothing listens to {other}"),
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    match method {
        "send" => return send(app, values),
        "search" => {
            let request: SearchRequest = values.get(0);
            return later!(app, messages => messages.everything(&request).await?);
        }
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "changed" => app.graph.notify_changed(&values.text(0)),
        "progress" => {
            let listener = app.around.listening.lock().unwrap().clone().unwrap();
            listener(&RetrievalEvent::GraphProgress {
                project_id: values.text(0),
                progress: values.get(1),
            });
        }
        "searched" => {
            let event: Value = values.get(0);
            let listener = app.around.watching.lock().unwrap().clone().unwrap();
            listener(&AnswerSearchEvent {
                query: typed(event["query"].clone()),
                session_ids: typed(event["sessionIds"].clone()),
                task_ids: typed(event["taskIds"].clone()),
            });
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn searches_everything_and_tells_of_the_index() {
    replay("search-messages", app, call);
}

#[test]
fn answers_a_question_from_the_index() {
    replay("graph-answers", app, call);
}

#[test]
fn keeps_the_session_of_a_chat() {
    replay("graph-chats", app, call);
}

#[test]
fn answers_across_projects() {
    replay("graph-scopes", app, call);
}
