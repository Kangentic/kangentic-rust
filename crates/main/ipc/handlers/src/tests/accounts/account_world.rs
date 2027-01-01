//! The agents, the computer and the sessions around the accounts, as `agentsOf` and `app` of
//! `fixtures/record/accounts.ts` make them.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_accounts::homes::folder::{
    AccountFolderReport, AccountFolders, FolderDisk, FolderError, ProvisionInput, WritePrivateJson,
};
use kangentic_accounts::login::login_watch::Watching;
use kangentic_accounts::moves::session_move::RestartOutcome;
use kangentic_accounts::service::AccountAdapter;
use kangentic_activity_tracking::OpenWork;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPty, OffMainPtyOptions, PtyArguments, PtyError, PtyEvent, PtyHandle,
};
use kangentic_agent_launch::accounts::{
    AccountIdentity, AccountSupportBase, AgentAccountSupport, AnyError, FolderAccountSupport,
    HomeIdentity, IdentifyError, IdleUsageReading, KeyFileAccountSupport, PlanCheck,
    PlanCheckFailure, UsageReadError,
};
use kangentic_agent_launch::disk::Disk;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_config::outside::{Later, OpenReads, SafeWrite};
use kangentic_database::Stamps;
use kangentic_db_repositories::AgentAccountRepository;
use kangentic_ipc_task_lifecycle::agents::idle_restart::SettingsRestart;
use kangentic_ipc_task_lifecycle::app::SessionPathContext;
use kangentic_pty_host::scheduling_gap::{GapMark, GapSource, SchedulingGap};
use kangentic_pty_sessions::events::Events;
use kangentic_pty_sessions::manager::AccountHome;
use kangentic_pty_sessions::typing::safe_point::SafePointReader;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ActivityState, ActivityStatsSnapshot, AgentAccountsConfig, RateLimitWindow, Session,
    StoredCliTarget,
};
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::accounts::{
    AccountAgent, AccountAgents, AccountHomes, AccountMachine, AccountRows, AccountSessions,
    AccountSettings, AgentMove, AgentRestarts, KeyFilePicker, TaskRestarts,
};
use crate::app::{Background, Failure, Sessions};
use crate::sessions::session_reconcile::RestartRequest;
use crate::tests::fake_disk::FakeDisk;
use crate::tests::world::FakeApp;

type OnChange = Arc<dyn Fn() + Send + Sync>;

thread_local! {
    /// The app of the case that this thread replays, for the parts that have to be `Send`.
    static APP: RefCell<Option<Rc<FakeApp>>> = const { RefCell::new(None) };
    /// What the case said that it says once.
    static TOLD: RefCell<HashSet<String>> = RefCell::default();
}

pub(in crate::tests) fn use_app(app: Option<Rc<FakeApp>>) {
    APP.set(app);
    TOLD.take();
}

pub(in crate::tests) fn fake() -> Rc<FakeApp> {
    APP.with_borrow(|app| app.clone().unwrap())
}

pub(in crate::tests) fn lock<Kept>(kept: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    kept.lock().unwrap()
}

fn caught(message: &str) -> AnyError {
    Caught::named("Error", message).into()
}

/// Asks the app now. The answer may be waited for by any thread.
fn asked(name: &str, values: Value) -> Later<Result<Value, AnyError>> {
    let answer = fake().later(name, values);
    let (sender, received) = oneshot::channel();
    fake().bench.spawn(Box::pin(async move {
        let answer = answer.await.map_err(|error| caught(&error.to_string()));
        let _unheard = sender.send(answer);
    }));
    Box::pin(async move { received.await? })
}

/// What belongs to the thread of the app, reached through [`fake`].
pub(in crate::tests) struct OfThisThread;

/// Milliseconds since 1970, which only a step moves.
#[derive(Clone)]
pub(in crate::tests) struct Time(pub(in crate::tests) Arc<AtomicI64>);

impl Clock for Time {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct RowStamps {
    time: Time,
    ids: AtomicU32,
}

impl Stamps for RowStamps {
    fn now(&self) -> String {
        js::to_iso_string(jiff::Timestamp::from_millisecond(self.time.now_ms()).unwrap())
    }

