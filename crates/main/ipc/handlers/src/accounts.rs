//! `accounts.ts`: the messages of Settings > Accounts, and the accounts of the agents while the app runs.
//!
//! [`AccountMessages`] makes the parts of `kangentic-accounts` and joins them: the list itself, the usage reads, the
//! sign-ins, and the three ways a running session gets to another account. `hosts` is what those parts ask of the
//! app, and `moves` starts a session again on another account.

mod hosts;
mod moves;
mod parts;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, join_all};
use indexmap::IndexMap;
use kangentic_accounts::login::login_watch::{AccountLoginWatch, WatchLoginFile, WatchedLoginFile};
use kangentic_accounts::login::{AccountLoginRunner, LoginMachine};
use kangentic_accounts::moves::continuation::AccountContinuation;
use kangentic_accounts::moves::order::multi_account_agents;
use kangentic_accounts::moves::order_follow::AutomaticOrderFollower;
use kangentic_accounts::moves::session_move::{
    MoveOrigin, MoveRequestOutcome, SessionAccountMover,
};
use kangentic_accounts::moves::task_switch::TaskAccountSwitcher;
use kangentic_accounts::report::{
    AccountProblem, AccountProblemFacts, caught_of, scrub_failure_detail,
};
use kangentic_accounts::service::{AccountService, AddKeyFileRefusal, PlanOutcome, SignInEnd};
use kangentic_accounts::usage::{AccountUsageRefresher, UsageRefreshScope};
use kangentic_agent_launch::accounts::AgentAccountSupport;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::AccountHome;
use kangentic_shared_domain::agent::account_display_name;
use kangentic_shared_types::{
    AgentAccountKeyFileResult, AgentAccountKeyFileResultFailedReason, AgentAccountKind,
    AgentAccountLoginEnded, AgentAccountLoginRequest, AgentAccountLoginStart,
    AgentAccountLoginStartFailedReason, AgentAccountOrderMode, AgentAccountPlanCheckResult,
    AgentAccountPlanCheckResultOutcome, AgentAccountSwitchResult, AgentAccountsList, EventType, Is,
    Number, Session, SessionEvent, SessionUsage, ipc,
};
use serde_json::{Value, json};

use self::hosts::Host;
use self::moves::ToolEnd;
pub use self::parts::{
    AccountAgent, AccountAgents, AccountHomes, AccountMachine, AccountOutside, AccountParts,
    AccountRows, AccountSessions, AccountSettings, AgentMove, AgentRestarts, KeyFilePicker,
    SavedAccounts, TaskRestarts, ThisComputer,
};
use crate::app::Failure;
use crate::main_thread::MainThread;
use crate::register_all::detached::detach;
use crate::register_all::send_to_renderer::send_to_renderer;

/// How long after a move a turn that fails still counts as the move's.
const TURN_AFTER_MOVE_WINDOW_MS: i64 = 10 * 60 * 1000;

type TurnListener = Rc<dyn Fn(&str) + Send + Sync>;
/// The answer of [`AccountMessages::refresh_usage`], which more than one page can wait for.
pub type UsageRefresh = Shared<LocalBoxFuture<'static, Result<(), Caught>>>;

/// The accounts of the agents. The app has one, made before anything can start an agent.
pub struct AccountMessages {
    parts: AccountParts,
    outside: AccountOutside,
    service: AccountService,
    usage: AccountUsageRefresher,
    logins: AccountLoginRunner,
    login_files: AccountLoginWatch,
    switcher: Arc<TaskAccountSwitcher>,
    continuation: AccountContinuation,
    follower: AutomaticOrderFollower,
    mover: SessionAccountMover,
    background: Weak<Self>,
    /// When the session of each task last moved to another account.
    moved_tasks: RefCell<HashMap<String, i64>>,
    last_tool_end: RefCell<HashMap<String, ToolEnd>>,
    /// The last tool call of each session whose results its transcript was read to have.
    results_written: RefCell<HashMap<String, String>>,
    turn_listeners: RefCell<IndexMap<u64, TurnListener>>,
    last_turn_listener: Cell<u64>,
    refresh_in_flight: RefCell<Option<UsageRefresh>>,
    is_stopped: Cell<bool>,
    listening: RefCell<Vec<Subscription>>,
}

