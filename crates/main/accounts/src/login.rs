//! Runs an agent's own sign-in in a terminal, for an account.

pub mod identity;
pub mod login_watch;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::FutureExt;
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_print::{cli_runs_through_shell, quote_for_cmd_shell};
use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over};
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPty, OffMainPtyOptions, OffMainPtySpawner, PtyArguments, PtyError, PtyEvent, PtyHandle,
};
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::quote_cmd_executable;
use kangentic_shared_types::Number;
use tokio::runtime::Handle;
use uuid::Uuid;

use crate::service::background::{Timer, begin};

const LOGIN_COLS: u16 = 100;
const LOGIN_ROWS: u16 = 28;
/// A sign-in nobody finishes is cancelled after this.
pub const LOGIN_TIMEOUT: Duration = Duration::from_mins(15);
/// In UTF-16 units, as the original counts.
const BACKLOG_LIMIT: usize = 64 * 1024;

/// What signs in to an account, pointed at the account's home.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountLoginCommand {
    pub cli_path: String,
    pub args: Vec<String>,
    pub env: Environment,
    /// Where the terminal starts, when that is not the user's home folder.
    pub cwd: Option<String>,
}

/// Told what a sign-in does.
///
/// The first two are called in the order of the output, and with a lock held. So they only pass on what they are told.
pub trait AccountLoginListener: Send + Sync + 'static {
    /// Never an empty text.
    fn on_output(&self, login_id: &str, data: &str);
    /// The backlog was read here: it has all output before this, and none after it.
    fn on_backlog_read(&self, login_id: &str);
    fn on_ended(&self, login_id: &str, account_id: &str, cancelled: bool);
}

/// The computer the sign-in runs on.
#[derive(Clone)]
pub struct LoginMachine {
    pub platform: Platform,
    pub home_folder: String,
    pub environment: ReadEnvironment,
    /// `spawnOffMainPty`
    pub open_terminal: OffMainPtySpawner,
}

impl fmt::Debug for LoginMachine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LoginMachine")
            .field("platform", &self.platform)
            .finish_non_exhaustive()
    }
}

struct RunningLogin {
    account_id: String,
    terminal: Arc<dyn PtyHandle>,
    /// The end of what it printed, for a screen that opens late.
    backlog: String,
    cancelled: bool,
    _timeout: Timer,
}

#[derive(Default)]
struct State {
    /// The sign-ins that did not end.
    logins: IndexMap<String, RunningLogin>,
    starting: HashMap<String, SharedAnswer<Result<String, PtyError>>>,
}

impl State {
    fn login_id_for(&self, account_id: &str) -> Option<&str> {
        let mut logins = self.logins.iter();
        let (login_id, _) = logins.find(|(_, login)| login.account_id == account_id)?;
        Some(login_id)
    }
}

struct Inner {
    listener: Arc<dyn AccountLoginListener>,
    machine: LoginMachine,
    runtime: Handle,
    state: Mutex<State>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn open(&self, command: &AccountLoginCommand) -> Result<OffMainPty, PtyError> {
        let machine = &self.machine;
        let own = command
            .env
            .iter()
            .map(|(name, value)| (name.as_str(), Some(value.as_str())));
        let options = OffMainPtyOptions {
            name: "xterm-256color".to_owned(),
            cols: LOGIN_COLS,
            rows: LOGIN_ROWS,
            cwd: command.cwd.as_ref().unwrap_or(&machine.home_folder).clone(),
            env: child_process_env_over(
                &(machine.environment)(),
                own.chain([("TERM", Some("xterm-256color"))]),
            ),
        };
        let opening = if cli_runs_through_shell(&command.cli_path, machine.platform) {
            let args: Vec<String> = command
                .args
                .iter()
                .map(|arg| quote_for_cmd_shell(arg))
                .collect();
            let line = format!(
                r#"/d /s /c "{} {}""#,
                quote_cmd_executable(&command.cli_path),
                args.join(" ")
            );
            (machine.open_terminal)("cmd.exe", &PtyArguments::Line(line), &options)
        } else {
            (machine.open_terminal)(
                &command.cli_path,
                &PtyArguments::List(command.args.clone()),
                &options,
            )
        };
        opening.await
    }

    async fn spawn_login(
        self: &Arc<Self>,
        account_id: String,
        command: &AccountLoginCommand,
    ) -> Result<String, PtyError> {
        let opened = self.open(command).await;
        // One lock takes the start away and puts the sign-in there, so that nobody finds neither.
        let mut state = self.state();
        state.starting.remove(&account_id);
        let OffMainPty { handle, mut events } = opened?;
        let login_id = Uuid::new_v4().to_string();
        let timeout = {
            let (inner, login_id) = (Arc::downgrade(self), login_id.clone());
            Timer::start(&self.runtime, async move {
                tokio::time::sleep(LOGIN_TIMEOUT).await;
                if let Some(inner) = inner.upgrade() {
                    inner.cancel(&login_id);
                }
            })
        };
        let login = RunningLogin {
            account_id,
            terminal: handle,
            backlog: String::new(),
            cancelled: false,
            _timeout: timeout,
        };
        state.logins.insert(login_id.clone(), login);
        drop(state);

        let (inner, id) = (Arc::clone(self), login_id.clone());
        self.runtime.spawn(async move {
            // What it still prints after a cancel is passed on as well.
            while let Some(event) = events.recv().await {
                match event {
                    PtyEvent::Data(data) => inner.printed(&id, &data),
                    PtyEvent::Exit { .. } => inner.finish(&id),
                }
            }
        });
        Ok(login_id)
    }

