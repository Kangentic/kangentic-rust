//! What the parts of `kangentic-accounts` ask of the app. They do so from any thread, and the app's own state is on
//! one.

use std::rc::Rc;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use kangentic_accounts::homes::folder::{
    AccountFolderReport, FolderDisk, FolderError, ProvisionInput,
};
use kangentic_accounts::homes::inherited_home::DefaultHomeOrigin;
use kangentic_accounts::login::AccountLoginListener;
use kangentic_accounts::moves::continuation::{
    AccountContinuationHost, LimitedSession, NotMoved, UsageFreshness,
};
use kangentic_accounts::moves::order::multi_account_agents;
use kangentic_accounts::moves::order_follow::AutomaticOrderFollowerHost;
use kangentic_accounts::moves::session_move::{
    MoveOrigin, MoveRequestOutcome, RestartOutcome, RunningSession, SafePoint,
    SessionAccountMoverHost,
};
use kangentic_accounts::moves::task_switch::{
    Listening, SessionToRestart, SwitchableSession, TaskAccountSwitchHost,
};
use kangentic_accounts::report::caught_of;
use kangentic_accounts::service::listed_agents::{
    listed_agents_path, read_listed_agents_file, write_listed_agents_file,
};
use kangentic_accounts::service::{AccountAdapter, AccountServiceHost};
use kangentic_accounts::usage::{AccountUsageHost, READ_BEFORE_RANKING_TIMEOUT};
use kangentic_agent_common::agent::cli::agent_detector::{AgentInfo, DetectOptions};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::{
    AccountSupportBase, AgentAccountSupport, AnyError, sessions_can_move,
};
use kangentic_config::outside::Later;
use kangentic_db_repositories::AgentAccountRepository;
use kangentic_pty_host::scheduling_gap::GapSource;
use kangentic_shared_domain::agent::{ListedAgent, account_display_name};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentAccount, AgentAccountContinuationReason, AgentAccountSwitched, AgentAccountsAllFull,
    AgentAccountsConfig, AgentAccountsFollowing, Number, SessionStatus, ipc,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::moves::log_restart;
use super::{AccountMessages, AccountOutside, only_logged};
use crate::app::Failure;
use crate::main_thread::MainThread;
use crate::register_all::detached::detach;

/// How long a switch that a task's agent asked for waits for the agent's turn to end. The agent is told to end it,
/// and one that goes on working is moved after this.
const SWITCH_TOOL_TURN_END_BOUND: Duration = Duration::from_mins(2);

/// The app, as every part of the accounts asks it.
pub(super) struct Host {
    pub(super) outside: AccountOutside,
    pub(super) main: MainThread<AccountMessages>,
}

/// The error in a form that any thread may have.
fn sendable(error: &Failure) -> AnyError {
    caught_of(&**error).into()
}

fn base_of(support: &AgentAccountSupport) -> &AccountSupportBase {
    match support {
        AgentAccountSupport::Folder(support) => &support.base,
        AgentAccountSupport::KeyFile(support) => &support.base,
    }
}

impl AccountOutside {
    /// `sessionsCanMove(agentRegistry.get(agent)?.accounts)`
    pub(super) fn sessions_can_move(&self, agent: &str) -> Option<bool> {
        sessions_can_move(self.support(agent).as_deref())
    }

    /// `isPlanRefusal`: whether a turn failed because the provider refuses the account.
    pub(super) fn is_plan_refusal(&self, agent: &str, detail: &str) -> bool {
        let support = self.support(agent);
        let is_refusal = support.and_then(|support| base_of(&support).is_plan_refusal.clone());
        is_refusal.is_some_and(|is_refusal| is_refusal(detail))
    }

    /// `detectCli`: the agent's CLI, or `None` when it is not there. The path and the version are of one look.
    fn cli(
        &self,
        agent: &str,
        is_for_list: bool,
    ) -> Later<Result<Option<Arc<AgentInfo>>, AnyError>> {
        let chosen = self.settings.cli_path(agent);
        // A list starts no CLI, so it may have the answer of an earlier launch.
        let options = DetectOptions {
            allow_remembered: is_for_list,
            ..DetectOptions::default()
        };
        let detection = self.agents.detect(agent, chosen.as_deref(), options);
        Box::pin(async move {
            match detection {
                Some(detection) => Ok(Some(detection.await?).filter(|cli| cli.found)),
                None => Ok(None),
            }
        })
    }

