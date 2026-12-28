//! Which agent answers, and the sessions that wait for a question. The cases are those of the original's
//! `knowledge-graph-answer-handler.test.ts`, `background-run-account.test.ts` and `answer-session-pool.test.ts`.

#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]
use std::io;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::agent::agent_detector::AgentInfo;
use kangentic_agent_common::agent::answer_run_directory::AnswerDirectories;
use kangentic_agent_common::agent::answer_session::stdin_json_session::AnswerSessionError;
use kangentic_agent_common::agent::answer_session::{AnswerSession, OnAnswerEvent};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_config::outside::Later;
use kangentic_retrieval_index::answer_run::{
    AnswerAgent, AnswerRequest, AnswerRun, AnswerRunFor, AnswerRuns, AnswerSearch,
    AnswerSessionInput, BackgroundRunAccount, NoAnswerRun,
};
use kangentic_retrieval_index::answer_session_pool::{
    AnswerSessionPool, PooledAnswerSession, RunDirectories, TempRunDirectories,
};
use kangentic_retrieval_index::app::{Caught, KnownProjects, SearchSettings};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::retrieval::answer_agent::AgentJob;
use kangentic_shared_types::{
    AgentCapabilities, AnswerCapabilities, AnswerSetupGap, AppConfig, Project,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;

const NO_CAPABILITIES: AnswerCapabilities = AnswerCapabilities {
    streaming: false,
    search: false,
    model: true,
    effort: false,
    default_effort: None,
};

#[derive(Clone)]
struct Agent {
    name: &'static str,
    can_answer: bool,
    capabilities: AnswerCapabilities,
    path: Option<&'static str>,
    reports: Value,
    /// The path it was looked for at, each time.
    asked: Arc<Mutex<Vec<Option<String>>>>,
}

impl Agent {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            can_answer: true,
            capabilities: NO_CAPABILITIES,
            path: Some("/mock/agent"),
            reports: json!({}),
            asked: Arc::default(),
        }
    }
}

impl AnswerAgent for Agent {
    fn name(&self) -> &str {
        self.name
    }

    fn display_name(&self) -> &'static str {
        "Claude Code"
    }

    fn supports_answer_from_context(&self) -> bool {
        self.can_answer
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        Some(&self.capabilities)
    }

    fn detect(&self, configured_path: Option<&str>) -> Later<AgentInfo> {
        self.asked
            .lock()
            .unwrap()
            .push(configured_path.map(str::to_owned));
        let path = self.path.map(str::to_owned);
        Box::pin(async move {
            AgentInfo {
                found: path.is_some(),
                path,
                ..AgentInfo::default()
            }
        })
    }

    fn discover_capabilities(&self, _: &str) -> Later<Option<AgentCapabilities>> {
        let reports = serde_json::from_value(self.reports.clone()).ok();
        Box::pin(async move { reports })
    }

    fn answer_from_context(&self, _: AnswerRequest) -> Later<Result<String, Caught>> {
        Box::pin(async { Ok("answer".to_owned()) })
    }

    fn open_answer_session(
        &self,
        _: AnswerSessionInput,
    ) -> Result<Option<Arc<dyn AnswerSession>>, Caught> {
        Ok(None)
    }
}

/// The settings of the app and of its one project.
struct Settings {
    app: AppConfig,
    project: AppConfig,
}

impl SearchSettings for Settings {
    fn app(&self) -> AppConfig {
        self.app.clone()
    }

    fn of_project(&self, project_path: &str) -> AppConfig {
        assert_eq!(project_path, "/mock/project");
        self.project.clone()
    }
}

struct OneProject;

impl KnownProjects for OneProject {
    fn list(&self) -> Result<Vec<Project>, Caught> {
        Ok(self.get("project-1")?.into_iter().collect())
    }

    fn get(&self, project_id: &str) -> Result<Option<Project>, Caught> {
        let project = json!({
            "id": "project-1", "name": "One", "path": "/mock/project", "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "group_id": null, "position": 0,
            "last_opened": "", "created_at": "",
        });
        Ok((project_id == "project-1").then(|| serde_json::from_value(project).unwrap()))
    }

