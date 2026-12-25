//! The search and the Knowledge Graph: the worker that keeps the index, the service that says what it reads, and the
//! messages that ask them.
//!
//! The worker runs its own loop on a thread of the core. In the original it is a process of its own. It finds and opens
//! the databases by itself all the same, and the client talks to it through the same messages.
//!
//! Nothing is searched by meaning. That needs a second worker with a model that is downloaded first. No agent answers
//! questions or writes summaries either, because that starts its program.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::{Clock as _, SystemClock};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_agent_core::transcripts::ResolvedTaskTranscript;
use kangentic_analytics_push::analytics::handled_report::{ChokepointDetails, ChokepointReporter};
use kangentic_analytics_push::analytics::usage::FirstRunAfterUpdate;
use kangentic_analytics_push::mobile_bridge::push::notifier::BoardChanged;
use kangentic_app_config::config::AppPaths;
use kangentic_app_config::outside::Later;
use kangentic_app_messages_tasks::search::{
    AnswerSessions, AppAnswerers, GraphWindows, ReportStep, SearchMessageParts, SearchMessages,
};
use kangentic_app_services::app::HANDLER_STEP;
use kangentic_app_services::task_write_announce::TaskBoardChange;
use kangentic_database::SystemStamps;
use kangentic_embeddings::code::BranchCodeStatus;
use kangentic_embeddings::summary::pass::summary_passes;
use kangentic_embeddings::summary::pass_store::WorkerSummaryStore;
use kangentic_embeddings::summary::scheduler::{
    RuntimeTimers, SummarySchedulerParts, create_summary_scheduler,
};
use kangentic_git_worktrees::search_core::SearchParts;
use kangentic_git_worktrees::worktree_list::AgentPaths;
use kangentic_remote_hosts::host_paths;
use kangentic_search_index::answer_run::AnswerRuns;
use kangentic_search_index::answer_session_pool::TempRunDirectories;
use kangentic_search_index::app::{Caught, KnownProjects};
use kangentic_search_index::branch_git::BranchGit;
use kangentic_search_index::graph_facade::GraphService;
use kangentic_search_index::retrieval_client::{
    RetrievalApp, RetrievalClient, RetrievalClientParts, RetrievalWorkerEvent, RetrievalWorkerLauncher,
    RetrievalWorkerProcess, StartedRetrievalWorker, retrieval_policy_options,
};
use kangentic_search_index::retrieval_queries::RetrievalQueries;
use kangentic_search_index::retrieval_service::{
    BoardListener, BoardNews, EmbedEngine, EmbedEngineState, EmbeddingModels, OnDownloadProgress,
    RetrievalService, RetrievalServiceParts,
};
use kangentic_search_index::types::Embedder;
use kangentic_search_index::worker_messages::ToWorkerMessage;
use kangentic_search_worker::agents::WorkerAgents;
use kangentic_search_worker::worker::checkpoints::is_checkpoint_hold_line;
use kangentic_search_worker::worker::phones::{PhoneSync, PhoneTranscripts};
use kangentic_search_worker::worker::process::{WorkerSetup, serve};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::retrieval::embedding_models::EmbeddingModelDef;
use kangentic_shared_types::{
    KnowledgeGraphAnswerStreamPush, KnowledgeGraphBuildProgress, Number, ProjectRemote, ValueLocation, ipc,
};
use kangentic_tool_server::answer_searches::AnswerSearches;
use kangentic_tool_server::search_tools::SearchTools;
use kangentic_transitions::session_paths::session_output_paths;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::LocalSet;

use super::agents::AgentSide;
use super::desk::Desk;
use super::git::GitSide;
use super::outside::{Log, SilentTelemetry};
use super::pushes::Pushes;
use super::shared::{OnTheDesk, Shared};

/// How long the end of the core waits for the worker to let go of the databases.
const WORKER_END: Duration = Duration::from_secs(3);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The index, made once for the whole app.
pub struct SearchSide {
    /// Asks the worker. It starts with the first question.
    pub calls: RetrievalClient,
    pub index: Arc<RetrievalService>,
    pub messages: Rc<SearchMessages>,
    /// The same search, for the agents' tools.
    pub tools: SearchTools,
    worker: Arc<WorkerHere>,
}