    fn new_id(&self) -> String {
        let id = self.ids.fetch_add(1, Ordering::SeqCst) + 1;
        format!("00000000-0000-4000-8000-{id:012}")
    }
}

/// The accounts in a global database in memory.
pub(in crate::tests) struct Rows {
    database: Mutex<Connection>,
    stamps: RowStamps,
}

impl Rows {
    pub(in crate::tests) fn new(time: Time, statements: &str) -> Self {
        let ids = AtomicU32::new(0);
        let stamps = RowStamps { time, ids };
        let database = kangentic_database::global_in_memory(&stamps).unwrap();
        database.execute_batch(statements).unwrap();
        stamps.ids.store(0, Ordering::SeqCst);
        let database = Mutex::new(database);
        Self { database, stamps }
    }

    pub(in crate::tests) fn execute(&self, statement: &str) {
        lock(&self.database).execute_batch(statement).unwrap();
    }

    pub(in crate::tests) fn stored(&self) -> Value {
        let database = lock(&self.database);
        let query = "SELECT id, agent, kind, folder_path, email, status, position, refused_text, \
                     picked_at IS NOT NULL AS picked, last_usage_json FROM agent_accounts ORDER BY agent, position";
        let mut statement = database.prepare(query).unwrap();
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let rows = statement.query_map([], |row| {
            let value = |index: usize| -> rusqlite::Result<Value> {
                Ok(match row.get(index)? {
                    rusqlite::types::Value::Integer(number) => json!(number),
                    rusqlite::types::Value::Text(text) => json!(text),
                    _ => Value::Null,
                })
            };
            let members = columns.iter().enumerate();
            members
                .map(|(index, name)| Ok((name.clone(), value(index)?)))
                .collect::<rusqlite::Result<Map<_, _>>>()
        });
        rows.unwrap()
            .map(|row| Value::Object(row.unwrap()))
            .collect()
    }
}

impl AccountRows for Rows {
    fn with(&self, work: &mut dyn FnMut(&AgentAccountRepository<'_>)) {
        let database = lock(&self.database);
        work(&AgentAccountRepository::new(&*database, &self.stamps));
    }
}

fn home_name(folder: Option<&str>) -> String {
    let name = folder.map_or("own", |folder| folder.rsplit('/').next().unwrap());
    name.to_owned()
}

/// Asks about a home, and what the CLI says when the case does not.
fn of_home(
    name: &str,
    agent: &str,
    cli_path: Option<&str>,
    folder: Option<&str>,
    usual: Value,
) -> Later<Result<Value, AnyError>> {
    let key = json!(format!("{agent} {}", home_name(folder)));
    let values = std::iter::once(key).chain(cli_path.map(|path| json!(path)));
    let answer = asked(name, values.collect());
    Box::pin(async move {
        Ok(Some(answer.await?)
            .filter(|answer| !answer.is_null())
            .unwrap_or(usual))
    })
}

fn identity_of(answer: &Value) -> AccountIdentity {
    let text = |name: &str| answer[name].as_str().map(str::to_owned);
    AccountIdentity {
        signed_in: answer["signedIn"] == json!(true),
        email: text("email"),
        org_id: answer.get("orgId").map(|_| text("orgId")),
        plan: text("plan"),
        has_subscription: answer["hasSubscription"].as_bool(),
    }
}

fn usage_of(answer: Value) -> Option<IdleUsageReading> {
    let windows: Option<Vec<RateLimitWindow>> = serde_json::from_value(answer).unwrap();
    windows.map(Into::into)
}

fn folder_support(agent: &'static str, base: AccountSupportBase) -> FolderAccountSupport {
    let variable = format!("{}_HOME", agent.to_uppercase());
    let own_home = move || format!("/home/dev/.{agent}");
    FolderAccountSupport {
        base: AccountSupportBase {
            is_usage_limit_failure: Some(Arc::new(|detail: &str| detail.starts_with("limit"))),
            is_plan_refusal: Some(Arc::new(|detail: &str| detail.starts_with("no plan"))),
            ..base
        },
        home_env_vars: vec![variable.clone()],
        account_env: Arc::new(move |folder, _| {
            IndexMap::from([(variable.clone(), folder.to_owned())])
        }),
        default_home: Arc::new(own_home),
        builtin_home: None,
        account_data_subfolder: None,
        login_args: vec!["login".to_owned()],
        login_email_args: None,
        read_home_identity: Some(Arc::new(move |folder| {
            let answer = of_home("home", agent, None, folder, Value::Null);
            Box::pin(async move {
                let answer = answer.await.unwrap();
                Some(HomeIdentity {
                    email: answer["email"].as_str()?.to_owned(),
                    org_id: answer["orgId"].as_str().map(str::to_owned),
                })
            })
        })),
        login_files: Some(Arc::new(move |folder| {
            let home = folder.map_or_else(own_home, str::to_owned);
            vec![format!("{home}/login.json")]
        })),
        login_is_interactive: false,
        home_logins_kept_apart: false,
        shared_entries: Vec::new(),
        carry_conversation: None,
        conversations_stay_on_account: false,
        unproven: false,
        is_conversation_refusal: Some(Arc::new(|detail: &str| {
            detail.starts_with("not your conversation")
        })),
        identify: Arc::new(move |cli_path, folder| {
            let name = Some(home_name(folder)).filter(|name| name != "own");
            let email = format!("{}@example.com", name.as_deref().unwrap_or("one"));
            let usual =
                json!({ "signedIn": true, "email": email, "plan": "max", "hasSubscription": true });
            let answer = of_home("identify", agent, Some(cli_path), folder, usual);
            Box::pin(async move { Ok(identity_of(&answer.await.map_err(IdentifyError::Other)?)) })
        }),
        read_idle_usage: Some(Arc::new(move |cli_path, folder| {
            let answer = of_home("usage", agent, Some(cli_path), folder, Value::Null);
            Box::pin(async move { Ok(usage_of(answer.await.map_err(UsageReadError::Other)?)) })
        })),
        check_plan: Some(Arc::new(move |cli_path, folder| {
            let usual = json!({ "outcome": "answered" });
            let answer = of_home("plan", agent, Some(cli_path), folder, usual);
            Box::pin(async move {
                let answer = answer.await.map_err(PlanCheckFailure::Other)?;
                Ok(match answer["text"].as_str() {
                    Some(text) => PlanCheck::Refused {
                        text: Some(text.to_owned()),
                    },
                    None => PlanCheck::Answered,
                })
            })
        })),
    }
}

/// `agentsOf`
pub(in crate::tests) struct Agents(Vec<AccountAgent>);

impl Agents {
    pub(in crate::tests) fn new() -> Self {
        let windows = || AccountSupportBase {
            usage_windows: serde_json::from_value(json!([
                { "id": "five-hour", "label": "5h session", "iconKind": "session" },
                { "id": "seven-day", "label": "7d weekly", "iconKind": "period" },
            ]))
            .unwrap(),
            ..AccountSupportBase::default()
        };
        let mut codex = folder_support("codex", AccountSupportBase::default());
        codex.conversations_stay_on_account = true;
        codex.unproven = true;
        let keys = KeyFileAccountSupport {
            base: AccountSupportBase::default(),
            key_env_vars: vec!["API_*".to_owned()],
            env_file_var: Some("ENV_FILE".to_owned()),
        };
        let folder = |support| Some(AgentAccountSupport::Folder(Box::new(support)));
        let agents = [
            ("claude", folder(folder_support("claude", windows())), true),
            ("codex", folder(codex), false),
            ("bare", folder(folder_support("bare", windows())), true),
            ("keys", Some(AgentAccountSupport::KeyFile(keys)), false),
            ("plain", None, false),
        ];
        let agents = agents.map(|(name, support, reports_rate_limits)| AccountAgent {
            adapter: AccountAdapter {
                name: name.to_owned(),
                support: support.map(Arc::new),
                reports_rate_limits,
            },
            delivers_session_start_context: name == "claude",
            supports_wsl_cli: name == "claude",
            tells_written_results: name == "claude",
        });
        Self(agents.into())
    }
}

impl AccountAgents for Agents {
    fn get(&self, agent: &str) -> Option<AccountAgent> {
        self.0
            .iter()
            .find(|known| known.adapter.name == agent)
            .cloned()
    }

