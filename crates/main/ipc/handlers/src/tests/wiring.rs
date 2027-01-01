//! `fixtures/record/wiring.ts`

use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::AnalyticsFeature;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_config::config::{Values as SettingValues, app_config};
use kangentic_db_repositories::{CappedColumnTask, CommandTerminalHistoryRow, RepositoryError};
use kangentic_ipc_task_handlers::projects::ShownProject;
use kangentic_ipc_task_lifecycle::app::ToolServer;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::ReapOptions;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::ReapCaller;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_background_session::EndedCommandTerminals;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_browser::TerminalStarts;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_history::TerminalHistoryApp;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_leftovers::{
    CommandTerminalLeftovers, LaterReapOutcome, LeftoverApp, ReapAttempt, ReapReportHold,
    RespawnOutcome,
};
use kangentic_ipc_task_lifecycle::tasks::task_windows::PopOutWindows;
use kangentic_pty_sessions::events::{Events, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::EarlierRuns;
use kangentic_pty_sessions::queue::{GatedInput, QueueGate};
use kangentic_shared_types::{
    AppConfig, CommandTerminalHistorySearchResult, NotificationInput, Number, Project, Session,
    Task, TaskDetailHost, TaskDetailOwner, ipc,
};
use kangentic_task_detail::{DetailOwnerRegistry, OwnedDetail};
use kangentic_transition_engine::spawn::column_capacity::ColumnHolder;
use kangentic_usage_stats::ToolCallTotals;
use kangentic_workflows::agent::agent_app::{Background, McpConnection, Settings};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::ask::{One, ask};
use super::bench::{Answer, Bench, Values, replay};
use super::command_terminals::terminal_world::{FakeAgents, FakeSettings, place_name};
use super::world::{FakeApp, World};
use crate::app::{Failure, OpenProject, Windows};
use crate::notifications::desktop_notifier::NoticeApp;
use crate::register_all::answers::{
    ClosedProjects, HistoryAnswers, HistoryPlaces, LeftoverAnswers, NoticeAnswers, NoticeSources,
    OpenRecords, OpenTaskWindows, TaskReaps, TerminalIndex, TerminalReaps, TerminalTags,
    connect_hosts, hosts_changed, name_rate_limit, naming_project_path, priority_levels,
};
use crate::register_all::ipc_context::{AppWindow, IpcContext, Registration};
use crate::register_all::listeners::{
    BootSettle, HostLosses, HostRecovery, LostToHost, RemoteRows, RemoteTerminalRows,
    count_starting_agents,
};
use crate::register_all::messages as handlers;
use crate::register_all::renderer_reports::{
    UsageCounts, track_feature_used, track_renderer_error,
};
use crate::register_all::send_to_renderer::Renderer;
use crate::register_all::{AppParts, Step, start_all};
use crate::tasks::task_detail_ownership::{DetailPages, TaskDetails};

type Later<Done> = LocalBoxFuture<'static, Result<Done, Failure>>;

/// Every part of the app that the wiring asks.
#[derive(Clone)]
struct Parts(Rc<FakeApp>);

impl Parts {
    /// `ConfigManager.load`
    fn config(&self) -> SettingValues {
        let Value::Object(mut config) = json!(AppConfig::default()) else {
            unreachable!()
        };
        let changes: Option<Map<String, Value>> = self.0.quiet("config", "");
        config.extend(changes.unwrap_or_default());
        config
    }
}

impl Settings for Parts {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        unreachable!()
    }

    fn global(&self) -> Rc<AppConfig> {
        Rc::new(app_config(&self.config()))
    }

    fn default_base_branch(&self, _: &str) -> String {
        unreachable!()
    }
}

struct Window(String, Rc<FakeApp>, bool);

impl Renderer for Window {
    fn is_destroyed(&self) -> bool {
        self.2
    }

    fn send(&self, channel: &str, values: &[Value]) -> Result<(), Failure> {
        let event = [json!("send"), json!(self.0), json!(channel)].into_iter();
        self.1
            .bench
            .log(event.chain(values.iter().cloned()).collect());
        Ok(())
    }
}

impl AppWindow for Window {
    fn is_focused(&self) -> bool {
        self.1.quiet("focused", "").unwrap_or_default()
    }

    fn flash_frame(&self) {
        self.1.bench.log(json!(["flash", self.0, true]));
    }
}