impl SearchSide {
    pub fn new(desk: &Desk, shared: &Shared, git: &GitSide, agents: &AgentSide) -> Self {
        let platform = Platform::current();
        let runtime = desk.runtime.clone();
        let paths = desk.databases.paths();
        let worker = Arc::new(WorkerHere {
            paths: paths.clone(),
            off_main: Arc::clone(&git.off_main),
            temp: git.temp_directory.clone(),
            ends: Mutex::default(),
        });
        let client = RetrievalClient::new(
            RetrievalClientParts {
                launcher: worker.clone(),
                restart_policy: UtilityRestartPolicy::new(
                    retrieval_policy_options(),
                    Arc::new(SilentTelemetry),
                    Arc::default(),
                ),
                clock: Arc::new(SystemClock),
                reports: Arc::new(Log),
                app: Arc::new(AroundTheWorker),
                projects_dir: paths.projects_dir().display().to_string(),
                home_directory: paths.config_dir().join("home").display().to_string(),
                platform,
                is_packaged: !cfg!(debug_assertions),
                is_checkpoint_hold_line,
            },
            runtime.clone(),
        );
        let calls = Arc::new(client.clone());
        let graph = Arc::new(GraphService::new(calls.clone(), &client, runtime.clone()));
        // The port counts no use of anything.
        let queries = RetrievalQueries::new(calls.clone(), Arc::new(|| {}));
        let projects: Arc<dyn KnownProjects> = Arc::new(shared.projects.clone());
        let settings = Arc::new(desk.configs.clone());
        let answer_runs = AnswerRuns {
            agents: Arc::new(Vec::new),
            settings: settings.clone(),
            projects: Arc::clone(&projects),
            search: Arc::new(|_, _| None),
            accounts: Arc::new(|_, _| Box::pin(async { None })),
            directories: Arc::clone(&agents.answers),
        };
        let news = BoardListeners::default();
        let listeners = news.clone();
        shared
            .board
            .listen(move |project_id, change| listeners.tell(project_id, change));
        let branch_git = Arc::new(BranchGit::new(Arc::clone(&git.off_main)));
        let of_branches = shared.settings.clone();
        let models = Arc::new(NoModels);
        let index = RetrievalService::new(
            RetrievalServiceParts {
                calls: calls.clone(),
                events: calls.clone(),
                graph: Arc::clone(&graph),
                queries: queries.clone(),
                settings: settings.clone(),
                projects: Arc::clone(&projects),
                sessions: Arc::new(shared.agents.clone()),
                board: Arc::new(news),
                remote_agents: Arc::new(WorkerAgents {
                    registry: agents.registry.clone(),
                    places: agents.targets.clone(),
                }),
                embed_engine: models.clone(),
                embedding_models: models.clone(),
                code_status: Arc::new(BranchCodeStatus::new(
                    branch_git,
                    Arc::new(SystemClock),
                    runtime.clone(),
                )),
                summary_scheduler: create_summary_scheduler(SummarySchedulerParts {
                    run_pass: summary_passes(
                        Arc::new(WorkerSummaryStore(calls.clone())),
                        Arc::new(SystemStamps),
                    ),
                    timers: Arc::new(RuntimeTimers(runtime.clone())),
                    clock: Arc::new(SystemClock),
                    runtime: runtime.clone(),
                }),
                answer_runs: answer_runs.clone(),
                record_call: Arc::new(|_, run| run(Box::new(|_| {}))),
                base_branch: Arc::new(move |path| Ok(of_branches.default_base_branch(path))),
                files: Arc::new(SystemFiles),
                clock: Arc::new(SystemClock),
                reports: Arc::new(Log),
            },
            runtime.clone(),
        );
        let index = Arc::new(index);
        let registry = agents.registry.clone();
        let everything = SearchParts {
            databases: Arc::clone(&desk.databases),
            disk: Arc::new(SystemFiles),
            platform,
            agent_paths_of: Arc::new(move |path, remote| {
                Box::new(PathsOfAgents::new(path, remote, platform))
            }),
            events_path_of: Arc::new(move |folder| session_output_paths(platform, folder).events_output_path),
            agent_name_of: Arc::new(move |session_type| {
                let adapter = registry.get_by_session_type(session_type)?;
                Some(adapter.facts().display_name.to_owned())
            }),
        };
        let tools = SearchTools {
            everything: everything.clone(),
            queries: queries.clone(),
            answers: Arc::new(AnswerSearches::new()),
            caller_session_id: None,
        };
        let chats = TempRunDirectories {
            files: Arc::new(SystemFiles),
            directories: Arc::clone(&agents.answers),
            platform,
            temp_directory: git.temp_directory.clone(),
        };
        let messages = SearchMessages::new(SearchMessageParts {
            projects,
            settings,
            everything: Arc::new(everything),
            queries,
            index: index.clone(),
            models,
            graph,
            calls,
            answerers: Arc::new(AppAnswerers {
                runs: answer_runs,
                programs: Arc::clone(&agents.runs),
                agents: agents.registry.as_ref().clone(),
            }),
            sessions: Arc::new(AnswerSessions::new(Arc::new(chats), runtime)),
            traces: tools.answers.clone(),
            windows: Arc::new(GraphPushes(desk.pushes.clone())),
            report: report_step(),
            now_ms: Arc::new(|| Number::from(SystemClock.now_ms())),
            background: Rc::new(OnTheDesk),
        });
        Self {
            calls: client,
            index,
            messages: Rc::new(messages),
            tools,
            worker,
        }
    }