    fn cli_path(&self, agent: &str, is_for_list: bool) -> Later<Result<Option<String>, AnyError>> {
        let cli = self.cli(agent, is_for_list);
        Box::pin(async move { Ok(cli.await?.and_then(|cli| filled(cli.path.clone()))) })
    }
}

fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

impl Host {
    /// Asks the app for work that waits, which begins at once. The answer is `gone` when the app is.
    fn later<Answer: Send + 'static, Work: Future<Output = Answer> + 'static>(
        &self,
        gone: Answer,
        work: impl FnOnce(Rc<AccountMessages>) -> Work + Send + 'static,
    ) -> Later<Answer> {
        let (answer, answered) = oneshot::channel();
        self.main.tell(move |app| {
            let work = work(app.clone());
            detach(&*app.parts.background, async move {
                // Whoever asked can have given up.
                let _unheard = answer.send(work.await);
            });
        });
        Box::pin(async move { answered.await.unwrap_or(gone) })
    }

    fn push(&self, channel: &'static str, value: Value) {
        self.main
            .tell(move |app| only_logged(channel, app.push(channel, vec![value])));
    }

    fn can_move(&self, agent: &str) -> bool {
        self.outside.sessions_can_move(agent) == Some(true)
    }

    fn in_order(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError> {
        let agent = agent.to_owned();
        let ordered = move |app: &Rc<AccountMessages>| app.service.ordered(&agent);
        Ok(self.main.ask(Ok(Vec::new()), ordered)?)
    }

    fn report(&self, stage: &'static str, error: &AnyError) {
        self.outside.report(stage, &**error);
    }
}

impl AccountServiceHost for Host {
    fn with_accounts(&self, work: &mut dyn FnMut(&AgentAccountRepository<'_>)) {
        self.outside.rows.with(work);
    }

    fn adapter(&self, agent: &str) -> Option<AccountAdapter> {
        Some(self.outside.agents.get(agent)?.adapter)
    }

    fn adapters(&self) -> Vec<AccountAdapter> {
        self.outside.agents.all()
    }

    fn config(&self) -> AgentAccountsConfig {
        self.outside.settings.accounts()
    }

    fn write_config(&self, next: AgentAccountsConfig) {
        self.outside.settings.save_accounts(&next);
    }

    fn disk(&self) -> &dyn FolderDisk {
        self.outside.homes.disk()
    }

    fn refresh_folder(
        &self,
        input: ProvisionInput,
    ) -> Later<Result<AccountFolderReport, FolderError>> {
        self.outside.homes.provision(input)
    }

    fn cli_path(&self, agent: &str) -> Later<Result<Option<String>, AnyError>> {
        self.outside.cli_path(agent, false)
    }

    fn listed_cli_path(&self, agent: &str) -> Later<Result<Option<String>, AnyError>> {
        self.outside.cli_path(agent, true)
    }

    fn cli_version(&self, agent: &str) -> Later<Result<Option<String>, AnyError>> {
        let cli = self.outside.cli(agent, false);
        Box::pin(async move { Ok(cli.await?.and_then(|cli| filled(cli.version.clone()))) })
    }

    fn uses_remote_target(
        &self,
        agent: &str,
        known_cli_path: Option<&str>,
    ) -> Later<Result<bool, AnyError>> {
        let supports_wsl = self
            .outside
            .agents
            .get(agent)
            .is_some_and(|agent| agent.supports_wsl_cli);
        let machine = self.outside.machine.clone();
        if let Some(known) = known_cli_path {
            return machine.is_elsewhere(Some(known), supports_wsl);
        }
        let cli_path = self.outside.cli_path(agent, false);
        Box::pin(async move {
            let cli_path = cli_path.await?;
            machine
                .is_elsewhere(cli_path.as_deref(), supports_wsl)
                .await
        })
    }

    /// The order changed, so the sessions on the account go to the first one now, not after the next usage read.
    fn on_refused(&self, _account_id: &str) -> Result<(), AnyError> {
        Ok(self.main.ask(Ok(()), |app| app.follower.evaluate())?)
    }

    fn on_changed(&self) -> Result<(), AnyError> {
        self.main.ask(Ok(()), |app| {
            app.notify_changed().map_err(|error| sendable(&error))
        })
    }

    fn read_listed_agents(&self) -> Option<Vec<ListedAgent>> {
        let AccountOutside {
            platform,
            config_dir,
            homes,
            ..
        } = &self.outside;
        read_listed_agents_file(homes.disk(), &listed_agents_path(*platform, config_dir))
    }

    fn save_listed_agents(&self, agents: &[ListedAgent]) -> bool {
        let AccountOutside {
            platform,
            config_dir,
            writer,
            ..
        } = &self.outside;
        write_listed_agents_file(
            &**writer,
            &listed_agents_path(*platform, config_dir),
            agents,
        )
    }

    fn environment(&self) -> Environment {
        (self.outside.environment)()
    }

    fn default_home_origin(&self, agent: &str, home_variables: &[String]) -> DefaultHomeOrigin {
        let environment = (self.outside.environment)();
        let inherited = &self.outside.inherited;
        let inherited = inherited.lock().unwrap_or_else(PoisonError::into_inner);
        inherited.origin(agent, home_variables, &environment, self.outside.platform)
    }

    fn scheduling_gap(&self) -> &dyn GapSource {
        &*self.outside.scheduling_gap
    }

    fn read_before_ranking(&self, accounts: Vec<AgentAccount>) -> Later<Result<(), AnyError>> {
        self.later(Ok(()), move |app| async move {
            if !app.is_stopped.get() {
                let read = app
                    .usage
                    .read_before_ranking(&accounts, READ_BEFORE_RANKING_TIMEOUT);
                read.await;
            }
            Ok(())
        })
    }

    /// The home has another login now, so the sessions there run as the row that names it. Their records keep the
    /// home they started in, where a resume finds them.
    fn repoint_sessions(
        &self,
        home_account_id: &str,
        to_account_id: &str,
    ) -> Result<usize, AnyError> {
        let (home, to) = (home_account_id.to_owned(), to_account_id.to_owned());
        let moved = self
            .main
            .ask(0, move |app| app.parts.sessions.repoint_account(&home, &to));
        if moved > 0 {
            tracing::info!("[ACCOUNTS] {moved} session(s) follow the login their home now holds");
        }
        Ok(moved)
    }

    fn app_unfocused_since(&self, since_ms: Number) -> bool {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a time in milliseconds fits"
        )]
        let since_ms = since_ms.get() as i64;
        self.outside.machine.unfocused_since(since_ms)
    }