    fn open_project_id(&self) -> Option<String> {
        None
    }
}

struct StoppedClock;

impl Clock for StoppedClock {
    fn now_ms(&self) -> i64 {
        0
    }
}

struct Asked {
    knowledge_graph: Value,
    agents: Vec<Agent>,
    /// The CLI paths the project sets.
    cli_paths: Value,
    search_is_up: bool,
    account: Option<&'static str>,
    job: AgentJob,
    project_id: &'static str,
}

impl Asked {
    fn new(knowledge_graph: Value, agents: Vec<Agent>) -> Self {
        Self {
            knowledge_graph,
            agents,
            cli_paths: json!({}),
            search_is_up: true,
            account: None,
            job: AgentJob::Answer,
            project_id: "project-1",
        }
    }

    async fn resolve(&self) -> Result<AnswerRun, NoAnswerRun> {
        let mut app = AppConfig {
            knowledge_graph: Some(serde_json::from_value(self.knowledge_graph.clone()).unwrap()),
            ..AppConfig::default()
        };
        app.agent.cli_paths =
            IndexMap::from([("claude".to_owned(), Some("/global/claude".to_owned()))]);
        let mut project = app.clone();
        project.agent.cli_paths = serde_json::from_value(self.cli_paths.clone()).unwrap();
        let agents: Vec<Arc<dyn AnswerAgent>> = self
            .agents
            .iter()
            .map(|agent| Arc::new(agent.clone()) as Arc<dyn AnswerAgent>)
            .collect();
        let (is_up, account) = (self.search_is_up, self.account);
        let folder = tempfile::tempdir().unwrap();
        let runs = AnswerRuns {
            agents: Arc::new(move || agents.clone()),
            settings: Arc::new(Settings { app, project }),
            projects: Arc::new(OneProject),
            search: Arc::new(move |project, chat| {
                is_up.then(|| AnswerSearch {
                    url: format!("http://127.0.0.1:4321/mcp/{project}/answer-{chat}"),
                    token: "token".to_owned(),
                })
            }),
            accounts: Arc::new(move |_, _| {
                let account = account.map(|id| BackgroundRunAccount {
                    id: id.to_owned(),
                    env: IndexMap::from([("HOME_OF".to_owned(), id.to_owned())]),
                });
                Box::pin(async move { account })
            }),
            directories: Arc::new(AnswerDirectories::new(
                Arc::new(SystemFiles),
                Arc::new(StoppedClock),
                Platform::current(),
                None,
                folder.path().to_string_lossy(),
            )),
        };
        let wanted = AnswerRunFor {
            home_project_id: self.project_id,
            chat_id: "chat-1",
            with_search: self.job == AgentJob::Answer,
            job: self.job,
        };
        runs.resolve(wanted).await.unwrap()
    }
}

async fn gap(knowledge_graph: Value, agents: Vec<Agent>) -> (Option<AnswerSetupGap>, String) {
    let missing = Asked::new(knowledge_graph, agents)
        .resolve()
        .await
        .err()
        .unwrap();
    (missing.setup(), missing.to_string())
}

#[tokio::test]
async fn runs_the_agent_and_the_model_of_settings_and_no_other() {
    let run = Asked::new(
        json!({ "agent": "codex", "model": "gpt-5.5" }),
        vec![Agent::new("claude"), Agent::new("codex")],
    );
    let run = run.resolve().await.ok().unwrap();
    assert_eq!(run.agent.name(), "codex");
    assert_eq!(run.model.as_deref(), Some("gpt-5.5"));

    let agent = (
        Some(AnswerSetupGap::Agent),
        "choose an agent in Settings > Knowledge Graph".to_owned(),
    );
    assert_eq!(gap(json!({}), vec![Agent::new("claude")]).await, agent);
    let aider = Agent {
        can_answer: false,
        ..Agent::new("aider")
    };
    let chosen = json!({ "agent": "aider", "model": "x" });
    assert_eq!(gap(chosen, vec![aider, Agent::new("claude")]).await, agent);
    let no_model = json!({ "agent": "claude", "model": null });
    let model = (
        Some(AnswerSetupGap::Model),
        "choose a model in Settings > Knowledge Graph".to_owned(),
    );
    assert_eq!(gap(no_model, vec![Agent::new("claude")]).await, model);
    let missing = Agent {
        path: None,
        ..Agent::new("claude")
    };
    let chosen = json!({ "agent": "claude", "model": "haiku" });
    assert_eq!(
        gap(chosen, vec![missing]).await,
        (None, "Claude Code CLI not found".to_owned())
    );
}