    /// Ends the worker and waits until it has closed its databases.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (index, calls) = (Arc::clone(&self.index), self.calls.clone());
        let worker = Arc::clone(&self.worker);
        move || {
            index.dispose();
            calls.dispose();
            worker.wait();
        }
    }
}

/// `handlerStepReporter`
fn report_step() -> ReportStep {
    let reporter = ChokepointReporter::new(HANDLER_STEP, Arc::new(Log));
    Arc::new(move |error, tags| {
        let tags = tags.iter();
        let tags = tags.map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        let details = ChokepointDetails {
            tags: tags.collect(),
            ..ChokepointDetails::default()
        };
        reporter.report(error, details);
    })
}

/// Starts the worker on a thread of the core.
struct WorkerHere {
    paths: AppPaths,
    off_main: Arc<OffMain>,
    /// The core's own folder for short-lived files.
    temp: String,
    /// One for each worker that was started. It hears nothing, and fails once its thread has ended.
    ends: Mutex<Vec<Receiver<()>>>,
}

impl WorkerHere {
    fn wait(&self) {
        for end in std::mem::take(&mut *lock(&self.ends)) {
            // One that takes longer holds its database until the program ends.
            let _ = end.recv_timeout(WORKER_END);
        }
    }

    /// What the worker works with. Made on its own thread.
    fn setup(paths: AppPaths, off_main: Arc<OffMain>, temp: &str) -> io::Result<WorkerSetup> {
        let agents = AgentSide::new(Arc::clone(&off_main), paths.config_dir(), temp)?;
        Ok(WorkerSetup {
            agents: WorkerAgents {
                registry: agents.registry,
                places: agents.targets,
            },
            paths,
            phones: Arc::new(NoPhones),
            off_main,
            platform: Platform::current(),
            // It would time the work of the core's other threads too, and tell it as its own.
            is_development: false,
            development: None,
        })
    }
}

type Events = UnboundedSender<RetrievalWorkerEvent>;

impl RetrievalWorkerLauncher for WorkerHere {
    fn launch(&self) -> io::Result<StartedRetrievalWorker> {
        let (messages, received) = unbounded_channel();
        let (events, heard) = unbounded_channel();
        let (ended, end) = channel::<()>();
        let (paths, off_main, temp) = (self.paths.clone(), Arc::clone(&self.off_main), self.temp.clone());
        thread::Builder::new().name("search".to_owned()).spawn(move || {
            let setup = move || Self::setup(paths, off_main, &temp);
            run_worker(setup, received, &events, ended);
        })?;
        lock(&self.ends).push(end);
        Ok(StartedRetrievalWorker {
            process: Arc::new(Posts(Mutex::new(Some(messages)))),
            events: heard,
            // What it would print goes to the core's own log.
            stderr: None,
        })
    }
}

/// The body of the worker's thread. `_ended` falls with it, after the databases are closed.
fn run_worker(
    setup: impl FnOnce() -> io::Result<WorkerSetup>,
    received: UnboundedReceiver<ToWorkerMessage>,
    events: &Events,
    _ended: Sender<()>,
) {
    // Fails, as below, only when the client does not listen any more.
    let _ = events.send(RetrievalWorkerEvent::Spawned);
    let post = events.clone();
    let work = move || -> Result<(), String> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let runtime = runtime.map_err(|error| error.to_string())?;
        let setup = setup().map_err(|error| error.to_string())?;
        let post = Arc::new(move |message| {
            let _ = post.send(RetrievalWorkerEvent::Message(message));
        });
        let served = LocalSet::new().block_on(&runtime, serve(setup, received, post));
        served.map_err(|error| error.to_string())
    };
    // A panic ends the worker alone, and the client starts another, as with a process.
    let ended = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err("it panicked".to_owned()));
    if let Err(error) = &ended {
        eprintln!("[retrieval-worker] {error}");
    }
    let _ = events.send(RetrievalWorkerEvent::Exited(Some(i64::from(ended.is_err()))));
}

/// The way to the worker. With none it has nothing more to hear, and ends.
struct Posts(Mutex<Option<UnboundedSender<ToWorkerMessage>>>);

impl RetrievalWorkerProcess for Posts {
    fn post(&self, message: ToWorkerMessage) {
        if let Some(messages) = &*lock(&self.0) {
            let _ = messages.send(message);
        }
    }

    /// A thread cannot be ended from outside, so the worker ends after the step it is in.
    fn kill(&self) {
        lock(&self.0).take();
    }
}