/// A server for the agents' tools that says its name.
struct Server(String);

impl ToolServer for Server {
    fn connection(&self, _: &str) -> Option<McpConnection> {
        Some(McpConnection {
            url: self.0.clone(),
            token: kangentic_shared_types::Secret(String::new()),
        })
    }
}

struct Starting<'a> {
    parts: &'a Parts,
    context: &'a Rc<IpcContext>,
    /// `start` leaves out what the first recording has.
    is_quiet: bool,
}

impl AppParts for Starting<'_> {
    fn settings(&self) -> AppConfig {
        if self.is_quiet {
            self.parts.0.bench.log(json!(["effective-config", null]));
        }
        app_config(&self.parts.config())
    }

    fn start(&self, step: Step) {
        let event = match step {
            Step::ConnectHosts => {
                let app = Rc::clone(&self.parts.0);
                let connecting = async move {
                    let connecting =
                        async { app.later("connect-hosts", json!([])).await.map(drop) };
                    connect_hosts(connecting, &*app).await;
                };
                return self.parts.0.bench.spawn(Box::pin(connecting));
            }
            Step::PhoneLinkMade { relay_url } => {
                json!(["phone-link-made", { "enabled": false, "relayUrl": relay_url }])
            }
            Step::PhoneLinkContext => json!(["phone-link-context", self.context.id()]),
            Step::SessionCap(cap) => json!(["session-cap", cap]),
            Step::PhoneLink {
                is_enabled,
                relay_url,
            } => json!(["phone-link", { "enabled": is_enabled, "relayUrl": relay_url }]),
            step => {
                // `TaskCrud` is `task-crud` in the recording.
                let mut name = String::new();
                for character in format!("{step:?}").chars() {
                    if character.is_ascii_uppercase() && !name.is_empty() {
                        name.push('-');
                    }
                    name.push(character.to_ascii_lowercase());
                }
                json!([name])
            }
        };
        if !self.is_quiet {
            self.parts.0.bench.log(event);
        }
    }
}

struct Boot(Rc<FakeApp>, RefCell<Option<oneshot::Receiver<()>>>);

impl BootSettle for Boot {
    fn note_agent_starting(&self) {
        self.0.bench.log(json!(["agent-starting"]));
    }

    fn settled(&self) -> LocalBoxFuture<'static, ()> {
        let settled = self.1.take().unwrap();
        Box::pin(async move { settled.await.unwrap_or_default() })
    }
}

/// A database that fails with these words.
fn locked(error: &Failure) -> RepositoryError {
    let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_LOCKED);
    rusqlite::Error::SqliteFailure(code, Some(error.to_string())).into()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capped {
    task_id: String,
    swimlane_id: String,
    swimlane_name: String,
    max_agents: Number,
    position: Number,
}

impl OpenRecords for Parts {
    fn is_open(&self, project_id: &str) -> bool {
        self.0.quiet("open", project_id).unwrap_or_default()
    }

    fn earlier_tool_totals(
        &self,
        session: &Session,
        isolated_swimlane_id: Option<&str>,
    ) -> Result<Option<ToolCallTotals>, RepositoryError> {
        if !self.is_open(&session.project_id) {
            return Ok(None);
        }
        let question = json!([
            session.project_id,
            session.task_id,
            isolated_swimlane_id,
            session.id
        ]);
        let totals = self.0.ask("earlier-totals", question);
        totals
            .map(|totals| serde_json::from_value(totals).unwrap())
            .map_err(|error| locked(&error))
    }

    fn capped_tasks(
        &self,
        project_id: &str,
    ) -> Result<Option<Vec<CappedColumnTask>>, RepositoryError> {
        if !self.is_open(project_id) {
            return Ok(None);
        }
        let tasks = self.0.ask("capped", json!([project_id]));
        let tasks: Vec<Capped> =
            serde_json::from_value(tasks.map_err(|error| locked(&error))?).unwrap();
        let tasks = tasks.into_iter().map(|task| CappedColumnTask {
            task_id: task.task_id,
            swimlane_id: task.swimlane_id,
            swimlane_name: task.swimlane_name,
            max_agents: task.max_agents,
            position: task.position,
        });
        Ok(Some(tasks.collect()))
    }