#[tokio::test]
async fn looks_for_the_cli_where_the_home_project_says() {
    let claude = Agent::new("claude");
    let mut asked = Asked::new(
        json!({ "agent": "claude", "model": "haiku" }),
        vec![claude.clone()],
    );
    asked.cli_paths = json!({ "claude": "/of/the/project" });
    assert!(asked.resolve().await.is_ok());
    asked.cli_paths = json!({});
    assert!(asked.resolve().await.is_ok());
    // The app's own path counts only for a project nobody knows.
    asked.project_id = "gone";
    assert!(asked.resolve().await.is_ok());
    let looked: Vec<Option<String>> = claude.asked.lock().unwrap().clone();
    assert_eq!(
        looked,
        [
            Some("/of/the/project".to_owned()),
            None,
            Some("/global/claude".to_owned())
        ]
    );
}

#[tokio::test]
async fn passes_an_effort_only_when_the_cli_lists_it() {
    let effort = async |reports: Value, model: &str, effort: Value, job: AgentJob| {
        let grok = Agent {
            capabilities: AnswerCapabilities {
                effort: true,
                default_effort: Some("low".to_owned()),
                ..NO_CAPABILITIES
            },
            reports,
            ..Agent::new("grok")
        };
        let mut asked = Asked::new(
            json!({ "agent": "grok", "model": model, "effort": effort }),
            vec![grok],
        );
        asked.job = job;
        asked.resolve().await.ok().unwrap().effort
    };
    let levels = json!({ "effortLevels": ["low", "medium", "high"] });
    let answer = AgentJob::Answer;
    let low = Some("low".to_owned());
    assert_eq!(
        effort(levels.clone(), "m", json!("high"), answer).await,
        Some("high".to_owned())
    );
    assert_eq!(effort(levels.clone(), "m", json!(null), answer).await, low);
    assert_eq!(effort(levels.clone(), "m", json!("max"), answer).await, low);
    assert_eq!(
        effort(levels, "m", json!("high"), AgentJob::Summary).await,
        low
    );
    let others = json!({ "effortLevels": ["medium", "high"] });
    assert_eq!(effort(others, "m", json!("max"), answer).await, None);

    let by_model =
        json!({ "effortLevels": [], "effortLevelsByModel": { "model-a": ["high", "max"] } });
    assert_eq!(
        effort(by_model.clone(), "model-a", json!("max"), answer).await,
        Some("max".to_owned())
    );
    assert_eq!(
        effort(by_model.clone(), "model-b", json!("max"), answer).await,
        None
    );
    assert_eq!(effort(by_model, "model-a", json!(null), answer).await, None);

    // An agent that takes no effort gets none, also when Settings names one.
    let claude = Agent {
        reports: json!({ "effortLevels": ["low"] }),
        ..Agent::new("claude")
    };
    let chosen = json!({ "agent": "claude", "model": "haiku", "effort": "low" });
    let run = Asked::new(chosen, vec![claude])
        .resolve()
        .await
        .ok()
        .unwrap();
    assert_eq!(run.effort, None);
}