    fn all(&self) -> Vec<AccountAdapter> {
        self.0.iter().map(|agent| agent.adapter.clone()).collect()
    }

    fn detect(
        &self,
        agent: &str,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Option<Later<Result<Arc<AgentInfo>, AnyError>>> {
        self.get(agent)?;
        let options = if options.allow_remembered {
            json!({ "allowRemembered": true })
        } else {
            json!({})
        };
        let path = override_path.map_or_else(|| format!("/bin/{agent}"), str::to_owned);
        let answer = asked("detect", json!([agent, override_path, options]));
        Some(Box::pin(async move {
            let answer = answer.await?;
            let answer = if answer.is_null() {
                json!({ "found": true, "path": path, "version": "1.0" })
            } else {
                answer
            };
            let text = |name: &str| answer[name].as_str().map(str::to_owned);
            Ok(Arc::new(AgentInfo {
                found: answer["found"] == json!(true),
                path: text("path"),
                version: text("version"),
                ..AgentInfo::default()
            }))
        }))
    }
}

impl AccountSettings for OfThisThread {
    fn accounts(&self) -> AgentAccountsConfig {
        fake().quiet("account-settings", "").unwrap_or_default()
    }

    fn save_accounts(&self, next: &AgentAccountsConfig) {
        fake().bench.log(json!(["save-settings", next]));
        fake().now_answers("account-settings", json!(next));
    }