    fn now_ms(&self) -> Number {
        self.outside.now_ms()
    }
}

impl AccountUsageHost for Host {
    fn list_accounts(&self) -> Result<Vec<AgentAccount>, AnyError> {
        Ok(self.outside.rows(|rows| rows.list())?)
    }

    fn refresh_usage(&self, account_id: &str) -> Later<Result<(), AnyError>> {
        let account_id = account_id.to_owned();
        self.later(Ok(()), move |app| async move {
            app.service.refresh_usage(&account_id).await?;
            Ok(())
        })
    }

    fn refresh_identity(&self, account_id: &str) -> Later<Result<(), AnyError>> {
        let account_id = account_id.to_owned();
        self.later(Ok(()), move |app| async move {
            app.service.refresh_identity(&account_id).await?;
            Ok(())
        })
    }

    fn check_home_identity(&self, account_id: &str) -> Later<Result<(), AnyError>> {
        let account_id = account_id.to_owned();
        self.later(Ok(()), move |app| async move {
            Ok(app.service.check_home_identity(&account_id).await?)
        })
    }

    fn check_plan(&self, account_id: &str) -> Later<Result<(), AnyError>> {
        let account_id = account_id.to_owned();
        self.later(Ok(()), move |app| async move {
            app.service.check_plan(&account_id).await?;
            Ok(())
        })
    }

    /// No database is read before this.
    fn on_startup(&self) {
        self.main
            .tell(|app| only_logged("login watch", app.sync_login_watch()));
    }

    /// A pass runs a CLI for each account, so it waits for the start of the app to be over.
    fn startup_gate(&self) -> Later<()> {
        (self.outside.boot_settled)()
    }

    fn on_read_settled(&self) -> Result<(), AnyError> {
        Ok(self.main.ask(Ok(()), |app| app.follower.evaluate())?)
    }

    fn now_ms(&self) -> Number {
        self.outside.now_ms()
    }
}

impl AccountContinuationHost for Host {
    fn read_config(&self) -> AgentAccountsConfig {
        self.outside.settings.accounts()
    }