#[tokio::test]
async fn offers_the_search_only_to_an_agent_that_can_use_it() {
    let chosen = json!({ "agent": "claude", "model": "haiku" });
    let searches = Agent {
        capabilities: AnswerCapabilities {
            search: true,
            ..NO_CAPABILITIES
        },
        ..Agent::new("claude")
    };
    let mut asked = Asked::new(chosen.clone(), vec![searches]);
    let run = asked.resolve().await.ok().unwrap();
    let url = "http://127.0.0.1:4321/mcp/project-1/answer-chat-1";
    assert_eq!(run.search.map(|search| search.url).as_deref(), Some(url));
    assert_eq!(
        run.session_key,
        format!(r#"["claude","/mock/agent","haiku",null,"{url}",null]"#)
    );
    asked.search_is_up = false;
    assert_eq!(asked.resolve().await.ok().unwrap().search, None);
    asked.search_is_up = true;
    asked.job = AgentJob::Summary;
    assert_eq!(asked.resolve().await.ok().unwrap().search, None);
    let run = Asked::new(chosen, vec![Agent::new("claude")])
        .resolve()
        .await;
    assert_eq!(run.ok().unwrap().search, None);
}

#[tokio::test]
async fn another_account_is_another_session() {
    let mut asked = Asked::new(
        json!({ "agent": "claude", "model": "small" }),
        vec![Agent::new("claude")],
    );
    let own_login = asked.resolve().await.ok().unwrap();
    asked.account = Some("account-1");
    let first = asked.resolve().await.ok().unwrap();
    let again = asked.resolve().await.ok().unwrap();
    asked.account = Some("account-2");
    let second = asked.resolve().await.ok().unwrap();
    assert_eq!(first.session_key, again.session_key);
    assert_ne!(first.session_key, second.session_key);
    assert_ne!(first.session_key, own_login.session_key);

    let request = first.request("Q".to_owned(), "/run".to_owned());
    assert_eq!(request.account_env.unwrap()["HOME_OF"], "account-1");
    assert_eq!(request.cwd, first.answer_home);
    let input = own_login.session_input("/run".to_owned());
    assert_eq!(
        (input.account_env, input.run_directory.as_str()),
        (None, "/run")
    );
}

// The sessions that wait.

struct FakeSession {
    alive: AtomicBool,
    /// How long it takes to say whether it lives.
    says_after: Mutex<Duration>,
    busy: AtomicBool,
    disposed: AtomicUsize,
    exit: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    exited: SharedAnswer<()>,
}

impl FakeSession {
    fn new() -> Self {
        let (exit, exited) = tokio::sync::oneshot::channel();
        Self {
            alive: AtomicBool::new(true),
            says_after: Mutex::default(),
            busy: AtomicBool::new(false),
            disposed: AtomicUsize::new(0),
            exit: Mutex::new(Some(exit)),
            exited: exited.map(|_| ()).boxed().shared(),
        }
    }

    fn disposed(&self) -> usize {
        self.disposed.load(Ordering::SeqCst)
    }
}

impl AnswerSession for FakeSession {
    fn ready(&self) -> SharedAnswer<Result<(), NodeError>> {
        std::future::ready(Ok(())).boxed().shared()
    }

    fn exited(&self) -> SharedAnswer<()> {
        self.exited.clone()
    }

    fn is_alive(&self) -> bool {
        std::thread::sleep(*self.says_after.lock().unwrap());
        self.alive.load(Ordering::SeqCst)
    }

    fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    fn ask(
        &self,
        _: &str,
        _: Option<OnAnswerEvent>,
    ) -> BoxFuture<'static, Result<String, AnswerSessionError>> {
        std::future::ready(Ok("answer".to_owned())).boxed()
    }

    fn dispose(&self) {
        self.disposed.fetch_add(1, Ordering::SeqCst);
        self.alive.store(false, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Directories {
    made: AtomicUsize,
    removed: Mutex<Vec<String>>,
    sweeps: AtomicUsize,
}

impl RunDirectories for Directories {
    fn make(&self) -> io::Result<String> {
        Ok(format!(
            "dir-{}",
            self.made.fetch_add(1, Ordering::SeqCst) + 1
        ))
    }

    fn remove(&self, directory: &str) {
        self.removed.lock().unwrap().push(directory.to_owned());
    }

    fn sweep_stale(&self) -> Later<()> {
        self.sweeps.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }
}

struct Pool {
    pool: AnswerSessionPool<&'static str>,
    directories: Arc<Directories>,
    sessions: Mutex<Vec<Arc<FakeSession>>>,
}

type Pooled = Arc<PooledAnswerSession<&'static str>>;

impl Pool {
    fn new(idle: Duration, max_sessions: usize) -> Self {
        let directories = Arc::new(Directories::default());
        Self {
            pool: AnswerSessionPool::with_limits(
                directories.clone(),
                Handle::current(),
                idle,
                NonZeroUsize::new(max_sessions).unwrap(),
            ),
            directories,
            sessions: Mutex::default(),
        }
    }

    fn take(&self, chat: &str, key: &str) -> Pooled {
        self.take_since(chat, key, None).unwrap()
    }

    fn take_since(&self, chat: &str, key: &str, generation: Option<u64>) -> Option<Pooled> {
        let open = |_: &str| {
            let session = Arc::new(FakeSession::new());
            self.sessions.lock().unwrap().push(session.clone());
            Ok(Some(session as Arc<dyn AnswerSession>))
        };
        self.pool.take(chat, key, generation, open).unwrap()
    }

    fn session(&self, index: usize) -> Arc<FakeSession> {
        self.sessions.lock().unwrap()[index].clone()
    }

    fn opened(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    fn removed(&self) -> Vec<String> {
        self.directories.removed.lock().unwrap().clone()
    }
}

/// `answer-run-directory.ts` gives the start of the name, and the sweep looks for it.
#[tokio::test]
async fn makes_and_removes_the_folder_of_a_session() {
    let root = tempfile::tempdir().unwrap();
    let temp_directory = root.path().to_string_lossy().into_owned();
    let platform = Platform::current();
    let directories = TempRunDirectories {
        files: Arc::new(SystemFiles),
        directories: Arc::new(AnswerDirectories::new(
            Arc::new(SystemFiles),
            Arc::new(StoppedClock),
            platform,
            None,
            temp_directory.clone(),
        )),
        platform,
        temp_directory,
    };
    let made = [directories.make().unwrap(), directories.make().unwrap()].map(PathBuf::from);
    assert_ne!(made[0], made[1]);
    for folder in &made {
        let name = folder.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("kangentic-answer-"), "{name}");
        assert_eq!(folder.parent(), Some(root.path()));
        std::fs::write(folder.join("token"), "secret").unwrap();
    }
    directories.remove(made[0].to_str().unwrap());
    // It is not there any more, and that is no failure.
    directories.remove(made[0].to_str().unwrap());
    // The clock stands before the folder was made, so it is not old yet.
    directories.sweep_stale().await;
    assert_eq!(made.map(|folder| folder.exists()), [false, true]);
}

const MINUTE: Duration = Duration::from_secs(60);

#[tokio::test]
async fn a_chat_keeps_its_session_and_what_it_was_told() {
    let pool = Pool::new(MINUTE, 4);
    let first = pool.take("chat-1", "key-a");
    *first.primed.lock().unwrap() = Some("T");
    let again = pool.take("chat-1", "key-a");
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(*again.primed.lock().unwrap(), Some("T"));
    assert_eq!(pool.opened(), 1);
    assert!(!Arc::ptr_eq(&first, &pool.take("chat-2", "key-a")));
    assert_eq!(pool.pool.len(), 2);
    assert_eq!(pool.directories.sweeps.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn another_key_replaces_a_session_and_its_folder_goes_twice() {
    let pool = Pool::new(MINUTE, 4);
    let stale = pool.take("chat-1", "key-a");
    let replacement = pool.take("chat-1", "key-b");
    assert_eq!(pool.session(0).disposed(), 1);
    assert!(replacement.primed.lock().unwrap().is_none());
    assert_eq!(pool.removed(), ["dir-1"]);
    pool.session(0)
        .exit
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .send(())
        .unwrap();
    while pool.removed().len() < 2 {
        tokio::task::yield_now().await;
    }
    assert_eq!(pool.removed(), ["dir-1", "dir-1"]);

    // An old handle does not end the session that took its place.
    pool.pool.discard(&stale);
    assert_eq!(pool.session(1).disposed(), 0);
    assert_eq!(pool.pool.len(), 1);
}

#[tokio::test]
async fn replaces_a_session_that_is_dead_or_still_answering() {
    let pool = Pool::new(MINUTE, 4);
    pool.take("chat-1", "key");
    pool.session(0).alive.store(false, Ordering::SeqCst);
    pool.take("chat-1", "key");
    pool.session(1).busy.store(true, Ordering::SeqCst);
    pool.take("chat-1", "key");
    assert_eq!(pool.opened(), 3);
    assert_eq!(pool.session(1).disposed(), 1);
}

#[tokio::test]
async fn leaves_no_folder_without_a_session() {
    let pool = Pool::new(MINUTE, 4);
    let none = pool.pool.take("chat-1", "key", None, |_| Ok(None)).unwrap();
    assert!(none.is_none());
    assert_eq!(pool.removed(), ["dir-1"]);
    let failed = pool.pool.take("chat-1", "key", None, |_| {
        Err(Box::new(CaughtError {
            message: "no CLI".to_owned(),
            ..CaughtError::default()
        }))
    });
    assert_eq!(failed.err().unwrap().message, "no CLI");
    assert_eq!(pool.removed(), ["dir-1", "dir-2"]);
    assert!(pool.pool.is_empty());
}

#[tokio::test(start_paused = true)]
async fn ends_a_session_nobody_asks() {
    let pool = Pool::new(Duration::from_secs(10), 4);
    let pooled = pool.take("chat-1", "key");
    tokio::time::sleep(Duration::from_secs(8)).await;
    pool.pool.touch(&pooled);
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert_eq!(pool.session(0).disposed(), 0);
    tokio::time::sleep(Duration::from_millis(2_001)).await;
    assert_eq!(pool.session(0).disposed(), 1);
    assert!(pool.pool.is_empty());
}

/// Its time runs out while the question is handed over, on another thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keeps_a_session_whose_question_came_just_in_time() {
    let idle = Duration::from_secs(1);
    let pool = Pool::new(idle, 4);
    pool.take("chat-1", "key");
    *pool.session(0).says_after.lock().unwrap() = idle * 3 / 2;
    pool.take("chat-1", "key");
    tokio::time::sleep(idle / 5).await;
    assert_eq!((pool.opened(), pool.session(0).disposed()), (1, 0));
    assert_eq!(pool.pool.len(), 1);
}

#[tokio::test]
async fn ends_with_the_chat_with_a_failed_answer_and_with_the_app() {
    let pool = Pool::new(MINUTE, 4);
    pool.take("chat-1", "key");
    pool.pool.end("chat-1");
    let failed = pool.take("chat-2", "key");
    pool.pool.discard(&failed);
    pool.take("chat-3", "key");
    pool.take("chat-4", "key");
    pool.pool.dispose_all();
    let disposed: Vec<usize> = (0..4).map(|index| pool.session(index).disposed()).collect();
    assert_eq!(disposed, [1, 1, 1, 1]);
    assert!(pool.pool.is_empty());
}

#[tokio::test]
async fn keeps_no_more_sessions_than_it_may() {
    let directories = Arc::new(Directories::default());
    let one = AnswerSessionPool::<()>::new(directories, Handle::current());
    let session = Arc::new(FakeSession::new());
    let first = session.clone();
    one.take("chat-1", "key", None, |_| Ok(Some(first)))
        .unwrap();
    one.take("chat-2", "key", None, |_| {
        Ok(Some(Arc::new(FakeSession::new())))
    })
    .unwrap();
    assert_eq!((session.disposed(), one.len()), (1, 1));

    // The one used longest ago goes.
    let pool = Pool::new(MINUTE, 2);
    pool.take("chat-1", "key");
    pool.take("chat-2", "key");
    pool.take("chat-1", "key");
    pool.take("chat-3", "key");
    assert_eq!(
        (pool.session(0).disposed(), pool.session(1).disposed()),
        (0, 1)
    );
}

#[tokio::test]
async fn opens_nothing_for_a_chat_that_ended_meanwhile() {
    let pool = Pool::new(MINUTE, 4);
    let generation = pool.pool.end_generation("chat-1");
    pool.pool.end("chat-1");
    assert!(pool.take_since("chat-1", "key", Some(generation)).is_none());
    assert_eq!(pool.opened(), 0);
    let generation = pool.pool.end_generation("chat-1");
    assert!(pool.take_since("chat-1", "key", Some(generation)).is_some());
}