    fn cli_path(&self, agent: &str) -> Option<String> {
        let paths: Option<BTreeMap<String, String>> = fake().quiet("cli-paths", "");
        paths?.remove(agent)
    }
}

impl AccountMachine for OfThisThread {
    fn is_elsewhere(
        &self,
        cli_path: Option<&str>,
        supports_wsl: bool,
    ) -> Later<Result<bool, AnyError>> {
        let answer: Option<bool> = fake().tell("is-elsewhere", json!([cli_path, supports_wsl]));
        Box::pin(std::future::ready(Ok(answer.unwrap_or_default())))
    }

    fn unfocused_since(&self, since_ms: i64) -> bool {
        let answer: Option<bool> = fake().tell("unfocused-since", json!([since_ms]));
        answer.unwrap_or_default()
    }
}

/// `whenBootSettled`
pub(in crate::tests) fn boot_settled() -> Later<()> {
    let settled = asked("boot-settled", json!([]));
    Box::pin(async move {
        settled.await.unwrap();
    })
}

impl GapSource for OfThisThread {
    fn mark(&self) -> GapMark {
        GapMark {
            host_run: None,
            seen: 0,
        }
    }

    fn since(&self, _: &GapMark) -> SchedulingGap {
        SchedulingGap::No
    }
}

impl RetrievalCalls for OfThisThread {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        let CallTimeout::After(timeout) = timeout else {
            panic!("the original gives a time");
        };
        let answer = asked("retrieval", json!([method, params, timeout.as_millis()]));
        Box::pin(async move {
            answer.await.map_err(|error| {
                CallError::Failed(WorkerFailure {
                    message: error.to_string(),
                    name: None,
                    code: None,
                })
            })
        })
    }

