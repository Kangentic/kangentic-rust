//! The search and the Knowledge Graph: the worker that keeps the index, the service that says what it reads, and the
//! messages that ask them.
//!
//! The index is read and written by a process of its own, and a second one holds the model of the search by meaning
//! (`workers.rs`). Each starts with the first thing it is asked. A model is downloaded when a person turns that search
//! on.

use std::io;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::{Clock as _, SystemClock};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_agent_mcp_http::answer_searches::AnswerSearches;
use kangentic_agent_mcp_http::search_tools::SearchTools;
use kangentic_analytics::analytics::handled_report::{ChokepointDetails, ChokepointReporter};
use kangentic_analytics::analytics::usage::FirstRunAfterUpdate;
use kangentic_config::config::AppPaths;
use kangentic_config::config::platform_name;
use kangentic_config::outside::{Later, caught_error};
use kangentic_database::SystemStamps;
use kangentic_diagnostics::event_loop_lag::LagMonitor;
use kangentic_git_worktrees::search_core::SearchParts;
use kangentic_git_worktrees::worktree_list::AgentPaths;
use kangentic_ipc_helpers::app::HANDLER_STEP;
use kangentic_ipc_helpers::task_write_announce::TaskBoardChange;
use kangentic_ipc_task_handlers::search::{
    AnswerSessions, AppAnswerers, GraphWindows, ReportStep, SearchMessageParts, SearchMessages,
};
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_remote_hosts::host_paths;
use kangentic_retrieval_embedder::code::BranchCodeStatus;
use kangentic_retrieval_embedder::embedder::ModelsOnDisk;
use kangentic_retrieval_embedder::embedder::WorkerEmbedStore;
use kangentic_retrieval_embedder::embedder::{CentralEmbedEngine, EmbedEngineParts, EmbedPacing};
use kangentic_retrieval_embedder::embedder::{EmbedClientParts, EmbedClients};
use kangentic_retrieval_embedder::summary::pass::summary_passes;
use kangentic_retrieval_embedder::summary::pass_store::WorkerSummaryStore;
use kangentic_retrieval_embedder::summary::scheduler::{
    RuntimeTimers, SummarySchedulerParts, create_summary_scheduler,
};
use kangentic_retrieval_index::answer_run::AnswerRuns;
use kangentic_retrieval_index::answer_session_pool::TempRunDirectories;
use kangentic_retrieval_index::app::KnownProjects;
use kangentic_retrieval_index::branch_git::BranchGit;
use kangentic_retrieval_index::checkpoint_driver::CheckpointDriver;
use kangentic_retrieval_index::graph_facade::GraphService;
use kangentic_retrieval_index::retrieval_client::{
    RetrievalApp, RetrievalClient, RetrievalClientParts, retrieval_policy_options,
};
use kangentic_retrieval_index::retrieval_queries::RetrievalQueries;
use kangentic_retrieval_index::retrieval_service::{
    BoardListener, BoardNews, RetrievalService, RetrievalServiceParts,
};
use kangentic_retrieval_worker::agents::WorkerAgents;
use kangentic_retrieval_worker::worker::checkpoints::is_checkpoint_hold_line;
use kangentic_shared_types::{
    KnowledgeGraphAnswerStreamPush, KnowledgeGraphBuildProgress, Number, ProjectRemote,
    ValueLocation, ipc,
};
use kangentic_transcription::models::{Downloader, NodeHttp, SystemDisk};
use kangentic_transition_engine::session_paths::session_output_paths;
use serde_json::json;

use super::workers::Workers;
use crate::agent::agents::AgentSide;
use crate::agent::starting::Starting;
use crate::desk::Desk;
use crate::git::GitSide;
use crate::ipc::background_answers::AnswersOfSearch;
use crate::outside::{Log, SilentTelemetry};
use crate::pushes::Pushes;
use crate::reports;
use crate::shared::{OnTheDesk, Shared};
use crate::shipped::{SEARCH_FOLDER, libraries, node_processor};
use crate::window::window_link::WindowLink;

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
    /// Has the search by meaning, for all who write to the index.
    pub engine: Arc<CentralEmbedEngine>,
    /// The agents that wait with a question's context already read. The end stops them.
    pub sessions: Arc<AnswerSessions>,
    wait: Arc<dyn Fn() + Send + Sync>,
    /// Has the worker copy the write-ahead log.
    _checkpoints: CheckpointDriver,
}