impl fmt::Debug for AccountMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountMessages")
            .finish_non_exhaustive()
    }
}

/// Writes down a failure that nobody is told of. In the original it reaches nobody either, except as an error that
/// nothing caught.
fn only_logged<E: fmt::Display>(what: &str, result: Result<(), E>) {
    if let Err(error) = result {
        tracing::error!("[ACCOUNTS] {what} failed: {error}");
    }
}

impl AccountOutside {
    /// `accountsReporter.report(error, { tags: { stage } })`
    fn report(&self, stage: &'static str, error: &(dyn Error + 'static)) {
        let details = ChokepointDetails {
            tags: Tags::from_iter([("stage".to_owned(), stage.to_owned())]),
            ..ChokepointDetails::default()
        };
        self.reports.failures.report(&caught_of(error), details);
    }

    fn problem(&self, problem: AccountProblem, agent: &str, detail: Option<&str>) {
        let detail =
            detail.map(|detail| ("detail".to_owned(), json!(scrub_failure_detail(detail))));
        let facts = AccountProblemFacts::from_iter(detail);
        self.reports
            .problem(problem, agent, facts, None, &Tags::new());
    }
}

/// `parseLoginRequest`
fn login_request(request: &Value) -> Option<AgentAccountLoginRequest> {
    let text = |name| request.get(name).and_then(Value::as_str).map(str::to_owned);
    if let Some(account_id) = text("accountId") {
        return Some(AgentAccountLoginRequest::AccountId { account_id });
    }
    text("agent").map(|agent| AgentAccountLoginRequest::Agent { agent })
}

const fn login_failed(
    reason: AgentAccountLoginStartFailedReason,
    message: Option<String>,
) -> AgentAccountLoginStart {
    AgentAccountLoginStart::Failed {
        ok: Is,
        reason,
        message,
    }
}

const fn key_file_failed(
    reason: AgentAccountKeyFileResultFailedReason,
) -> AgentAccountKeyFileResult {
    AgentAccountKeyFileResult::Failed { ok: Is, reason }
}

impl AccountMessages {
    /// `registerAccountHandlers`, without the messages, which are the methods here.
    pub fn new(
        parts: AccountParts,
        outside: AccountOutside,
        login: LoginMachine,
        watch: WatchLoginFile,
    ) -> Rc<Self> {
        let runtime = parts.runtime.clone();
        debug_assert_eq!(
            runtime.runtime_flavor(),
            tokio::runtime::RuntimeFlavor::CurrentThread,
            "the accounts have to run on the app's own thread"
        );
        let app = Rc::new_cyclic(|weak: &Weak<Self>| {
            let main = MainThread::of_weak(weak.clone(), &*parts.background);
            let host = Arc::new(Host {
                outside: outside.clone(),
                main: main.clone(),
            });
            let reports = &outside.reports;
            let changed = move |account_id: &str| {
                let account_id = account_id.to_owned();
                main.tell(move |app| only_logged("login check", app.check_home(Some(&account_id))));
            };
            Self {
                service: AccountService::new(
                    host.clone(),
                    reports.clone(),
                    outside.platform,
                    outside.config_dir.clone(),
                    runtime.clone(),
                ),
                usage: AccountUsageRefresher::new(
                    host.clone(),
                    Some(reports.clone()),
                    runtime.clone(),
                ),
                logins: AccountLoginRunner::new(host.clone(), login, runtime.clone()),
                login_files: AccountLoginWatch::new(Arc::new(changed), watch),
                switcher: Arc::new(TaskAccountSwitcher::new(host.clone(), runtime.clone())),
                continuation: AccountContinuation::new(
                    host.clone(),
                    reports.clone(),
                    runtime.clone(),
                ),
                follower: AutomaticOrderFollower::new(host.clone(), runtime.clone()),
                mover: SessionAccountMover::new(host, runtime),
                background: weak.clone(),
                parts,
                outside,
                moved_tasks: RefCell::default(),
                last_tool_end: RefCell::default(),
                results_written: RefCell::default(),
                turn_listeners: RefCell::default(),
                last_turn_listener: Cell::default(),
                refresh_in_flight: RefCell::default(),
                is_stopped: Cell::default(),
                listening: RefCell::default(),
            }
        });
        app.listen();
        app.usage.start();
        app
    }