    fn find_task_session(&self, session_id: &str) -> Option<LimitedSession> {
        let session_id = session_id.to_owned();
        self.main.ask(None, move |app| {
            let sessions = &app.parts.sessions;
            let session = app.session(&session_id)?;
            let agent = filled(sessions.agent_name(&session_id))?;
            if session.transient == Some(true) || session.status != SessionStatus::Running {
                return None;
            }
            Some(LimitedSession {
                session_id,
                task_id: session.task_id,
                project_id: session.project_id,
                agent,
                account_id: filled(session.account_id)?,
                resuming: session.resuming,
            })
        })
    }

    fn can_continue(&self, agent: &str) -> bool {
        self.can_move(agent)
    }

    fn is_usage_limit_failure(&self, agent: &str, detail: &str) -> bool {
        let support = self.outside.support(agent);
        let is_limit = support.and_then(|support| base_of(&support).is_usage_limit_failure.clone());
        is_limit.is_some_and(|is_limit| is_limit(detail))
    }

    fn is_plan_refusal(&self, agent: &str, detail: &str) -> bool {
        self.outside.is_plan_refusal(agent, detail)
    }

    fn mark_refused(&self, session: &LimitedSession, detail: &str) -> Result<(), AnyError> {
        let (account_id, detail) = (session.account_id.clone(), detail.to_owned());
        let mark =
            move |app: &Rc<AccountMessages>| app.service.note_plan_refused(&account_id, &detail);
        Ok(self.main.ask(Ok(()), mark)?)
    }

    fn notify_refused_waiting(&self, session: &LimitedSession) {
        let waiting = AgentAccountsAllFull::NoSubscription {
            agent: session.agent.clone(),
            resets_at: (),
            project_id: session.project_id.clone(),
            task_id: session.task_id.clone(),
        };
        self.push(ipc::ACCOUNTS_ALL_FULL, json!(waiting));
    }

    fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError> {
        self.in_order(agent)
    }

    fn account_by_id(&self, account_id: &str) -> Result<Option<AgentAccount>, AnyError> {
        Ok(self.outside.account(account_id)?)
    }

    fn read_usage_now(
        &self,
        account_id: &str,
        freshness: UsageFreshness,
    ) -> Later<Result<(), AnyError>> {
        let account_id = account_id.to_owned();
        self.later(Ok(()), move |app| async move {
            match freshness {
                UsageFreshness::Now => app.usage.refresh_account(&account_id, true).await,
                UsageFreshness::Shared => app.usage.read_shared(&account_id).await,
            }
            Ok(())
        })
    }

    fn opening_prompt(&self, session: &LimitedSession) -> Option<String> {
        let (project_id, session_id) = (session.project_id.clone(), session.session_id.clone());
        self.main.ask(None, move |app| {
            let read = || -> Result<Option<String>, Failure> {
                let repos = app.parts.repos.of(Some(&project_id))?;
                let record = repos.sessions().find_by_any_id(&session_id)?;
                Ok(record.and_then(|record| record.prompt))
            };
            read().unwrap_or_else(|error| {
                // The session still moves, and starts idle. Its conversation is whole either way.
                app.outside.report("opening_prompt", &*error);
                None
            })
        })
    }

    fn continue_on(
        &self,
        session: LimitedSession,
        account_id: String,
        prompt: Option<String>,
    ) -> Later<Result<bool, AnyError>> {
        self.later(Ok(false), move |app| async move {
            let LimitedSession {
                session_id,
                task_id,
                project_id,
                account_id: from,
                ..
            } = session;
            let session = SessionToRestart {
                session_id,
                task_id,
                project_id,
            };
            let restart = async {
                let restart = app.restart_task_on(&session, &account_id, prompt.as_deref());
                let has_moved = restart.await?;
                log_restart(
                    "continuation of a task",
                    &session.session_id,
                    Some(&from),
                    &account_id,
                    has_moved,
                );
                Ok(has_moved)
            };
            let restarted = app.in_project_log(&session.project_id, restart).await;
            restarted.map_err(|error| sendable(&error))
        })
    }

    fn notify_switched(
        &self,
        session: &LimitedSession,
        account: &AgentAccount,
        reason: AgentAccountContinuationReason,
    ) {
        let switched = AgentAccountSwitched {
            project_id: session.project_id.clone(),
            task_id: session.task_id.clone(),
            agent: session.agent.clone(),
            account_name: account_display_name(account).map(str::to_owned),
            reason,
        };
        self.push(ipc::ACCOUNTS_SWITCHED, json!(switched));
    }