    fn fill_result_tokens(&self, project_id: &str, session_id: &str) {
        drop(self.0.later("fill-tokens", json!([project_id, session_id])));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Holder {
    project_id: String,
    task_id: String,
    session_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Waiting {
    task_id: String,
    project_id: String,
    #[serde(default)]
    transient: bool,
    workflow_id: Option<String>,
}

impl Waiting {
    fn gated(&self) -> GatedInput<'_> {
        GatedInput {
            task_id: &self.task_id,
            project_id: &self.project_id,
            transient: self.transient,
            workflow_id: self.workflow_id.as_deref(),
            shell_for: None,
            design_agent_for: None,
        }
    }
}

impl NoticeSources for Parts {
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Failure> {
        self.0.bench.log(json!(["task-read", project_id, task_id]));
        let task: Value = self.0.quiet("task", task_id).unwrap_or_default();
        match task.get("$throws") {
            Some(message) => Err(message.as_str().unwrap().into()),
            None => Ok(serde_json::from_value(task)?),
        }
    }

    fn workflow_title(&self, task: &Task, project_id: &str) -> Result<Option<String>, Failure> {
        let workflow = self.0.ask("workflow-of", json!([task.id, project_id]))?;
        Ok(workflow["title"].as_str().map(str::to_owned))
    }

    fn show(&self, input: NotificationInput) -> Result<(), Failure> {
        self.0.bench.log(json!(["show-notice", input]));
        Ok(())
    }
}

impl TaskReaps for Parts {
    fn reap(
        &self,
        project_path: String,
        task: TerminalStopTask,
        options: ReapOptions,
    ) -> LocalBoxFuture<'static, ()> {
        let said = json!({
            "wslDistros": options.wsl_distros, "skipStopScript": options.skip_stop_script,
            "caller": options.caller.as_str(),
        });
        let task = json!([{ "id": task.id, "title": task.title }]);
        let is_incomplete = self
            .0
            .ask("reap", json!([project_path, task, said]))
            .unwrap();
        if is_incomplete == json!(true) {
            options.on_incomplete.unwrap()();
        }
        Box::pin(async {})
    }
}

impl TerminalStarts for Parts {
    fn will_restore(&self, session: &Session) -> bool {
        self.0.tell("is-restorable", json!([session.id]))
    }

    fn is_slot_starting(&self, project_id: &str, slot: &str) -> bool {
        let slot = format!("{project_id}:{slot}");
        self.0.quiet("slot-starting", &slot).unwrap_or_default()
    }
}

impl TerminalTags for FakeApp {
    fn has_live_or_starting(&self, task_id: &str) -> bool {
        self.quiet("live-or-starting", task_id).unwrap_or_default()
    }
}

struct NoHold;

impl ReapReportHold for NoHold {
    fn settle(&self, _: LaterReapOutcome) {
        unreachable!()
    }
}

impl HistoryPlaces for Parts {
    fn may_read(&self, place: Option<CliPlace>) -> LocalBoxFuture<'static, bool> {
        let may_read = self.0.tell("may-read", json!([place_name(place.as_ref())]));
        Box::pin(async move { may_read })
    }
}

impl TerminalIndex for Parts {
    fn schedule(&self, project_id: &str, agent_session_id: &str) {
        let event = json!(["index-terminal", project_id, agent_session_id]);
        self.0.bench.log(event);
    }

    fn search(&self, project_id: &str, query: &str) -> Later<CommandTerminalHistorySearchResult> {
        let found = self.0.later("search-terminals", json!([project_id, query]));
        Box::pin(async { Ok(serde_json::from_value(found.await?)?) })
    }
}

impl Windows for Parts {
    fn broadcast(&self, channel: &str, values: &[Value]) {
        let event = [json!("broadcast"), json!(channel)].into_iter();
        self.0
            .bench
            .log(event.chain(values.iter().cloned()).collect());
    }
}

impl RemoteRows for Parts {
    fn set_conversation(
        &self,
        project_id: &str,
        session_id: &str,
        conversation: &str,
    ) -> Result<(), Failure> {
        let question = json!([project_id, session_id, conversation]);
        self.0.ask("remote-conversation", question).map(drop)
    }

    fn conversations(&self, project_id: &str) -> Result<Vec<Option<String>>, Failure> {
        let records = self.0.ask("remote-terminals", json!([project_id]))?;
        let records = records.as_array().unwrap().iter();
        Ok(records
            .map(|record| record["agentSessionId"].as_str().map(str::to_owned))
            .collect())
    }