/// The core has no window to be in front, and the system lets it run.
struct AroundTheWorker;

impl RetrievalApp for AroundTheWorker {
    fn is_unfocused(&self) -> bool {
        false
    }

    fn may_be_descheduled(&self) -> bool {
        false
    }

    fn note_app_nap_failure(&self) {}

    fn first_run_after_update(&self) -> FirstRunAfterUpdate {
        FirstRunAfterUpdate::Unknown
    }

    fn record_sync_span(&self, _label: &str, _ms: f64) {}

    fn record_write_hold(&self, _held_ms: f64) {}
}

/// No phone is paired with the core, so nobody asks for these. `join-all` connects the link to the phones.
struct NoPhones;

impl PhoneTranscripts for NoPhones {
    fn window(&self, _: &ResolvedTaskTranscript, _: Option<Number>, _: Option<Number>) -> Value {
        Value::Null
    }

    fn new_sync(&self) -> Box<dyn PhoneSync> {
        Box::new(Self)
    }
}

impl PhoneSync for NoPhones {
    fn seed(&mut self, _conversation: &ResolvedTaskTranscript) {}

    fn diff(&mut self, _conversation: &ResolvedTaskTranscript) -> Vec<Value> {
        Vec::new()
    }
}

/// Those who follow every board from threads of their own.
#[derive(Clone, Default)]
struct BoardListeners(Arc<Mutex<Vec<BoardListener>>>);

impl BoardListeners {
    fn tell(&self, project_id: &str, change: &TaskBoardChange) {
        let event = BoardChanged {
            project_id: project_id.to_owned(),
            change: change.change,
            ids: change.ids.clone(),
        };
        let listeners = lock(&self.0).clone();
        for listener in listeners {
            listener(&event);
        }
    }
}

impl BoardNews for BoardListeners {
    fn listen(&self, listener: BoardListener) {
        lock(&self.0).push(listener);
    }
}

/// This computer counts as one that no model runs on, so the settings offer none and nothing is downloaded.
struct NoModels;

impl EmbeddingModels for NoModels {
    fn is_supported(&self) -> bool {
        false
    }

    fn is_present(&self, _model: &EmbeddingModelDef) -> bool {
        false
    }

    fn download(&self, _: &'static EmbeddingModelDef, _: OnDownloadProgress) -> Later<Result<(), Caught>> {
        let error = CaughtError {
            name: Some("Error".to_owned()),
            message: "The core runs no embedding model yet".to_owned(),
            ..CaughtError::default()
        };
        Box::pin(async move { Err(Box::new(error)) })
    }
}

impl EmbedEngine for NoModels {
    fn attach(&self) {}

    fn set_on_records_embedded(&self, _listener: Arc<dyn Fn(&str) + Send + Sync>) {}

    fn mark_dirty(&self, _project_id: &str) {}

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        None
    }

    fn reconcile(&self) {}

    fn prewarm(&self) {}

    fn state(&self) -> EmbedEngineState {
        EmbedEngineState::default()
    }

    fn dispose(&self) {}
}

/// Tells every window.
struct GraphPushes(Pushes);

impl GraphWindows for GraphPushes {
    fn is_main_destroyed(&self) -> bool {
        false
    }

    fn changed(&self, project_id: &str) {
        self.0.send_on(ipc::KNOWLEDGE_GRAPH_CHANGED, &[json!(project_id)]);
    }

    fn build_progress(&self, project_id: &str, progress: &KnowledgeGraphBuildProgress) {
        let values = [json!(project_id), json!(progress)];
        self.0.send_on(ipc::KNOWLEDGE_GRAPH_BUILD_PROGRESS, &values);
    }

    fn answer_stream(&self, push: &KnowledgeGraphAnswerStreamPush) {
        self.0.send_on(ipc::KNOWLEDGE_GRAPH_ANSWER_STREAM, &[json!(push)]);
    }
}

/// A project's paths as its agents see them, for a crate that has a trait for them.
pub struct PathsOfAgents(host_paths::AgentPaths);

impl PathsOfAgents {
    pub fn new(path: &str, remote: Option<&ProjectRemote>, platform: Platform) -> Self {
        Self(host_paths::AgentPaths::for_project(path, remote, platform))
    }
}

impl AgentPaths for PathsOfAgents {
    fn location(&self) -> ValueLocation {
        self.0.location()
    }

    fn shell_folder(&self) -> &str {
        &self.0.shell_folder
    }

    fn project_folder(&self) -> &str {
        &self.0.project_folder
    }

    fn is_host_path(&self, candidate: &str) -> bool {
        self.0.is_host_path(candidate)
    }

    fn local_of_agent(&self, agent_path: &str) -> String {
        self.0.from_agent(agent_path)
    }
}