    fn notify_all_full(&self, agent: &str, first_free: Option<(&AgentAccount, Number)>) {
        let all_full = AgentAccountsAllFull::Limit {
            agent: agent.to_owned(),
            resets_at: first_free.map(|(_, resets_at)| resets_at),
        };
        self.push(ipc::ACCOUNTS_ALL_FULL, json!(all_full));
    }

    /// The session cannot answer its recap until an account is free. Without this a column's message would go to it
    /// once the wait for the recap runs out.
    fn on_waiting(&self, session: &LimitedSession) {
        let session_id = session.session_id.clone();
        self.main
            .tell(move |app| app.parts.recaps.pause_wait(&session_id));
    }

    fn log_not_moved(&self, session: &LimitedSession, outcome: NotMoved, reason: &str) {
        let project_id = session.project_id.clone();
        let (session_id, account_id) =
            (js::first_units(&session.session_id, 8), &session.account_id);
        let line =
            format!("[ACCOUNTS] session {session_id} on account {account_id} {outcome}: {reason}");
        self.main
            .tell(move |app| app.log_for_project(&project_id, &line));
    }

    fn now_seconds(&self) -> Number {
        self.outside.now_seconds()
    }
}

impl SessionAccountMoverHost for Host {
    fn list_running(&self, agent: &str) -> Vec<RunningSession> {
        let agent = agent.to_owned();
        self.main.ask(Vec::new(), move |app| {
            let sessions = app.parts.sessions.list();
            let running = sessions
                .iter()
                .filter_map(|session| app.running_session_of(session));
            running.filter(|running| running.agent == agent).collect()
        })
    }

    fn find_running(&self, session_id: &str) -> Option<RunningSession> {
        let session_id = session_id.to_owned();
        self.main.ask(None, move |app| {
            app.running_session_of(&app.parts.sessions.get(&session_id)?)
        })
    }

    fn accounts_of(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError> {
        Ok(self.outside.rows(|rows| rows.list_for_agent(agent))?)
    }

    fn is_handled_elsewhere(&self, session_id: &str) -> bool {
        let session_id = session_id.to_owned();
        self.main
            .ask(false, move |app| app.continuation.is_handling(&session_id))
    }

    fn safe_point(&self, session_id: &str) -> Later<Result<Option<SafePoint>, AnyError>> {
        let session_id = session_id.to_owned();
        self.later(Ok(None), move |app| async move {
            Ok(app.safe_point(&session_id).await)
        })
    }

    fn has_draft(&self, session_id: &str) -> Later<Result<bool, AnyError>> {
        let session_id = session_id.to_owned();
        self.later(Ok(false), move |app| async move {
            let draft = app.parts.sessions.read_pending_draft(&session_id).await;
            Ok(draft.is_some_and(|draft| !js::trim(&draft).is_empty()))
        })
    }

    fn restart_on(
        &self,
        session: RunningSession,
        account_id: String,
        point: SafePoint,
    ) -> Later<Result<RestartOutcome, AnyError>> {
        self.later(Ok(RestartOutcome::Failed), move |app| async move {
            let restart = app.restart_on(&session, &account_id, point);
            let restarted = app.in_project_log(&session.project_id, restart).await;
            restarted.map_err(|error| sendable(&error))
        })
    }

    fn report_failure(&self, error: AnyError) {
        self.report("session_move", &error);
    }
}

impl AutomaticOrderFollowerHost for Host {
    fn read_config(&self) -> AgentAccountsConfig {
        self.outside.settings.accounts()
    }

    fn agents(&self) -> Result<Vec<String>, AnyError> {
        let accounts = self.outside.rows(|rows| rows.list())?;
        Ok(multi_account_agents(&accounts).into_iter().collect())
    }

    fn follows_order_mode(&self, agent: &str) -> bool {
        let agent = agent.to_owned();
        self.main
            .ask(false, move |app| app.service.follows_order_mode(&agent))
    }

    fn sessions_can_move(&self, agent: &str) -> bool {
        self.can_move(agent)
    }

    fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError> {
        self.in_order(agent)
    }

    fn request(
        &self,
        agent: &str,
        account_id: &str,
    ) -> Result<Later<Result<MoveRequestOutcome, AnyError>>, AnyError> {
        let (agent, account_id) = (agent.to_owned(), account_id.to_owned());
        let gone = MoveRequestOutcome::default();
        let asked = self.main.ask(
            Ok(Box::pin(std::future::ready(Ok(gone))) as Later<_>),
            move |app| app.mover.request(&agent, &account_id, MoveOrigin::Follow),
        )?;
        Ok(Box::pin(async move { Ok(asked.await?) }))
    }