    fn listen(self: &Rc<Self>) {
        let outside = self.outside.clone();
        // A report about the id of a conversation asks which home the login that the session read is in.
        let home_of = move |account_id: &str| match outside.account(account_id) {
            Ok(Some(account)) => account
                .folder_path
                .map_or(AccountHome::Default, AccountHome::At),
            Ok(None) | Err(_) => AccountHome::Unknown,
        };
        self.parts
            .sessions
            .set_account_home_resolver(Box::new(home_of));
        let main = MainThread::of(self, &*self.parts.background);
        let changed = move || main.tell(|app| only_logged("order", app.settings_changed()));
        self.parts
            .config_changes
            .set_listener(Some(Arc::new(changed)));

        let kinds = [
            EventKind::Usage,
            EventKind::TurnEnded,
            EventKind::Event,
            EventKind::SessionRemoved,
            EventKind::Activity,
        ];
        let listening = kinds.map(|kind| {
            let app = self.background.clone();
            self.parts.sessions.events().on(kind, move |event| {
                if let Some(app) = app.upgrade() {
                    app.heard(event);
                }
            })
        });
        self.listening.borrow_mut().extend(listening);
    }

    /// `getAccountService`: what every start of an agent asks for its account.
    #[must_use]
    pub const fn service(&self) -> &AccountService {
        &self.service
    }

    /// What `switchTaskAccount` asks. `None` once the accounts are stopped.
    #[must_use]
    pub fn task_switcher(&self) -> Option<Arc<TaskAccountSwitcher>> {
        (!self.is_stopped.get()).then(|| self.switcher.clone())
    }

    /// Whether a session waits at its usage limit, for the parts that act on an agent that does nothing. None does once the
    /// accounts are stopped. It does not keep them.
    #[must_use]
    pub fn limit_wait(&self) -> Rc<dyn Fn(&str) -> bool> {
        let app = self.background.clone();
        Rc::new(move |session_id| {
            app.upgrade().is_some_and(|app| {
                !app.is_stopped.get() && app.continuation.is_waiting_at_limit(session_id)
            })
        })
    }

    /// `stopAccounts`: the app quits. Ends the timers, and any sign-in that is open.
    pub fn stop(&self) {
        self.usage.dispose();
        self.logins.dispose();
        self.login_files.dispose();
        self.switcher.dispose();
        self.mover.dispose();
        self.is_stopped.set(true);
        self.parts.config_changes.set_listener(None);
    }

    fn push(&self, channel: &str, values: Vec<Value>) -> Result<(), Failure> {
        send_to_renderer(&*self.parts.window, &*self.parts.push_log, channel, values)
    }

    /// `setImmediate`: does the work once what runs now is over.
    fn soon(&self, work: impl FnOnce(&Self) + 'static) {
        let app = self.background.clone();
        self.parts.background.spawn(Box::pin(async move {
            if let Some(app) = app.upgrade() {
                work(&app);
            }
        }));
    }

    fn session(&self, session_id: &str) -> Option<Session> {
        let sessions = self.parts.sessions.list();
        sessions
            .into_iter()
            .find(|session| session.id == session_id)
    }

    /// The list changed. Other files may be worth watching now, and an account may be free for a session that waits.
    fn notify_changed(&self) -> Result<(), Failure> {
        self.push(ipc::ACCOUNTS_CHANGED, Vec::new())?;
        self.sync_login_watch()?;
        // It goes on without anybody waiting for it.
        drop(self.continuation.recheck());
        Ok(())
    }