    fn end(&self, project_id: &str, session_id: &str) -> Result<(), Failure> {
        let ended = self.0.ask("remote-end", json!([project_id, session_id]));
        ended.map(drop)
    }

    fn settle_failed(&self, project: Project, session_id: String) {
        let event = json!(["remote-failed", project.id, session_id]);
        self.0.bench.log(event);
    }
}

impl HostRecovery for Parts {
    type Terminal = Value;

    fn project_of(&self, session_id: &str) -> Option<String> {
        self.0.quiet("project-of", session_id)
    }

    fn claim_lost(&self, session: &Session) -> Option<Value> {
        self.0.quiet("lost-terminal", &session.id)
    }

    fn recover(&self, lost: LostToHost<Value>) {
        let sessions = lost.sessions.into_iter().map(|(project, sessions)| {
            let mut sessions = Vec::from_iter(sessions);
            sessions.sort();
            json!([project, sessions])
        });
        let sessions: Vec<Value> = sessions.collect();
        let terminals: Vec<_> = lost.terminals.into_iter().collect();
        self.0.bench.log(json!(["recover", sessions, terminals]));
    }
}

impl PopOutWindows for Parts {
    fn close_for_task(&self, _: &str, _: &str) -> Result<usize, Failure> {
        unreachable!()
    }

    fn open_keys(&self) -> Vec<String> {
        self.0.quiet("pop-outs", "").unwrap_or_default()
    }

    fn has_browser(&self, _: &str, _: &str) -> bool {
        unreachable!()
    }

    fn close_browser(&self, _: &str, _: &str) -> Result<(), Failure> {
        unreachable!()
    }
}

/// Nobody shows a page.
struct NoPages;

impl DetailPages for NoPages {
    fn open(&self) -> Vec<Number> {
        unreachable!()
    }

    fn send(&self, _: Number, _: &str, _: &[Value]) {
        unreachable!()
    }

    fn has_window(&self, _: Number) -> bool {
        unreachable!()
    }

    fn stays_in_background(&self) -> bool {
        unreachable!()
    }

    fn is_minimized(&self, _: Number) -> bool {
        unreachable!()
    }

    fn restore(&self, _: Number) {
        unreachable!()
    }

    fn focus(&self, _: Number) {
        unreachable!()
    }
}

impl UsageCounts for Parts {
    fn track_event(&self, name: &str, props: UmamiProps) {
        self.0.bench.log(json!(["track", name, props]));
    }

    fn track_feature_used(&self, feature: AnalyticsFeature) {
        self.0.bench.log(json!(["feature-used", feature.as_str()]));
    }

    fn client_id(&self) -> Option<String> {
        self.0.quiet("client-id", "")
    }
}

struct App {
    parts: Parts,
    is_window_gone: bool,
    registration: Registration,
    windows: RefCell<Vec<Rc<Window>>>,
    events: Events,
    settle_boot: Cell<Option<oneshot::Sender<()>>>,
    listening: OnceCell<(Vec<Subscription>, ClosedProjects)>,
    is_started: Cell<bool>,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    App {
        is_window_gone: crate::app::MainWindow::is_destroyed(&*fake),
        parts: Parts(fake),
        registration: Registration::default(),
        windows: RefCell::default(),
        events: Events::default(),
        settle_boot: Cell::default(),
        listening: OnceCell::new(),
        is_started: Cell::default(),
    }
}

impl App {
    fn register(&self, name: &str, server: Option<String>) {
        let window = Rc::new(Window(
            name.to_owned(),
            Rc::clone(&self.parts.0),
            self.is_window_gone,
        ));
        self.windows.borrow_mut().push(Rc::clone(&window));
        let server = server.map(|name| -> Rc<dyn ToolServer> { Rc::new(Server(name)) });
        self.registration.register(window, server, |context| {
            let starting = Starting {
                parts: &self.parts,
                context,
                is_quiet: self.is_started.get(),
            };
            start_all(&starting, false);
            self.listen();
        });
    }