    fn cancel_following(&self, agent: &str) {
        let agent = agent.to_owned();
        self.main
            .tell(move |app| app.mover.cancel_following(&agent));
    }

    fn notify_following(&self, agent: &str, account: &AgentAccount) {
        let following = AgentAccountsFollowing {
            agent: agent.to_owned(),
            account_name: account_display_name(account).map(str::to_owned),
        };
        self.push(ipc::ACCOUNTS_FOLLOWING, json!(following));
    }

    fn report_failure(&self, error: AnyError) {
        self.report("follow_order", &error);
    }

    fn now_seconds(&self) -> Number {
        self.outside.now_seconds()
    }
}

/// Takes a listener away when it is dropped.
struct ListeningForTurns {
    number: u64,
    main: MainThread<AccountMessages>,
}

impl Drop for ListeningForTurns {
    fn drop(&mut self) {
        let number = self.number;
        self.main.tell(move |app| {
            let removed = app.turn_listeners.borrow_mut().shift_remove(&number);
            drop(removed);
        });
    }
}

impl TaskAccountSwitchHost for Host {
    fn live_session(&self, task_id: &str) -> Option<SwitchableSession> {
        let task_id = task_id.to_owned();
        self.main.ask(None, move |app| {
            let live = app.live_session_of(&task_id)?;
            Some(SwitchableSession {
                id: live.id,
                project_id: live.project_id,
                account_id: live.account_id,
            })
        })
    }

    fn agent_of(&self, session_id: &str) -> Option<String> {
        let session_id = session_id.to_owned();
        self.main
            .ask(None, move |app| app.parts.sessions.agent_name(&session_id))
    }

    fn sessions_can_move(&self, agent: &str) -> Option<bool> {
        self.outside.sessions_can_move(agent)
    }

    fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError> {
        self.in_order(agent)
    }

    fn account_by_id(&self, account_id: &str) -> Result<Option<AgentAccount>, AnyError> {
        Ok(self.outside.account(account_id)?)
    }

    fn on_turn_ended(&self, listener: Box<dyn Fn(&str) + Send + Sync>) -> Listening {
        let number = self.main.ask(0, move |app| {
            let number = app.last_turn_listener.get() + 1;
            app.last_turn_listener.set(number);
            app.turn_listeners
                .borrow_mut()
                .insert(number, listener.into());
            number
        });
        Box::new(ListeningForTurns {
            number,
            main: self.main.clone(),
        })
    }

    fn restart_on(
        &self,
        session: SessionToRestart,
        account_id: String,
        prompt: String,
    ) -> Later<Result<bool, AnyError>> {
        self.later(Ok(false), move |app| async move {
            let restarted = app
                .restart_task_on(&session, &account_id, Some(prompt.as_str()))
                .await;
            restarted.map_err(|error| sendable(&error))
        })
    }

    fn report_failure(&self, error: AnyError) {
        self.report("switch_tool", &error);
    }

    fn turn_end_bound(&self) -> Duration {
        SWITCH_TOOL_TURN_END_BOUND
    }

    fn now_seconds(&self) -> Number {
        self.outside.now_seconds()
    }
}

impl AccountLoginListener for Host {
    /// Goes to the window alone. The log of messages would keep it, and it shows the address of the sign-in.
    fn on_output(&self, login_id: &str, data: &str) {
        let values = [json!(login_id), json!(data)];
        self.main.tell_in_turn(move |app| {
            let window = &app.parts.window;
            if !window.is_destroyed() {
                let channel = ipc::ACCOUNTS_LOGIN_OUTPUT;
                only_logged(channel, window.send(channel, &values));
            }
        });
    }

    /// An answer can come before or after the output around it. So the window hears in the output itself, as an empty
    /// text, what the backlog has.
    fn on_backlog_read(&self, login_id: &str) {
        self.on_output(login_id, "");
    }

    fn on_ended(&self, login_id: &str, account_id: &str, cancelled: bool) {
        let (login_id, account_id) = (login_id.to_owned(), account_id.to_owned());
        self.main
            .tell(move |app| app.sign_in_ended(login_id, &account_id, cancelled));
    }
}