    /// The settings name another order. The list is shown again, and sessions go to the account that is first now.
    /// Manual order keeps no account that Switch to picked.
    fn settings_changed(&self) -> Result<(), Failure> {
        let is_manual =
            self.outside.settings.accounts().order_mode == AgentAccountOrderMode::Manual;
        // A pick that is dropped has told of the change already.
        if !(is_manual && self.service.clear_picks()?) {
            self.notify_changed()?;
        }
        Ok(self.follower.evaluate()?)
    }

    /// Looks whether another login is in the account's home now. An agent with one account runs as whatever its CLI
    /// is signed in to, so nothing is read for it.
    fn check_home(&self, account_id: Option<&str>) -> Result<(), Failure> {
        let Some(account_id) = account_id.filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        let Some(account) = self.outside.account(account_id)? else {
            return Ok(());
        };
        let accounts = self
            .outside
            .rows(|rows| rows.list_for_agent(&account.agent))?;
        if multi_account_agents(&accounts).contains(&account.agent) {
            drop(self.usage.check_home(account_id));
        }
        Ok(())
    }

    /// Watches the login file of every home of an agent with two accounts or more.
    fn sync_login_watch(&self) -> Result<(), Failure> {
        if self.is_stopped.get() {
            return Ok(());
        }
        let accounts = self.outside.rows(|rows| rows.list())?;
        let with_more = multi_account_agents(&accounts);
        let mut files = Vec::new();
        for account in &accounts {
            if !with_more.contains(&account.agent) || account.kind == AgentAccountKind::KeyFile {
                continue;
            }
            let support = self.outside.support(&account.agent);
            let Some(AgentAccountSupport::Folder(support)) = support.as_deref() else {
                continue;
            };
            let is_folder = account.kind == AgentAccountKind::Folder;
            let folder = account.folder_path.as_deref().filter(|_| is_folder);
            let Some(login_files) = &support.login_files else {
                continue;
            };
            if is_folder && folder.is_none_or(str::is_empty) {
                continue;
            }
            files.extend(
                login_files(folder)
                    .into_iter()
                    .map(|file_path| WatchedLoginFile {
                        account_id: account.id.clone(),
                        file_path,
                    }),
            );
        }
        self.login_files.sync(&files);
        Ok(())
    }

    fn heard(&self, event: &ManagerEvent) {
        match event {
            ManagerEvent::Usage { usage, .. } => self.record_usage(usage),
            ManagerEvent::Event { session_id, event } => self.heard_agent(session_id, event),
            ManagerEvent::Activity { session_id, .. } => self.check_move_soon(session_id),
            ManagerEvent::TurnEnded(turn) => {
                self.continuation.note_answered(&turn.session_id);
                self.check_home_of(&turn.session_id);
                self.check_move_soon(&turn.session_id);
                // A listener may take itself away.
                let listeners: Vec<TurnListener> =
                    self.turn_listeners.borrow().values().cloned().collect();
                for listener in listeners {
                    listener(&turn.session_id);
                }
            }
            ManagerEvent::SessionRemoved { session_id, .. } => {
                self.continuation.forget_session(session_id);
                // The session is still known here, and it ended on this home.
                self.check_home_of(session_id);
                self.mover.forget(session_id);
                self.last_tool_end.borrow_mut().remove(session_id);
                self.results_written.borrow_mut().remove(session_id);
            }
            _ => {}
        }
    }

    fn check_home_of(&self, session_id: &str) {
        let home = self.parts.sessions.home_account_id(session_id);
        only_logged("login check", self.check_home(home.as_deref()));
    }

    /// Looks whether a session that waits to move can do so, once everybody has heard what happened.
    fn check_move_soon(&self, session_id: &str) {
        if self.mover.is_pending(session_id) {
            let session_id = session_id.to_owned();
            self.soon(move |app| app.mover.check(&session_id));
        }
    }