    fn listen(&self) {
        let fake = &self.parts.0;
        let (settle, settled) = oneshot::channel();
        self.settle_boot.set(Some(settle));
        let boot: Rc<dyn BootSettle> = Rc::new(Boot(Rc::clone(fake), RefCell::new(Some(settled))));
        count_starting_agents(&self.events, &boot, &*fake.bench);
        let rows = RemoteTerminalRows {
            sessions: fake.clone(),
            projects: fake.clone(),
            rows: Rc::new(self.parts.clone()),
            reports: fake.clone(),
        };
        let mut listening = Vec::from(rows.listen(&self.events));
        listening.extend(HostLosses::listen(
            &self.events,
            &Rc::new(self.parts.clone()),
        ));
        let holders = Rc::clone(fake);
        let holders = move || {
            let holders: Vec<Holder> = holders.quiet("holders", "").unwrap_or_default();
            let holders = holders.into_iter().map(|holder| ColumnHolder {
                project_id: holder.project_id,
                task_id: holder.task_id,
                session_id: holder.session_id,
            });
            holders.collect()
        };
        let closed = ClosedProjects::new(Rc::new(self.parts.clone()), holders);
        assert!(self.listening.set((listening, closed)).is_ok());
    }

    fn context(&self) -> Rc<IpcContext> {
        self.registration.context().unwrap()
    }

    /// The window and the server that count now.
    fn current(&self) -> Value {
        let Some(context) = self.registration.context() else {
            return Value::Null;
        };
        let window = context.window();
        let windows = self.windows.borrow();
        let is_current =
            |known: &&Rc<Window>| std::ptr::addr_eq(Rc::as_ptr(known), Rc::as_ptr(&window));
        let window = windows.iter().find(is_current).unwrap();
        // The context is itself the server.
        let server = context.connection("p").map(|connection| connection.url);
        json!({ "window": window.0, "server": server })
    }

    fn emit(&self, values: &Values<'_>) {
        let (kind, session_id) = (values.text(0), || values.text(1));
        let event = match kind.as_str() {
            "session-changed" => ManagerEvent::SessionChanged {
                session_id: session_id(),
                session: Box::new(values.get(2)),
            },
            "session-removed" => ManagerEvent::SessionRemoved {
                session_id: session_id(),
                session: Box::new(values.get(2)),
            },
            "first-output" => ManagerEvent::FirstOutput {
                session_id: session_id(),
            },
            "agent-session-id" => ManagerEvent::AgentSessionId {
                session_id: session_id(),
                task_id: values.text(2),
                project_id: values.text(3),
                agent_session_id: values.text(4),
            },
            "pty-host-lost" => ManagerEvent::HostLost {
                session_ids: values.get(1),
            },
            "pty-host-restarted" => ManagerEvent::HostRestarted,
            other => panic!("no event {other}"),
        };
        self.events.emit(&event);
    }

    fn notices(&self) -> NoticeAnswers {
        let context = self.context();
        NoticeAnswers {
            settings: Rc::new(self.parts.clone()),
            open: context.clone(),
            window: context,
            projects: self.parts.0.clone(),
            sources: Rc::new(self.parts.clone()),
            reports: self.parts.0.clone(),
        }
    }

    fn leftovers(&self) -> LeftoverAnswers {
        let fake = &self.parts.0;
        LeftoverAnswers {
            app: fake.clone(),
            reaps: Rc::new(TerminalReaps {
                reaps: Rc::new(self.parts.clone()),
                caller: ReapCaller::CommandTerminal,
                holds: Rc::new(|| Rc::new(NoHold)),
            }),
            sessions: fake.clone(),
            starts: Rc::new(self.parts.clone()),
            ended: Rc::new(EndedCommandTerminals {
                agents: Rc::new(FakeAgents(fake.clone())),
                settings: Rc::new(FakeSettings(fake.clone())),
                sessions: fake.clone(),
                accounts: fake.clone(),
            }),
        }
    }

    fn history(&self) -> HistoryAnswers {
        let fake = &self.parts.0;
        let parts = Rc::new(self.parts.clone());
        let bench = Rc::clone(&fake.bench);
        HistoryAnswers {
            agents: Rc::new(FakeAgents(fake.clone())),
            places: parts.clone(),
            index: parts.clone(),
            windows: parts.clone(),
            projects: fake.clone(),
            remote: parts,
            claim_restore: Rc::new(move |project_id| {
                bench.log(json!(["claim-restore", project_id]))
            }),
            reports: fake.clone(),
        }
    }