    fn notify_running(&self, _: &'static str, _: Value) {
        unreachable!()
    }

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

fn say_once(key: String, event: Value) {
    if TOLD.with_borrow_mut(|told| told.insert(key)) {
        fake().bench.log(event);
    }
}

/// What would be sent to the developers.
impl ErrorReports for OfThisThread {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let mut tags = details.tags;
        let mut tag = |name: &str| tags.shift_remove(name);
        let (problem, agent) = (tag("account_problem"), tag("agent"));
        tag("subsystem");
        if let (Some(problem), Some(agent)) = (problem, agent) {
            let facts = json!(details.contexts["account"]);
            let cause = details.contexts.get("cause").map(|cause| &cause["name"]);
            say_once(
                format!("{problem} {agent} {}", facts["reason"]),
                json!(["problem", problem, agent, facts, cause, tags]),
            );
        } else {
            let (stage, name) = (&tags["stage"], &error.error().name);
            say_once(
                format!("failure {stage} {name:?}"),
                json!(["failure", stage, name]),
            );
        }
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl UsageEvents for OfThisThread {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        assert_eq!(name, "app_error");
        let props = json!(props);
        fake().bench.log(json!([
            "count",
            props["account_problem"],
            props["agent"],
            props["reason"]
        ]));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl FolderDisk for FakeDisk {
    fn create_private_directories(&self, path: &str) -> io::Result<()> {
        self.create_directories(path)
    }

    fn create_new_directory(&self, path: &str) -> io::Result<()> {
        self.create_private_directory(path)
    }

    fn write_private(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.write(path, contents)
    }

    fn append_private(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.append(path, contents)
    }

    fn link_directory(&self, target: &str, link: &str) -> io::Result<()> {
        self.put_link(link, target);
        Ok(())
    }

    fn hard_link(&self, _: &str, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn read_link(&self, _: &str) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Writes as `safeWriteJson` does.
pub(in crate::tests) struct JsonOn(pub(in crate::tests) Arc<FakeDisk>);

impl WritePrivateJson for JsonOn {
    fn write_private_json(&self, path: &str, value: &Value, _: &str) -> bool {
        let text = format!("{}\n", js::stringify_pretty(value));
        let folder = Platform::Linux.dirname(path);
        self.0.create_directories(&folder).is_ok() && self.0.write(path, text.as_bytes()).is_ok()
    }
}

impl SafeWrite for JsonOn {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) -> bool {
        self.write_private_json(path.to_str().unwrap(), value, source)
    }
}

/// No read is under way that a rename waits for.
pub(in crate::tests) struct NothingRead;

impl OpenReads for NothingRead {
    fn read_tracked(&self, _: &Path) -> Later<io::Result<Vec<u8>>> {
        unreachable!()
    }

    fn is_rename_blocked(&self, _: &Path) -> bool {
        false
    }

    fn blocking_rename(&self, _: &Path) -> Option<Later<()>> {
        None
    }
}

/// A refresh of a folder whose answer is still held.
pub(in crate::tests) struct HeldRefresh {
    /// Its thread has ended.
    pub(in crate::tests) is_done: Arc<AtomicBool>,
    pub(in crate::tests) answer: oneshot::Sender<()>,
}

/// The refreshes that are held, the one asked for first at the front.
pub(in crate::tests) type HeldRefreshes = Arc<Mutex<VecDeque<HeldRefresh>>>;

/// The folders of the accounts, whose refreshes run on threads of their own.
pub(in crate::tests) struct Homes {
    pub(in crate::tests) folders: AccountFolders,
    pub(in crate::tests) held: HeldRefreshes,
}

impl AccountHomes for Homes {
    fn disk(&self) -> &dyn FolderDisk {
        &*self.folders.host().disk
    }

    fn provision(&self, input: ProvisionInput) -> Later<Result<AccountFolderReport, FolderError>> {
        let is_done = Arc::new(AtomicBool::new(false));
        let (answer, answered) = oneshot::channel();
        lock(&self.held).push_back(HeldRefresh {
            is_done: is_done.clone(),
            answer,
        });
        let refreshed = self.folders.provision(input);
        Box::pin(async move {
            let report = refreshed.await;
            is_done.store(true, Ordering::SeqCst);
            let _opened = answered.await;
            report
        })
    }
}

/// The terminals of the sign-ins, in the order they were opened.
#[derive(Clone, Default)]
pub(in crate::tests) struct Terminals(Arc<Mutex<Vec<mpsc::UnboundedSender<PtyEvent>>>>);

struct Terminal(usize);

impl PtyHandle for Terminal {
    fn pid(&self) -> u32 {
        1
    }

    fn write(&self, data: &str) {
        fake().bench.log(json!(["terminal-write", self.0, data]));
    }

    fn resize(&self, cols: u16, rows: u16) {
        fake()
            .bench
            .log(json!(["terminal-resize", self.0, cols, rows]));
    }

    fn kill(&self) {
        fake().bench.log(json!(["terminal-kill", self.0]));
    }
}

impl Terminals {
    /// `number` counts from 1. Nobody may listen any more.
    pub(in crate::tests) fn send(&self, number: usize, event: PtyEvent) {
        let _unheard = lock(&self.0)[number - 1].send(event);
    }

    /// `spawnOffMainPty`
    pub(in crate::tests) fn open(
        &self,
        file: &str,
        arguments: &PtyArguments,
        options: &OffMainPtyOptions,
    ) -> Later<Result<OffMainPty, PtyError>> {
        let arguments = match arguments {
            PtyArguments::Line(line) => json!(line),
            PtyArguments::List(list) => json!(list),
        };
        let OffMainPtyOptions {
            name,
            cols,
            rows,
            cwd,
            env,
        } = options;
        let options = json!({ "name": name, "cols": cols, "rows": rows, "cwd": cwd, "env": env });
        let opened = asked("open-terminal", json!([file, arguments, options]));
        let terminals = self.0.clone();
        Box::pin(async move {
            opened
                .await
                .map_err(|error| PtyError::Failed(error.to_string()))?;
            let (sender, events) = mpsc::unbounded_channel();
            let mut terminals = lock(&terminals);
            terminals.push(sender);
            let handle = Arc::new(Terminal(terminals.len()));
            Ok(OffMainPty { handle, events })
        })
    }
}

/// The login files that are watched.
#[derive(Clone, Default)]
pub(in crate::tests) struct Watches(Arc<Mutex<BTreeMap<String, OnChange>>>);

struct Watched {
    path: String,
    watches: Watches,
}

impl Drop for Watched {
    fn drop(&mut self) {
        // The app of a case that is over writes nothing down.
        if let Some(app) = APP.with_borrow(Clone::clone) {
            app.bench.log(json!(["unwatch", self.path]));
        }
        lock(&self.watches.0).remove(&self.path);
    }
}

impl Watches {
    pub(in crate::tests) fn watch(
        &self,
        path: &str,
        on_change: Box<dyn Fn() + Send + Sync>,
    ) -> Watching {
        fake().bench.log(json!(["watch", path]));
        lock(&self.0).insert(path.to_owned(), on_change.into());
        Box::new(Watched {
            path: path.to_owned(),
            watches: self.clone(),
        })
    }

    pub(in crate::tests) fn changed(&self, path: &str) {
        let on_change = lock(&self.0)[path].clone();
        on_change();
    }
}

type HomeResolver = Box<dyn Fn(&str) -> AccountHome>;

/// `sessionManager`
pub(in crate::tests) struct LiveSessions {
    pub(in crate::tests) fake: Rc<FakeApp>,
    pub(in crate::tests) events: Events,
    pub(in crate::tests) home_of: RefCell<Option<HomeResolver>>,
}

impl Sessions for LiveSessions {
    fn list(&self) -> Vec<Session> {
        Sessions::list(&*self.fake)
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        Sessions::get(&*self.fake, session_id)
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.fake.agent_name(session_id)
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        self.fake.cli_target(session_id)
    }

    fn home_account_id(&self, session_id: &str) -> Option<String> {
        self.fake.home_account_id(session_id)
    }

    fn path_context(&self, _: &str) -> Option<SessionPathContext> {
        unreachable!()
    }

    fn reported_plan_mode(&self, _: &str) -> Option<bool> {
        unreachable!()
    }

    fn end_command_terminal(&self, _: &str) {
        unreachable!()
    }

    fn end_shell_pane(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl SafePointReader for LiveSessions {
    fn automated_keys_blocker(&self, session_id: &str) -> Option<String> {
        self.fake.quiet("blocker", session_id)
    }

    fn open_work(&self, session_id: &str) -> OpenWork {
        self.fake.quiet("open-work", session_id).unwrap_or_default()
    }

    fn activity_stats_snapshot(&self, session_id: &str) -> Option<ActivityStatsSnapshot> {
        let depth: Option<u32> = self.fake.quiet("subagents", session_id);
        let snapshot = json!({
            "sessionId": session_id,
            "activity": "idle",
            "reason": { "kind": "idle", "since": 0 },
            "pendingToolCount": 0,
            "subagentDepth": depth.unwrap_or_default(),
            "backgroundShellIds": [],
            "anonymousBackgroundShellCount": 0,
            "exemptBackgroundShellIds": [],
            "turnActive": false,
            "permissionPending": false,
            "permissionAwaitedToolId": null,
            "permissionWaitKind": null,
            "msSinceLastSignal": null,
            "lastSignalAt": null,
            "lastPtyOutputAt": null,
            "msSincePtyOutput": null,
            "pendingIdleArmed": false,
            "needsUserSince": null,
            "idleHintPending": false,
            "retryFailurePending": false,
            "recentTransitions": [],
            "compensationCounters": {
                "staleThinking": 0,
                "bgShellHatch": 0,
                "stuckPendingTools": 0,
                "forceThinking": 0,
                "forceIdle": 0,
                "unmatchedBgShellEnd": 0,
                "ignoredInnerSubagentStop": 0,
                "duplicateSubagentStop": 0,
                "duplicateSubagentStart": 0,
                "internalAgentToolEvent": 0,
                "stuckSubagent": 0,
            },
            "recentPtyChunks": [],
        });
        Some(serde_json::from_value(snapshot).unwrap())
    }

    fn pending_draft(&self, session_id: &str) -> Option<String> {
        self.fake.quiet("draft", session_id)
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.fake.quiet("activity", session_id)
    }
}

impl AccountSessions for LiveSessions {
    fn events(&self) -> &Events {
        &self.events
    }

    fn repoint_account(&self, home_account_id: &str, to_account_id: &str) -> usize {
        let moved: Option<usize> = self
            .fake
            .tell("repoint", json!([home_account_id, to_account_id]));
        moved.unwrap_or_default()
    }

    fn read_pending_draft(&self, session_id: &str) -> LocalBoxFuture<'static, Option<String>> {
        let draft = self.fake.later("read-draft", json!([session_id]));
        Box::pin(async move { draft.await.unwrap().as_str().map(str::to_owned) })
    }

    fn set_account_home_resolver(&self, resolver: HomeResolver) {
        self.home_of.replace(Some(resolver));
    }
}

/// Starts sessions again, and picks files.
pub(in crate::tests) struct Starts(pub(in crate::tests) Rc<FakeApp>);

impl TaskRestarts for Starts {
    fn restart(
        &self,
        project_id: &str,
        project_path: &str,
        task_id: &str,
        request: RestartRequest,
    ) -> LocalBoxFuture<'static, SettingsRestart> {
        let RestartRequest {
            phase,
            resume_prompt,
            account_id,
            session_start_context,
        } = request;
        let request = json!({
            "phase": phase.as_str(),
            "prompt": resume_prompt,
            "account": account_id,
            "context": session_start_context,
        });
        let asked = json!([task_id, project_id, project_path, request]);
        let answer = self.0.later("restart", asked);
        let (fake, project_id, task_id) =
            (self.0.clone(), project_id.to_owned(), task_id.to_owned());
        Box::pin(async move {
            let answer = answer.await.unwrap();
            if let Some(session) = answer["session"].as_str() {
                let statement =
                    format!("UPDATE tasks SET session_id = '{session}' WHERE id = '{task_id}'");
                fake.execute(&project_id, &statement);
            }
            if answer["sessions"].is_array() {
                fake.now_answers("sessions", answer["sessions"].clone());
            }
            match answer["reason"].as_str() {
                Some(reason) => SettingsRestart::Declined(reason.to_owned()),
                None => SettingsRestart::Restarted,
            }
        })
    }
}

impl Starts {
    fn moved(
        &self,
        name: &str,
        of: &str,
        to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>> {
        let AgentMove {
            account_id,
            prompt,
            still_safe,
            session_start_context,
        } = to;
        self.0.bench.log(json!(["still-safe", still_safe()]));
        let asked = json!([of, account_id, prompt, session_start_context]);
        let outcome = self.0.later(name, asked);
        Box::pin(async move {
            let outcome = outcome.await?;
            Ok(match outcome.as_str() {
                _ if !still_safe() => RestartOutcome::Deferred,
                Some("moved") => RestartOutcome::Moved,
                Some("failed") => RestartOutcome::Failed,
                _ => unreachable!("{outcome}"),
            })
        })
    }
}

impl AgentRestarts for Starts {
    fn command_terminal(
        &self,
        session_id: &str,
        to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>> {
        self.moved("move-terminal", session_id, to)
    }

    fn workflow_agent(
        &self,
        workflow_id: &str,
        to: AgentMove,
    ) -> LocalBoxFuture<'static, Result<RestartOutcome, Failure>> {
        self.moved("move-workflow-agent", workflow_id, to)
    }
}

impl KeyFilePicker for Starts {
    fn pick(&self) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        let picked = self.0.later("pick", json!([]));
        Box::pin(async move { Ok(picked.await?["filePaths"][0].as_str().map(str::to_owned)) })
    }
}