    fn printed(&self, login_id: &str, data: &str) {
        if data.is_empty() {
            return;
        }
        let mut state = self.state();
        if let Some(login) = state.logins.get_mut(login_id) {
            login.backlog.push_str(data);
            let cut = login.backlog.len() - js::last_units(&login.backlog, BACKLOG_LIMIT).len();
            login.backlog.drain(..cut);
        }
        self.listener.on_output(login_id, data);
    }

    fn cancel(&self, login_id: &str) {
        let terminal = {
            let mut state = self.state();
            state.logins.get_mut(login_id).map(|login| {
                login.cancelled = true;
                Arc::clone(&login.terminal)
            })
        };
        if let Some(terminal) = terminal {
            terminal.kill();
            self.finish(login_id);
        }
    }

    fn finish(&self, login_id: &str) {
        let ended = self.state().logins.shift_remove(login_id);
        if let Some(login) = ended {
            self.listener
                .on_ended(login_id, &login.account_id, login.cancelled);
        }
    }

    fn dispose(&self) {
        let login_ids: Vec<String> = self.state().logins.keys().cloned().collect();
        for login_id in login_ids {
            self.cancel(&login_id);
        }
    }
}

/// `AccountLoginRunner`. The app has one. Dropping it cancels every sign-in.
pub struct AccountLoginRunner(Arc<Inner>);

impl fmt::Debug for AccountLoginRunner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountLoginRunner")
            .finish_non_exhaustive()
    }
}

impl AccountLoginRunner {
    #[must_use]
    pub fn new(
        listener: Arc<dyn AccountLoginListener>,
        machine: LoginMachine,
        runtime: Handle,
    ) -> Self {
        Self(Arc::new(Inner {
            listener,
            machine,
            runtime,
            state: Mutex::default(),
        }))
    }

    /// The sign-in of the account that runs.
    #[must_use]
    pub fn login_id_for(&self, account_id: &str) -> Option<String> {
        self.0.state().login_id_for(account_id).map(str::to_owned)
    }

    /// Starts a sign-in, or gives the one of the account that runs or starts already. It starts whether or not the
    /// answer is waited for.
    pub fn start(
        &self,
        account_id: &str,
        command: AccountLoginCommand,
    ) -> SharedAnswer<Result<String, PtyError>> {
        let mut state = self.0.state();
        if let Some(login_id) = state.login_id_for(account_id) {
            return std::future::ready(Ok(login_id.to_owned())).boxed().shared();
        }
        if let Some(starting) = state.starting.get(account_id) {
            return starting.clone();
        }
        let (inner, id) = (Arc::clone(&self.0), account_id.to_owned());
        // It cannot end before the start is stored below, because it takes the same lock then.
        let started = begin(&self.0.runtime, async move {
            inner.spawn_login(id, &command).await
        })
        .shared();
        state
            .starting
            .insert(account_id.to_owned(), started.clone());
        started
    }

    /// The end of what the sign-in printed.
    #[must_use]
    pub fn backlog(&self, login_id: &str) -> String {
        let state = self.0.state();
        self.0.listener.on_backlog_read(login_id);
        state
            .logins
            .get(login_id)
            .map_or_else(String::new, |login| login.backlog.clone())
    }

    fn terminal(&self, login_id: &str) -> Option<Arc<dyn PtyHandle>> {
        let state = self.0.state();
        state
            .logins
            .get(login_id)
            .map(|login| Arc::clone(&login.terminal))
    }

    /// Types into the sign-in.
    pub fn write(&self, login_id: &str, data: &str) {
        if let Some(terminal) = self.terminal(login_id) {
            terminal.write(data);
        }
    }

    /// Gives the terminal another size. One that no screen has changes nothing.
    pub fn resize(&self, login_id: &str, cols: Number, rows: Number) {
        if let Some(terminal) = self.terminal(login_id)
            && let Some(cols) = whole_between(cols, 20, 500)
            && let Some(rows) = whole_between(rows, 5, 200)
        {
            terminal.resize(cols, rows);
        }
    }

    pub fn cancel(&self, login_id: &str) {
        self.0.cancel(login_id);
    }

    pub fn dispose(&self) {
        self.0.dispose();
    }
}

fn whole_between(value: Number, least: u16, most: u16) -> Option<u16> {
    let whole = u16::try_from(value.as_i64()?).ok()?;
    (least..=most).contains(&whole).then_some(whole)
}

impl Drop for AccountLoginRunner {
    fn drop(&mut self) {
        self.dispose();
    }
}