    fn task_windows(&self) -> OpenTaskWindows {
        let mut owners = DetailOwnerRegistry::new();
        if self
            .parts
            .0
            .quiet::<Value>("owner", "p:owned")
            .is_some_and(|owner| !owner.is_null())
        {
            let owner = TaskDetailOwner {
                web_contents_id: Number::new(1.0),
                host: TaskDetailHost::Board,
            };
            owners.sync_owned(owner, &[OwnedDetail::new("p", "owned")]);
        }
        let parts = self.parts.clone();
        OpenTaskWindows {
            details: Rc::new(TaskDetails::new(Rc::new(NoPages), owners)),
            pop_outs: Rc::new(self.parts.clone()),
            settings: Rc::new(move || Arc::new(parts.config())),
            open: self.context(),
        }
    }

    fn projects(&self) -> &ClosedProjects {
        &self.listening.get().unwrap().1
    }

    /// What a part asks: `values` begins with the part and the question.
    fn ask(&self, values: &Values<'_>) -> Answer {
        let (part, question) = (values.text(0), values.text(1));
        let first = || -> Session { values.get(2) };
        let answer = match (part.as_str(), question.as_str()) {
            ("boot", "settled") => {
                self.settle_boot.take().unwrap().send(()).unwrap();
                return Answer::Nothing;
            }
            ("hosting", "onHostsChanged") => {
                hosts_changed(&*self.context()).unwrap();
                return Answer::Nothing;
            }
            ("earlier", "totals") => {
                let totals = self.projects().read_tool_totals(&first());
                totals.map(|totals| json!(totals)).map_err(Failure::from)
            }
            ("earlier", "fill") => {
                self.projects().fill_missing_result_tokens(&first());
                Ok(Value::Null)
            }
            ("gate", "mustWait") => {
                let (input, queued): (Waiting, Vec<Waiting>) = (values.get(2), values.get(3));
                let queued: Vec<_> = queued.iter().map(Waiting::gated).collect();
                let waits = self.projects().must_wait(&input.gated(), &queued);
                waits.map(|waits| json!(waits)).map_err(Failure::from)
            }
            ("gate", question) => {
                let queued: Vec<Waiting> = values.get(2);
                let queued: Vec<_> = queued.iter().map(Waiting::gated).collect();
                let answer = if question == "pick" {
                    let picked = self.projects().pick(&queued);
                    picked.map(|picked| picked.map_or(json!(-1), |index| json!(index)))
                } else {
                    self.projects()
                        .count_blocked(&queued)
                        .map(|blocked| json!(blocked))
                };
                answer.map_err(Failure::from)
            }
            ("desktop-notifier", question) => {
                // What is not there is `undefined` here.
                match self.ask_for_notice(question, values) {
                    Ok(Value::Null) => return Answer::Nothing,
                    answer => answer,
                }
            }
            ("terminal-namer", "resolveNamingAgent") => {
                let project_id: Option<String> = values.get(2);
                let path = naming_project_path(&*self.parts.0, project_id.as_deref());
                path.and_then(|path| {
                    self.parts
                        .0
                        .ask("automation-agent", json!([path, "naming"]))
                })
            }
            ("terminal-namer", "readRateLimit") => {
                Ok(json!(Number::new(name_rate_limit(&self.parts.config()))))
            }
            ("priorities", "lookup") => {
                let projects =
                    kangentic_workflows::app::Projects::get(&*self.parts.0, &values.text(2));
                let path = projects.unwrap().map(|project| project.path);
                Ok(json!(priority_levels(path.as_deref(), |path: &Path| {
                    let event = json!(["effective-config", path.to_str()]);
                    self.parts.0.bench.log(event);
                    Arc::new(self.parts.config())
                })))
            }
            ("terminal-leftovers", question) => return self.ask_for_leftovers(question, values),
            ("terminal-history", question) => return self.ask_for_history(question, values),
            ("windows", "lookup") => {
                let (project_id, task_id) = (values.text(2), values.text(3));
                Ok(json!(self.task_windows().is_open(&project_id, &task_id)))
            }
            other => panic!("nobody asks {other:?}"),
        };
        Answer::Now(answer)
    }