impl SearchSide {
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        starting: &Starting,
        (git, agents): (&GitSide, &AgentSide),
        answers: AnswersOfSearch,
    ) -> io::Result<Self> {
        let platform = Platform::current();
        let runtime = desk.runtime.clone();
        let paths = desk.databases.paths();
        let workers = Workers::new(desk, starting)?;
        let client = RetrievalClient::new(
            RetrievalClientParts {
                launcher: workers.search,
                wait_before: {
                    let homes = agents.homes.clone();
                    Arc::new(move || {
                        let homes = homes.clone();
                        let is_waited_for = !homes.are_settled();
                        is_waited_for.then(|| -> Later<()> {
                            Box::pin(async move { homes.settled().await })
                        })
                    })
                },
                restart_policy: UtilityRestartPolicy::new(
                    retrieval_policy_options(),
                    Arc::new(SilentTelemetry),
                    Arc::clone(&desk.crashes),
                ),
                clock: Arc::new(SystemClock),
                reports: Arc::new(Log),
                app: Arc::new(AroundTheWorker(shared.desktop.link.clone())),
                projects_dir: paths.projects_dir().display().to_string(),
                home_directory: starting.agents.home.clone(),
                platform,
                is_packaged: !cfg!(debug_assertions),
                is_checkpoint_hold_line,
            },
            runtime.clone(),
        );
        let databases = Arc::clone(&desk.databases);
        client.set_write_lock_probe(Some(Arc::new(move || {
            databases
                .another_connection_holds_write_lock()
                .map_err(|error| Box::new(caught_error(&error)))
        })));
        let calls = Arc::new(client.clone());
        let checkpoints = CheckpointDriver::attach(
            calls.clone(),
            &client,
            Arc::clone(&desk.databases) as _,
            runtime.clone(),
        );
        let graph = Arc::new(GraphService::new(calls.clone(), &client, runtime.clone()));
        // The port counts no use of anything.
        let queries = RetrievalQueries::new(calls.clone(), Arc::new(|| {}));
        let projects: Arc<dyn KnownProjects> = Arc::new(shared.projects.clone());
        let settings = Arc::new(desk.configs.clone());
        let answer_runs = AnswerRuns {
            agents: answers.agents,
            settings: settings.clone(),
            projects: Arc::clone(&projects),
            search: answers.search,
            accounts: answers.accounts,
            directories: Arc::clone(&agents.answers),
        };
        let news = BoardListeners::default();
        let listeners = news.clone();
        shared
            .board
            .listen(move |project_id, change| listeners.tell(project_id, change));
        let branch_git = Arc::new(BranchGit::new(Arc::clone(&git.off_main)));
        let of_branches = shared.settings.clone();
        let models = models(paths);
        let clients = EmbedClients::new(EmbedClientParts {
            launcher: workers.embed,
            telemetry: Arc::new(SilentTelemetry),
            crash_run: Arc::clone(&desk.crashes),
            clock: Arc::new(SystemClock),
            memory: Arc::new(SystemProcesses),
            reports: Arc::new(Log),
            models_dir: paths.embedding_models_dir(),
            // Without the library this computer is not supported, so nobody asks for a client.
            library_dir: libraries(SEARCH_FOLDER)?.unwrap_or_default(),
            home_directory: starting.agents.home.clone(),
            platform,
            is_packaged: !cfg!(debug_assertions),
        });
        let engine = {
            let _inside = runtime.enter();
            Arc::new(CentralEmbedEngine::new(EmbedEngineParts {
                settings: settings.clone(),
                projects: Arc::clone(&projects),
                models: models.clone(),
                store: Arc::new(WorkerEmbedStore(calls.clone())),
                create_client: Box::new(move |model, acceleration| {
                    Arc::new(clients.client(model, acceleration))
                }),
                pacing: EmbedPacing::default(),
            }))
        };
        let index = RetrievalService::new(
            RetrievalServiceParts {
                calls: calls.clone(),
                events: calls.clone(),
                graph: Arc::clone(&graph),
                queries: queries.clone(),
                settings: settings.clone(),
                projects: Arc::clone(&projects),
                sessions: Arc::clone(&shared.agents.indexed),
                board: Arc::new(news),
                remote_agents: Arc::new(WorkerAgents {
                    registry: agents.registry.clone(),
                    places: agents.targets.clone(),
                }),
                embed_engine: engine.clone(),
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
                record_call: answers.record_call,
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
            events_path_of: Arc::new(move |folder| {
                session_output_paths(platform, folder).events_output_path
            }),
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
        let sessions = Arc::new(AnswerSessions::new(Arc::new(chats), runtime));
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
            sessions: Arc::clone(&sessions),
            traces: tools.answers.clone(),
            windows: Arc::new(GraphPushes(desk.pushes.clone())),
            report: report_step(),
            now_ms: Arc::new(|| Number::from(SystemClock.now_ms())),
            background: Rc::new(OnTheDesk),
        });
        Ok(Self {
            calls: client,
            index,
            messages: Rc::new(messages),
            tools,
            engine,
            sessions,
            wait: workers.wait,
            _checkpoints: checkpoints,
        })
    }

    /// Ends the worker and waits until it has closed its databases.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (index, calls) = (Arc::clone(&self.index), self.calls.clone());
        let wait = Arc::clone(&self.wait);
        move || {
            index.dispose();
            calls.dispose();
            wait();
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

/// The models of the folder of the app's own, and where they are downloaded from.
fn models(paths: &AppPaths) -> Arc<ModelsOnDisk> {
    let disk = Arc::new(SystemDisk);
    let downloader = Downloader::new(disk.clone(), Arc::new(NodeHttp::default()));
    Arc::new(ModelsOnDisk::new(
        disk,
        downloader,
        paths.embedding_models_dir(),
        platform_name(),
        node_processor(std::env::consts::ARCH),
    ))
}

/// The app around the worker with the index.
pub struct AroundTheWorker(pub WindowLink);

impl RetrievalApp for AroundTheWorker {
    /// `app_focused`: whether any window of the app has the keyboard.
    fn is_unfocused(&self) -> bool {
        !self.0.is_any_focused()
    }

    fn may_be_descheduled(&self) -> bool {
        false
    }

    fn note_app_nap_failure(&self) {
        reports::note_app_nap_failure();
    }

    fn first_run_after_update(&self) -> FirstRunAfterUpdate {
        FirstRunAfterUpdate::Unknown
    }

    fn record_sync_span(&self, label: &str, ms: f64) {
        LagMonitor::global().record_relayed_sync_span(label, ms);
    }

    /// A report of a busy database says how long it was.
    fn record_write_hold(&self, held_ms: f64) {
        if let Some(reports) = reports::here() {
            reports.write_holds.record(held_ms, SystemClock.now_ms());
        }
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

/// Tells every window.
struct GraphPushes(Pushes);

impl GraphWindows for GraphPushes {
    fn is_main_destroyed(&self) -> bool {
        false
    }

    fn changed(&self, project_id: &str) {
        self.0
            .send_on(ipc::KNOWLEDGE_GRAPH_CHANGED, &[json!(project_id)]);
    }

    fn build_progress(&self, project_id: &str, progress: &KnowledgeGraphBuildProgress) {
        let values = [json!(project_id), json!(progress)];
        self.0.send_on(ipc::KNOWLEDGE_GRAPH_BUILD_PROGRESS, &values);
    }

    fn answer_stream(&self, push: &KnowledgeGraphAnswerStreamPush) {
        self.0
            .send_on(ipc::KNOWLEDGE_GRAPH_ANSWER_STREAM, &[json!(push)]);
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

#[cfg(test)]
mod tests {
    use kangentic_core_link::{Role, Services, Update, Window, claim};
    use kangentic_run_guard::RunGuard;

    use super::*;
    use crate::messages::AppPushes;

    #[test]
    fn a_path_that_an_agent_names_on_a_host_is_found_on_this_computer() {
        let remote = ProjectRemote {
            host_id: "h".to_owned(),
            path: "/srv/app".to_owned(),
        };
        let here = "/home/dev/app";
        let on_host = PathsOfAgents::new(here, Some(&remote), Platform::Linux);
        let local = PathsOfAgents::new(here, None, Platform::Linux);
        let (inside, outside) = ("/srv/app/src/a.rs", "/srv/apple/a.rs");
        assert!(on_host.is_host_path(inside) && !on_host.is_host_path(outside));
        assert_eq!(on_host.local_of_agent(inside), "/home/dev/app/src/a.rs");
        assert_eq!(on_host.local_of_agent(outside), outside);
        assert!(!local.is_host_path(inside));
        assert_eq!(local.local_of_agent(inside), inside);
    }

    #[test]
    fn a_failure_is_reported_with_its_step_and_without_its_words() {
        let error = kangentic_analytics::analytics::caught::Caught::named("Error", "it broke");
        let report = || report_step()(&error, &[("step", "answer")]);
        let line = crate::log::tests::logged(report);
        // The words of the error stay here, because they can name a file of the user.
        let has = |words| line.contains(words);
        assert!(has("\"step\": \"answer\"") && !has("it broke"), "{line}");
    }

    /// Another project's map would show this one's progress.
    // runs-here: the window is a connection of this test
    #[tokio::test]
    async fn the_progress_of_a_map_reaches_the_windows_with_its_project() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let pushes = Pushes::default();
        let mut services = Services::new();
        services.share(pushes.state()).unwrap();
        let claim = claim(&guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));
        let window = Window::connect(&guard, Role::Core).await.unwrap();
        let mut follower = window.follow::<AppPushes>().await.unwrap();
        follower.next().await.unwrap();

        let progress = json!({ "pass": 1, "stage": "placing", "percent": 40 });
        let made = serde_json::from_value(progress.clone()).unwrap();
        GraphPushes(pushes).build_progress("p", &made);
        let Update::Change { change, .. } = follower.next().await.unwrap() else {
            panic!("nothing was missed");
        };
        assert_eq!(change.channel, ipc::KNOWLEDGE_GRAPH_BUILD_PROGRESS);
        let expected = json!({ "projectId": "p", "progress": progress });
        assert_eq!(change.params, expected);
    }
}