    /// Each account keeps its last usage, which shows while no session runs on it.
    fn record_usage(&self, usage: &SessionUsage) {
        let windows = usage.rate_limits.as_deref().unwrap_or_default();
        if let Err(error) = self.service.record_usage(windows) {
            // The account keeps the usage it had.
            self.outside.report("usage_record", &error);
            tracing::warn!("[ACCOUNTS] Could not record usage: {error}");
        }
    }

    fn heard_agent(&self, session_id: &str, event: &SessionEvent) {
        let id = session_id.to_owned();
        match event.r#type.known() {
            // Not now: whoever started the session may still have the task's lock, which a move takes.
            Some(EventType::SessionStart) => {
                self.soon(move |app| drop(app.continuation.on_session_started(&id)));
            }
            // Its own agent's alone, because a subagent's call can come from an answer before the limit.
            Some(EventType::ToolStart)
                if event.subagent_id.as_deref().is_none_or(str::is_empty) =>
            {
                self.continuation.note_answered(session_id);
            }
            Some(kind @ (EventType::TurnFailed | EventType::TurnRetrying)) => {
                let detail = event.detail.clone().unwrap_or_default();
                if kind == EventType::TurnFailed {
                    self.report_turn_failure(session_id, &detail);
                    self.mark_if_plan_refused(session_id, &detail);
                }
                self.soon(move |app| drop(app.continuation.on_turn_failure(&id, &detail)));
            }
            _ => {}
        }
        self.note_tool_calls(session_id, event);
        self.check_move_soon(session_id);
    }

    /// Reports a turn that failed because its conversation belongs to another account, and any that failed soon
    /// after a move, which is how an agent that nobody could try first shows that it refuses one.
    fn report_turn_failure(&self, session_id: &str, detail: &str) {
        let session = self.session(session_id);
        let agent = self.parts.sessions.agent_name(session_id);
        let (Some(session), Some(agent)) = (session, agent.filter(|agent| !agent.is_empty()))
        else {
            return;
        };
        let has_account = session.account_id.is_some_and(|id| !id.is_empty());
        if session.transient == Some(true) || !has_account {
            return;
        }
        let support = self.outside.support(&agent);
        if let Some(AgentAccountSupport::Folder(support)) = support.as_deref()
            && let Some(is_refusal) = &support.is_conversation_refusal
            && is_refusal(detail)
        {
            let problem = AccountProblem::ConversationRefused;
            self.outside.problem(problem, &agent, Some(detail));
            return;
        }
        let Some(moved_at) = self.moved_tasks.borrow_mut().remove(&session.task_id) else {
            return;
        };
        if self.outside.clock.now_ms() - moved_at <= TURN_AFTER_MOVE_WINDOW_MS {
            let problem = AccountProblem::TurnFailedAfterMove;
            self.outside.problem(problem, &agent, Some(detail));
        }
    }

    /// Marks the account when the provider refused it, whatever the session was for, so that no session starts on it.
    fn mark_if_plan_refused(&self, session_id: &str, detail: &str) {
        let account_id = self
            .session(session_id)
            .and_then(|session| session.account_id);
        let agent = self.parts.sessions.agent_name(session_id);
        let (Some(account_id), Some(agent)) = (account_id, agent) else {
            return;
        };
        if account_id.is_empty() || !self.outside.is_plan_refusal(&agent, detail) {
            return;
        }
        if let Err(error) = self.service.note_plan_refused(&account_id, detail) {
            // Sessions go on to start there.
            self.outside.report("plan_refusal", &error);
            tracing::warn!("[ACCOUNTS] Could not mark a refused account: {error}");
        }
    }

    /// The terminal of a sign-in is gone. Finds out who signed in, and tells the window.
    fn sign_in_ended(self: &Rc<Self>, login_id: String, account_id: &str, cancelled: bool) {
        let agent = match self.outside.account(account_id) {
            Ok(account) => account.map(|account| account.agent),
            Err(error) => {
                only_logged("sign-in end", Err(error));
                return;
            }
        };
        let end = self.service.complete_login(account_id);
        let app = self.clone();
        detach(&*self.parts.background, async move {
            let end = match end.await {
                Ok(end) => {
                    let is_nobody = end.account.is_none() && end.duplicate_of.is_none();
                    let agent = agent.filter(|agent| !agent.is_empty() && is_nobody && !cancelled);
                    // The CLI ended by itself, and there is no login. For an agent that nobody could try, the app
                    // may look for it in the wrong place.
                    if let Some(agent) = agent.filter(|agent| app.service.is_unproven(agent)) {
                        let problem = AccountProblem::SignInNotRecognized;
                        app.outside.problem(problem, &agent, None);
                    }
                    end
                }
                Err(error) => {
                    // The page closes without an account, and without a reason.
                    app.outside.report("login_complete", &error);
                    tracing::warn!("[ACCOUNTS] Could not read who signed in: {error}");
                    SignInEnd::default()
                }
            };
            app.tell_sign_in_end(login_id, end, cancelled);
        });
    }

    fn tell_sign_in_end(&self, login_id: String, end: SignInEnd, cancelled: bool) {
        let SignInEnd {
            account,
            duplicate_of,
        } = end;
        let signed_in = account.as_ref().map(|account| account.id.clone());
        let ended = AgentAccountLoginEnded {
            login_id,
            account,
            duplicate_of,
            cancelled,
        };
        let told = self.push(ipc::ACCOUNTS_LOGIN_ENDED, vec![json!(ended)]);
        let was_told = told.is_ok();
        only_logged("sign-in end", told);
        if let Some(account_id) = signed_in.filter(|_| was_told) {
            // Its row starts with its usage.
            drop(self.usage.refresh_account(&account_id, true));
        }
    }

    /// `ACCOUNTS_LIST`
    ///
    /// # Errors
    /// When the accounts cannot be read, as for every message here that can fail and says no more.
    pub async fn list(&self) -> Result<AgentAccountsList, Failure> {
        (self.outside.homes_settled)().await;
        Ok(self.service.list_for_tab().await?)
    }

    /// `ACCOUNTS_START_LOGIN`: signs in to a new account of an agent, or to one that is there.
    ///
    /// # Errors
    /// When the row that was made for a sign-in that did not start cannot be taken away.
    pub async fn start_login(&self, request: &Value) -> Result<AgentAccountLoginStart, Failure> {
        let Some(request) = login_request(request) else {
            return Ok(login_failed(
                AgentAccountLoginStartFailedReason::Unsupported,
                None,
            ));
        };
        (self.outside.homes_settled)().await;
        let mut created = None;
        match self.try_login(request, &mut created).await {
            Ok(started) => Ok(started),
            Err(error) => {
                // The page only says that it did not start.
                self.outside.report("login_start", &*error);
                tracing::warn!("[ACCOUNTS] Could not start a sign-in: {error}");
                if let Some(created) = created {
                    self.service.remove(&created)?;
                }
                let message = error.to_string();
                let first_line = message.split('\n').next().map(str::to_owned);
                Ok(login_failed(
                    AgentAccountLoginStartFailedReason::Failed,
                    first_line,
                ))
            }
        }
    }

    /// `created` is the row this sign-in made, which goes when the sign-in does not start.
    async fn try_login(
        &self,
        request: AgentAccountLoginRequest,
        created: &mut Option<String>,
    ) -> Result<AgentAccountLoginStart, Failure> {
        let (account, is_new) = match request {
            AgentAccountLoginRequest::AccountId { account_id } => {
                (self.outside.account(&account_id)?, false)
            }
            AgentAccountLoginRequest::Agent { agent } => {
                (self.service.create_folder_account(&agent).await?, true)
            }
        };
        let Some(account) = account.filter(|account| account.kind != AgentAccountKind::KeyFile)
        else {
            return Ok(login_failed(
                AgentAccountLoginStartFailedReason::Unsupported,
                None,
            ));
        };
        if is_new {
            *created = Some(account.id.clone());
        }
        let Some(command) = self.service.login_command(&account.id).await? else {
            if let Some(created) = created {
                self.service.remove(created)?;
            }
            return Ok(login_failed(
                AgentAccountLoginStartFailedReason::NoCli,
                None,
            ));
        };
        let login_id = self.logins.start(&account.id, command).await?;
        Ok(AgentAccountLoginStart::Ok {
            ok: Is,
            login_id,
            account_id: account.id,
        })
    }

    /// `ACCOUNTS_LOGIN_BACKLOG`: the end of what a sign-in printed.
    #[must_use]
    pub fn login_backlog(&self, login_id: &Value) -> String {
        let login_id = login_id.as_str();
        login_id.map_or_else(String::new, |login_id| self.logins.backlog(login_id))
    }

    /// `ACCOUNTS_LOGIN_INPUT`
    pub fn login_input(&self, login_id: &Value, data: &Value) {
        if let (Some(login_id), Some(data)) = (login_id.as_str(), data.as_str()) {
            self.logins.write(login_id, data);
        }
    }

    /// `ACCOUNTS_LOGIN_RESIZE`
    pub fn login_resize(&self, login_id: &Value, cols: &Value, rows: &Value) {
        if let (Some(login_id), Some(cols), Some(rows)) =
            (login_id.as_str(), cols.as_f64(), rows.as_f64())
        {
            self.logins
                .resize(login_id, Number::new(cols), Number::new(rows));
        }
    }

    /// `ACCOUNTS_CANCEL_LOGIN`
    pub fn cancel_login(&self, login_id: &Value) {
        if let Some(login_id) = login_id.as_str() {
            self.logins.cancel(login_id);
        }
    }

    /// `ACCOUNTS_ADD_KEY_FILE`: asks the user for a file of keys, and adds it as an account. `None` when they
    /// picked none.
    pub async fn add_key_file(
        &self,
        agent: &Value,
    ) -> Result<Option<AgentAccountKeyFileResult>, Failure> {
        type Reason = AgentAccountKeyFileResultFailedReason;
        let Some(agent) = agent.as_str() else {
            return Ok(Some(key_file_failed(Reason::Unsupported)));
        };
        let Some(picked) = self.parts.key_files.pick().await? else {
            return Ok(None);
        };
        Ok(Some(
            match self.service.add_key_file_account(agent, &picked)? {
                Ok(account) => AgentAccountKeyFileResult::Ok { ok: Is, account },
                Err(refusal) => key_file_failed(match refusal {
                    AddKeyFileRefusal::Unsupported => Reason::Unsupported,
                    AddKeyFileRefusal::Unreadable => Reason::Unreadable,
                    AddKeyFileRefusal::NoKeys => Reason::NoKeys,
                    AddKeyFileRefusal::Duplicate => Reason::Duplicate,
                }),
            },
        ))
    }

    /// `ACCOUNTS_REMOVE`
    pub fn remove(&self, account_id: &Value) -> Result<bool, Failure> {
        match account_id.as_str() {
            Some(account_id) => Ok(self.service.remove(account_id)?),
            None => Ok(false),
        }
    }

    /// `ACCOUNTS_REORDER`: a drag, which is only about the sessions that start from now on.
    pub fn reorder(&self, agent: &Value, ordered_ids: &Value) -> Result<(), Failure> {
        if let (Some(agent), Some(ordered_ids)) = (agent.as_str(), ordered_ids.as_array()) {
            let ordered_ids = ordered_ids.iter().filter_map(Value::as_str);
            let ordered_ids: Vec<String> = ordered_ids.map(str::to_owned).collect();
            self.service.reorder(agent, &ordered_ids)?;
        }
        Ok(())
    }

    /// `ACCOUNTS_SWITCH_TO`: puts the account first, and moves the agent's running sessions to it, each as soon as
    /// that loses nothing. The answer comes once each session was looked at.
    pub async fn switch_to(&self, account_id: &Value) -> Result<AgentAccountSwitchResult, Failure> {
        let account_id = match account_id.as_str() {
            Some(account_id) if self.service.switch_to(account_id)? => account_id,
            _ => {
                return Ok(AgentAccountSwitchResult {
                    ok: false,
                    agent: None,
                    account_name: None,
                    moved: Number::ZERO,
                    pending: Number::ZERO,
                    failed: Number::ZERO,
                });
            }
        };
        let account = self.outside.account(account_id)?;
        let agent = account.as_ref().map(|account| account.agent.as_str());
        let mut outcome = MoveRequestOutcome::default();
        if let Some(agent) = agent.filter(|agent| !agent.is_empty()) {
            // The follower knows this one as the first, so it asks for no second move there.
            self.follower.note_top(agent, account_id);
            // An agent whose conversations stay on their account keeps its sessions where they are.
            if self.outside.sessions_can_move(agent) == Some(true) {
                outcome = self
                    .mover
                    .request(agent, account_id, MoveOrigin::Switch)?
                    .await?;
            }
        }
        Ok(AgentAccountSwitchResult {
            ok: true,
            agent: agent.map(str::to_owned),
            account_name: account
                .as_ref()
                .and_then(account_display_name)
                .map(str::to_owned),
            moved: outcome.moved.into(),
            pending: outcome.pending.into(),
            failed: outcome.failed.into(),
        })
    }

    /// `ACCOUNTS_REFRESH_USAGE`: reads who is signed in to each account, then its usage. Two pages that ask at the
    /// same time get the same answer.
    pub fn refresh_usage(self: &Rc<Self>) -> UsageRefresh {
        if let Some(refresh) = &*self.refresh_in_flight.borrow() {
            return refresh.clone();
        }
        let app = self.clone();
        let refresh = async move {
            let refreshed = app.refresh_every_account().await;
            app.refresh_in_flight.take();
            refreshed.map_err(|error| caught_of(&*error))
        };
        let refresh = refresh.boxed_local().shared();
        *self.refresh_in_flight.borrow_mut() = Some(refresh.clone());
        // It goes on when nobody waits for it.
        detach(&*self.parts.background, refresh.clone().map(drop));
        refresh
    }

    async fn refresh_every_account(&self) -> Result<(), Failure> {
        let accounts = self.outside.rows(|rows| rows.list())?;
        let with_login = accounts
            .iter()
            .filter(|account| account.kind != AgentAccountKind::KeyFile);
        let reads = with_login.map(|account| {
            let read = self.service.refresh_identity(&account.id);
            async move {
                if let Err(error) = read.await {
                    // The account keeps its state, and its usage is read all the same.
                    self.outside.report("sign_in_read", &error);
                }
            }
        });
        join_all(reads).await;
        Ok(self.usage.refresh_all(UsageRefreshScope::Requested).await?)
    }

    /// `ACCOUNTS_CHECK_PLAN`: asks the provider now whether it takes the account. An account that is gone has no
    /// agent in the answer.
    ///
    /// # Errors
    /// When the provider gave no answer, too.
    pub async fn check_plan(
        &self,
        account_id: &Value,
    ) -> Result<AgentAccountPlanCheckResult, Failure> {
        let Some(account_id) = account_id.as_str() else {
            let message = "accounts:checkPlan takes an account id";
            return Err(Caught::named("TypeError", message).into());
        };
        let outcome = self.service.check_plan(account_id).await?;
        let account = self.outside.account(account_id)?;
        Ok(AgentAccountPlanCheckResult {
            outcome: match outcome {
                PlanOutcome::Answered => AgentAccountPlanCheckResultOutcome::Answered,
                PlanOutcome::Refused => AgentAccountPlanCheckResultOutcome::Refused,
            },
            account_name: account
                .as_ref()
                .and_then(account_display_name)
                .map(str::to_owned),
            agent: account.map(|account| account.agent),
        })
    }
}