    fn ask_for_notice(&self, question: &str, values: &Values<'_>) -> Result<Value, Failure> {
        let notices = self.notices();
        Ok(match question {
            "getActiveProjectId" => json!(notices.active_project_id()),
            "isWindowFocused" => json!(notices.is_window_focused()),
            "flashFrame" => {
                notices.flash_frame();
                Value::Null
            }
            "resolveTaskTitle" => json!(notices.task_title(&values.text(2), &values.text(3))),
            "resolveProjectName" => json!(notices.project_name(&values.text(2))?),
            "resolveWorkflowTitle" => {
                json!(notices.workflow_title(&values.text(2), &values.text(3)))
            }
            "showNotification" => {
                notices.show_notification(values.get(2))?;
                Value::Null
            }
            "getNotificationConfig" => json!(notices.notification_config()),
            other => panic!("a notice does not ask {other}"),
        })
    }

    fn ask_for_leftovers(&self, question: &str, values: &Values<'_>) -> Answer {
        let leftovers = self.leftovers();
        let session = || -> Session { values.get(2) };
        Answer::Now(Ok(match question {
            "reap" => {
                let task: IndexMap<String, String> = values.get(3);
                let asked = CommandTerminalLeftovers {
                    project_path: values.text(2),
                    id: task["id"].clone(),
                    title: task["title"].clone(),
                    wsl_distros: values.get(4),
                };
                // `holdOutcomeAfterReap` of the original: the reports wait only after a first reap that failed.
                let told = |attempt, finished| leftovers.hold_outcome_after_reap(attempt, finished);
                assert!(told(ReapAttempt::First, false).is_none());
                assert!(matches!(
                    told(ReapAttempt::First, true),
                    Some(LaterReapOutcome::NoneDue)
                ));
                assert!(matches!(
                    told(ReapAttempt::Later, true),
                    Some(LaterReapOutcome::Done)
                ));
                assert!(matches!(
                    told(ReapAttempt::Later, false),
                    Some(LaterReapOutcome::Failed)
                ));
                let reaping = leftovers.reap(&asked, Rc::new(NoHold));
                return Answer::later(async {
                    Ok(json!(if reaping.await? { "done" } else { "failed" }))
                });
            }
            "tagIsLive" => json!(leftovers.tag_is_live(&session())),
            "willRestore" => json!(leftovers.will_restore(&session())),
            "respawnOutcome" => json!(match leftovers.respawn_outcome(&session()) {
                RespawnOutcome::Starting => "starting",
                RespawnOutcome::Back => "back",
                RespawnOutcome::Gone => "gone",
            }),
            other => panic!("the reaper does not ask {other}"),
        }))
    }

    fn ask_for_history(&self, question: &str, values: &Values<'_>) -> Answer {
        let history = self.history();
        let project_id = values.text(2);
        match question {
            "conversationAvailable" => {
                let row = CommandTerminalHistoryRow {
                    agent_name: project_id,
                    agent_session_id: values.text(3),
                    cwd: values.text(4),
                    cli_target: values.get(5),
                    label: None,
                    first_prompt: None,
                    started_at: String::new(),
                    touched_at: None,
                    ended_at: None,
                    updated_at: String::new(),
                    named_by_user: false,
                    slot: None,
                    task_tag: None,
                    last_pty_cols: None,
                    last_pty_rows: None,
                    model: None,
                    effort: None,
                };
                let available = history.conversation_available(&row);
                return Answer::later(async { Ok(json!(available.await?)) });
            }
            "searchText" => {
                let found = history.search_text(&project_id, &values.text(3));
                return Answer::later(async { Ok(json!(found.await?)) });
            }
            "notifyChanged" => history.notify_changed(&project_id),
            "conversationEnded" => history.conversation_ended(&project_id, &values.text(3)),
            "claimRestore" => history.claim_restore(&project_id),
            "remoteConversationIds" => {
                let held = history.remote_conversation_ids(&project_id);
                return Answer::Now(held.map(|held| json!(held)));
            }
            other => panic!("the history does not ask {other}"),
        }
        Answer::Nothing
    }

    fn message(&self, values: &Values<'_>) -> Answer {
        let context: Option<Value> = values.get(2);
        match values.text(0).as_str() {
            ipc::TRACK_RENDERER_ERROR => {
                track_renderer_error(&self.parts, &values.get(1), context.as_ref());
            }
            ipc::TRACK_FEATURE_USED => track_feature_used(&self.parts, &values.get(1)),
            ipc::ANALYTICS_GET_CLIENT_ID => return Answer::Now(Ok(json!(self.parts.client_id()))),
            other => panic!("no message {other}"),
        }
        Answer::Nothing
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let answer = match method {
        "register" => {
            app.register(&values.text(0), values.get(1));
            return Answer::Nothing;
        }
        "start" => {
            app.is_started.set(true);
            app.register("main", None);
            let fake = &app.parts.0;
            if let (Some(id), Some(path)) = (fake.id(), fake.path()) {
                app.context().show(&id, &path);
                // Whoever asks the context for the shown project gets its folder too.
                assert_eq!(app.context().path(), Some(path));
            }
            return Answer::Nothing;
        }
        "context" => Ok(app.current()),
        "open-project" => app
            .registration
            .require()
            .map(|context| json!(context.id()))
            .map_err(Failure::from),
        "emit" => {
            app.emit(values);
            return Answer::Nothing;
        }
        "message" => return app.message(values),
        "ask" => return app.ask(values),
        other => panic!("no method {other}"),
    };
    Answer::Now(answer)
}

#[test]
fn the_app_registers_once_and_starts_its_parts_in_order() {
    replay("registrations", app, call);
}

#[test]
fn an_agent_that_starts_keeps_the_start_of_the_app_going() {
    replay("agents-starting", app, call);
}

#[test]
fn the_hosts_connect_after_everything_else() {
    replay("host-connections", app, call);
}

#[test]
fn a_closed_project_is_not_opened_again() {
    replay("closed-projects", app, call);
}

#[test]
fn a_notice_knows_the_app() {
    replay("notice-answers", app, call);
}

#[test]
fn a_terminal_gets_its_name_as_the_settings_say() {
    replay("terminal-name-answers", app, call);
}

#[test]
fn a_terminal_that_ended_leaves_nothing_running() {
    replay("terminal-leftover-answers", app, call);
}

#[test]
fn the_history_of_the_terminals_knows_what_is_left() {
    replay("terminal-history-answers", app, call);
}

#[test]
fn the_rows_of_terminals_on_hosts_follow_the_sessions() {
    replay("remote-terminal-rows", app, call);
}

#[test]
fn what_the_terminal_host_took_down_comes_back() {
    replay("terminal-host-losses", app, call);
}

#[test]
fn a_task_with_a_window_open_is_known() {
    replay("task-window-lookups", app, call);
}

#[test]
fn what_a_page_reports_is_checked() {
    replay("renderer-reports", app, call);
}

/// The message of a page counts what the function behind it counts, with its context.
#[test]
fn what_a_page_sends_about_itself_is_counted() {
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(json!({})).unwrap());
    let context = json!({ "boundary": "panel", "panel": "Changes" });
    track_renderer_error(&app.parts, &json!("It broke"), Some(&context));
    track_feature_used(&app.parts, &json!("browser_pane"));
    let counted = bench.events();
    assert_eq!(counted.len(), 2);

    let counts: Rc<dyn UsageCounts> = Rc::new(app.parts.clone());
    let send = |name, params| {
        let register = |to: &mut One| handlers::analytics(to, &counts);
        let said = ask(register, 1, name, params).unwrap();
        said.now_or_never().unwrap().unwrap();
    };
    send(
        ipc::TRACK_RENDERER_ERROR,
        json!({ "message": "It broke", "context": context }),
    );
    send(
        ipc::TRACK_FEATURE_USED,
        json!({ "feature": "browser_pane" }),
    );
    assert_eq!(bench.events(), counted);
}

/// What is no text reads as `String()` reads it, where a null in a list is nothing.
#[test]
fn a_failure_that_is_a_list_is_counted_as_its_items_joined() {
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(json!({})).unwrap());
    track_renderer_error(&app.parts, &json!([1, null, "b"]), None);
    let counted = json!(bench.events());
    assert!(
        counted.to_string().contains(r#""message":"1,,b""#),
        "{counted}"
    );
}

/// The history deletes the rows that nobody holds, so it has to hear that the host's cannot be read.
#[test]
fn a_host_whose_terminals_cannot_be_read_does_not_pass_for_one_without_any() {
    let far = json!({ "id": "far", "name": "Far", "path": "/far",
        "remote": { "hostId": "h", "path": "/far" } });
    let world = json!({ "projects": [far],
        "answers": { "remote-terminals": { "$throws": "the rows are gone" } } });
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(world).unwrap());

    let held = app.history().remote_conversation_ids("far");

    assert_eq!(held.unwrap_err().to_string(), "the rows are gone");
}
