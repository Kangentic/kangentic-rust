//! Reads the usage and the sign-in of every account, one at a time: at the start, on a schedule, and when asked.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::join_all;
use jiff::tz::TimeZone;
use kangentic_agent_common::SharedAnswer;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_config::outside::Later;
use kangentic_shared_domain::agent::is_hidden_account;
use kangentic_shared_domain::js::parse_date;
use kangentic_shared_types::{AgentAccount, AgentAccountKind, AgentAccountStatus, Number};
use tokio::runtime::Handle;
use tokio::time::{Instant, MissedTickBehavior};

use crate::error::AccountError;
use crate::login::identity::filled;
use crate::moves::order::{has_full_window, multi_account_agents};
use crate::report::{AccountReports, caught_of};
use crate::service::background::{SerialQueue, Timer, begin};

/// How often every account is read.
pub const USAGE_REFRESH_INTERVAL: Duration = Duration::from_mins(15);
/// A reading younger than this is not read again, unless it is asked for. For a full account only a read of our own
/// counts, because the reports of its sessions keep the time of its row young and never lower it.
pub const USAGE_FRESH: Duration = Duration::from_mins(1);
/// A reading older than this does not say who comes first.
pub const USAGE_STALE_FOR_RANKING: Duration = Duration::from_mins(20);
/// How long a start waits for those reads.
pub const READ_BEFORE_RANKING_TIMEOUT: Duration = Duration::from_secs(10);
const READ_BEFORE_RANKING_RETRY: Duration = Duration::from_mins(1);
const AFTER_RESET: Duration = Duration::from_secs(30);
/// How long after the app's start the first pass runs.
pub const STARTUP_DELAY: Duration = Duration::from_secs(20);

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Whether the reading is young enough, and none of its windows started again since.
fn reading_is_current(account: &AgentAccount, now_ms: Number, max_age: Duration) -> bool {
    let read_at = filled(account.last_usage_at.as_deref())
        .and_then(|time| parse_date(time, &TimeZone::system()));
    let now_ms = now_ms.get();
    #[expect(
        clippy::cast_precision_loss,
        reason = "a JavaScript date is a whole number a double holds"
    )]
    let is_young = read_at.is_some_and(|read_at| now_ms - read_at as f64 <= ms(max_age));
    is_young
        && !account
            .last_usage
            .iter()
            .flatten()
            .any(|window| window.resets_at > 0.0 && window.resets_at.get() * 1000.0 <= now_ms)
}

/// Whether the account has to be read before its usage says who comes first.
#[must_use]
pub fn needs_read_before_ranking(account: &AgentAccount, now_ms: Number) -> bool {
    account.kind != AgentAccountKind::KeyFile
        && account.status == AgentAccountStatus::Ok
        && !reading_is_current(account, now_ms, USAGE_STALE_FOR_RANKING)
}

/// What one read of an account is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Read {
    /// Who is signed in, as the CLI says.
    Identity,
    /// Who is signed in, as the home's own files say. The CLI runs only when they changed.
    Home,
    /// Whether the provider takes a refused account again.
    Plan,
}

/// What reads one account, and what happens around it.
pub trait AccountUsageHost: Send + Sync + 'static {
    /// # Errors
    /// When the accounts cannot be read.
    fn list_accounts(&self) -> Result<Vec<AgentAccount>, AnyError>;
    fn refresh_usage(&self, account_id: &str) -> Later<Result<(), AnyError>>;
    fn refresh_identity(&self, account_id: &str) -> Later<Result<(), AnyError>>;
    fn check_home_identity(&self, account_id: &str) -> Later<Result<(), AnyError>>;
    fn check_plan(&self, account_id: &str) -> Later<Result<(), AnyError>>;
    /// Called once, before the first read.
    fn on_startup(&self);
    /// What the first pass waits for, after [`STARTUP_DELAY`].
    fn startup_gate(&self) -> Later<()>;
    /// Called after each usage read and each pass.
    ///
    /// # Errors
    /// When what depends on the usage cannot be worked out again. That is reported here.
    fn on_read_settled(&self) -> Result<(), AnyError>;
    fn now_ms(&self) -> Number;
}

/// Which pass this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageRefreshScope {
    Startup,
    Scheduled,
    /// The user asked. The sign-ins are left to the caller.
    Requested,
}

#[derive(Default)]
struct State {
    /// The accounts whose usage read has not begun.
    queued: HashSet<String>,
    /// The accounts whose other read has not begun. A sign-in read and a look at the home count as one.
    identity_queued: HashSet<String>,
    plan_queued: HashSet<String>,
    /// The accounts to read whatever the age of their reading.
    forced: HashSet<String>,
    /// The last usage read asked for of each account, under a number of its own, until it ends.
    pending_reads: HashMap<String, (u64, SharedAnswer<()>)>,
    /// When the last usage read of an account ended, whether or not it brought anything.
    read_settled_at: HashMap<String, Number>,
    /// When an account was last read because of its rank.
    ranking_read_at: HashMap<String, Number>,
    interval: Option<Timer>,
    startup: Option<Timer>,
    reset: Option<Timer>,
    last_serial: u64,
    disposed: bool,
    startup_announced: bool,
}

struct Inner {
    host: Arc<dyn AccountUsageHost>,
    reports: Option<Arc<AccountReports>>,
    runtime: Handle,
    queue: SerialQueue,
    state: Mutex<State>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn report(&self, what: &str, stage: &str, error: &(dyn Error + 'static)) {
        let caught = caught_of(error);
        let name = caught.error().name.as_deref().unwrap_or("unknown");
        tracing::warn!("[ACCOUNTS] {what}: {name}");
        if let Some(reports) = &self.reports {
            let details = ChokepointDetails {
                tags: [("stage".to_owned(), stage.to_owned())].into(),
                ..ChokepointDetails::default()
            };
            reports.failures.report(&caught, details);
        }
    }

    fn announce_startup(&self) {
        let is_first = !std::mem::replace(&mut self.state().startup_announced, true);
        if is_first {
            self.host.on_startup();
        }
    }

    fn announce_read_settled(&self) {
        if self.state().disposed {
            return;
        }
        if let Err(error) = self.host.on_read_settled() {
            self.report(
                "Could not re-place running sessions after a usage read",
                "follow_order",
                &*error,
            );
        }
    }

    /// The accounts that wait for this kind of read.
    fn waiting_for(state: &mut State, read: Read) -> &mut HashSet<String> {
        match read {
            Read::Identity | Read::Home => &mut state.identity_queued,
            Read::Plan => &mut state.plan_queued,
        }
    }

    /// Queues a read, unless the account waits for one of the kind already. Answers once all that is queued ran.
    fn read(self: &Arc<Self>, account_id: &str, read: Read) -> SharedAnswer<()> {
        let mut state = self.state();
        if state.disposed || !Self::waiting_for(&mut state, read).insert(account_id.to_owned()) {
            return self.queue.idle();
        }
        let (inner, account_id) = (Arc::clone(self), account_id.to_owned());
        drop(self.queue.run(async move {
            let is_disposed = {
                let mut state = inner.state();
                Self::waiting_for(&mut state, read).remove(&account_id);
                state.disposed
            };
            if !is_disposed {
                inner.read_now(&account_id, read).await;
            }
        }));
        self.queue.idle()
    }

    async fn read_now(&self, account_id: &str, read: Read) {
        let done = match read {
            Read::Identity => self.host.refresh_identity(account_id),
            Read::Home => self.host.check_home_identity(account_id),
            Read::Plan => self.host.check_plan(account_id),
        };
        let Err(error) = done.await else {
            return;
        };
        if read != Read::Plan {
            self.report("A sign-in read failed", "sign_in_read", &*error);
        } else if caught_of(&*error).error().name.as_deref() == Some("PlanCheckError") {
            tracing::warn!("[ACCOUNTS] A check turn gave no answer; the account stays marked");
        } else {
            self.report("A check turn failed", "plan_check", &*error);
        }
    }

    fn refresh_account(self: &Arc<Self>, account_id: &str, force: bool) -> SharedAnswer<()> {
        let mut state = self.state();
        if state.disposed {
            return self.queue.idle();
        }
        if force {
            state.forced.insert(account_id.to_owned());
        }
        if state.queued.contains(account_id)
            && let Some((_, read)) = state.pending_reads.get(account_id)
        {
            return read.clone();
        }
        state.queued.insert(account_id.to_owned());
        state.last_serial += 1;
        let serial = state.last_serial;
        let (inner, id) = (Arc::clone(self), account_id.to_owned());
        // It cannot begin before the read is stored below, because it takes the same lock first.
        let read = self
            .queue
            .run(async move { inner.read_usage(&id, serial).await })
            .shared();
        state
            .pending_reads
            .insert(account_id.to_owned(), (serial, read.clone()));
        read
    }

    async fn read_usage(&self, account_id: &str, serial: u64) {
        let (is_forced, is_disposed) = {
            let mut state = self.state();
            state.queued.remove(account_id);
            (state.forced.remove(account_id), state.disposed)
        };
        if !is_disposed && let Err(error) = self.read_usage_if_old(account_id, is_forced).await {
            self.report("A usage read failed", "usage_read", &error);
        }
        {
            let mut state = self.state();
            let is_last = state
                .pending_reads
                .get(account_id)
                .is_some_and(|(last, _)| *last == serial);
            if is_last {
                state.pending_reads.remove(account_id);
            }
        }
        self.announce_read_settled();
    }

    async fn read_usage_if_old(
        &self,
        account_id: &str,
        is_forced: bool,
    ) -> Result<(), AccountError> {
        let accounts = self.host.list_accounts()?;
        let Some(account) = accounts.iter().find(|account| account.id == account_id) else {
            return Ok(());
        };
        let now_ms = self.host.now_ms();
        let is_fresh = reading_is_current(account, now_ms, USAGE_FRESH)
            && (!has_full_window(account, Number::new(now_ms.get() / 1000.0))
                || self.read_just_settled(account_id));
        if !is_forced && is_fresh {
            return Ok(());
        }
        let read = self.host.refresh_usage(account_id).await;
        let settled_at = self.host.now_ms();
        self.state()
            .read_settled_at
            .insert(account_id.to_owned(), settled_at);
        Ok(read?)
    }

    /// Whether a usage read of the account ended within [`USAGE_FRESH`], also one that failed.
    fn read_just_settled(&self, account_id: &str) -> bool {
        let settled_at = self.state().read_settled_at.get(account_id).copied();
        settled_at
            .is_some_and(|settled_at| self.host.now_ms().get() - settled_at.get() < ms(USAGE_FRESH))
    }

    fn read_shared(self: &Arc<Self>, account_id: &str) -> SharedAnswer<()> {
        {
            let mut state = self.state();
            if let Some((_, read)) = state.pending_reads.get(account_id) {
                let read = read.clone();
                // One that is not forced and has not begun could still find the reading young and leave it.
                if state.queued.contains(account_id) {
                    state.forced.insert(account_id.to_owned());
                }
                return read;
            }
        }
        if self.read_just_settled(account_id) {
            let done: Later<()> = Box::pin(std::future::ready(()));
            return done.shared();
        }
        self.refresh_account(account_id, true)
    }

    /// Queues the reads of one pass.
    fn queue_pass(self: &Arc<Self>, scope: UsageRefreshScope) -> Result<(), AccountError> {
        let is_requested = scope == UsageRefreshScope::Requested;
        let accounts = self.host.list_accounts()?;
        let multi_account = multi_account_agents(&accounts);
        for account in &accounts {
            let has_key_file = account.kind == AgentAccountKind::KeyFile;
            if is_hidden_account(account) {
                if !is_requested {
                    drop(self.read(&account.id, Read::Home));
                }
                continue;
            }
            if filled(account.refused_at.as_deref()).is_some() && !has_key_file {
                if !is_requested {
                    drop(self.read(&account.id, Read::Plan));
                }
                continue;
            }
            if !is_requested && !multi_account.contains(&account.agent) {
                continue;
            }
            if !has_key_file && !is_requested {
                let is_known = scope == UsageRefreshScope::Scheduled
                    && account.status == AgentAccountStatus::Ok;
                let read = if is_known { Read::Home } else { Read::Identity };
                drop(self.read(&account.id, read));
            }
            drop(self.refresh_account(&account.id, false));
        }
        Ok(())
    }

    fn refresh_all(self: &Arc<Self>, scope: UsageRefreshScope) -> Later<Result<(), AccountError>> {
        if self.state().disposed {
            return Box::pin(std::future::ready(Ok(())));
        }
        if scope == UsageRefreshScope::Startup {
            self.announce_startup();
        }
        if let Err(error) = self.queue_pass(scope) {
            return Box::pin(std::future::ready(Err(error)));
        }
        let (inner, queued) = (Arc::clone(self), self.queue.idle());
        begin(&self.runtime, async move {
            queued.await;
            inner.arm_reset_timer()?;
            inner.announce_read_settled();
            Ok(())
        })
    }

    /// A pass nobody waits for.
    fn pass(self: &Arc<Self>, scope: UsageRefreshScope) {
        let pass = self.refresh_all(scope);
        self.runtime.spawn(async move {
            // In the original nothing catches this either.
            if let Err(error) = pass.await {
                tracing::error!("[ACCOUNTS] A pass over the accounts failed: {error}");
            }
        });
    }

    /// Reads again shortly after the first window starts again, when that is before the next pass.
    fn arm_reset_timer(self: &Arc<Self>) -> Result<(), AccountError> {
        let is_disposed = {
            let mut state = self.state();
            state.reset = None;
            state.disposed
        };
        if is_disposed {
            return Ok(());
        }
        let accounts = self.host.list_accounts()?;
        let multi_account = multi_account_agents(&accounts);
        let now_ms = self.host.now_ms().get();
        let soonest_ms = accounts
            .iter()
            .filter(|account| multi_account.contains(&account.agent) && !is_hidden_account(account))
            .flat_map(|account| account.last_usage.iter().flatten())
            .map(|window| window.resets_at.get() * 1000.0)
            .filter(|reset_ms| *reset_ms > now_ms)
            .reduce(f64::min);
        let Some(soonest_ms) = soonest_ms else {
            return Ok(());
        };
        let delay = Duration::try_from_secs_f64((soonest_ms - now_ms) / 1000.0)
            .unwrap_or(Duration::MAX)
            .saturating_add(AFTER_RESET);
        if delay > USAGE_REFRESH_INTERVAL {
            return Ok(());
        }
        let mut state = self.state();
        if state.disposed {
            return Ok(());
        }
        let inner = Arc::downgrade(self);
        state.reset = Some(Timer::start(&self.runtime, async move {
            tokio::time::sleep(delay).await;
            if let Some(inner) = inner.upgrade() {
                inner.pass(UsageRefreshScope::Scheduled);
            }
        }));
        Ok(())
    }
}

/// `AccountUsageRefresher`. The app has one. Dropping it stops its timers and what is still queued.
pub struct AccountUsageRefresher(Arc<Inner>);

impl fmt::Debug for AccountUsageRefresher {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountUsageRefresher")
            .finish_non_exhaustive()
    }
}

impl AccountUsageRefresher {
    /// The reads run on `runtime`.
    #[must_use]
    pub fn new(
        host: Arc<dyn AccountUsageHost>,
        reports: Option<Arc<AccountReports>>,
        runtime: Handle,
    ) -> Self {
        Self(Arc::new(Inner {
            host,
            reports,
            queue: SerialQueue::new(runtime.clone()),
            runtime,
            state: Mutex::default(),
        }))
    }

    /// Starts the first pass and the schedule.
    pub fn start(&self) {
        let mut state = self.0.state();
        if state.interval.is_some() || state.disposed {
            return;
        }
        let inner = Arc::downgrade(&self.0);
        state.startup = Some(Timer::start(&self.0.runtime, async move {
            tokio::time::sleep(STARTUP_DELAY).await;
            let Some(inner) = inner.upgrade() else {
                return;
            };
            inner.announce_startup();
            let gate = inner.host.startup_gate();
            let pass = Arc::clone(&inner);
            // Not a part of the timer, which a second pass must not take away.
            inner.runtime.spawn(async move {
                gate.await;
                pass.pass(UsageRefreshScope::Startup);
            });
        }));
        let inner = Arc::downgrade(&self.0);
        let first = Instant::now() + USAGE_REFRESH_INTERVAL;
        state.interval = Some(Timer::start(&self.0.runtime, async move {
            let mut ticks = tokio::time::interval_at(first, USAGE_REFRESH_INTERVAL);
            ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                inner.pass(UsageRefreshScope::Scheduled);
            }
        }));
    }

    pub fn dispose(&self) {
        let mut state = self.0.state();
        state.disposed = true;
        state.interval = None;
        state.startup = None;
        state.reset = None;
    }

    /// Looks whether another login signed in to the account's home. Answers once all that is queued ran.
    pub fn check_home(&self, account_id: &str) -> SharedAnswer<()> {
        self.0.read(account_id, Read::Home)
    }

    /// Reads the account's usage, unless its reading is young and `force` is false.
    pub fn refresh_account(&self, account_id: &str, force: bool) -> SharedAnswer<()> {
        self.0.refresh_account(account_id, force)
    }

    /// One read for all that ask at about the same time: joins the one under way, counts one that ended within the last
    /// minute, and begins one otherwise. Reads run one after the other, so many sessions at one limit would else wait for
    /// each other's.
    pub fn read_shared(&self, account_id: &str) -> SharedAnswer<()> {
        self.0.read_shared(account_id)
    }

    /// Runs a pass over every account, whether or not the answer is waited for. It is an error when the accounts
    /// cannot be read.
    pub fn refresh_all(&self, scope: UsageRefreshScope) -> Later<Result<(), AccountError>> {
        self.0.refresh_all(scope)
    }

    /// Reads the accounts whose reading is too old to rank them, and waits for that no longer than `timeout`. An
    /// account is asked once a minute.
    pub fn read_before_ranking(&self, accounts: &[AgentAccount], timeout: Duration) -> Later<()> {
        if self.0.state().disposed {
            return Box::pin(std::future::ready(()));
        }
        let now_ms = self.0.host.now_ms();
        let stale: Vec<&AgentAccount> = accounts
            .iter()
            .filter(|account| needs_read_before_ranking(account, now_ms))
            .collect();
        for account in &stale {
            let was_just_asked = {
                let mut state = self.0.state();
                let asked_at = state.ranking_read_at.get(&account.id);
                let was_just_asked = asked_at.is_some_and(|asked_at| {
                    now_ms.get() - asked_at.get() < ms(READ_BEFORE_RANKING_RETRY)
                });
                if !was_just_asked {
                    state.ranking_read_at.insert(account.id.clone(), now_ms);
                }
                was_just_asked
            };
            if !was_just_asked {
                drop(self.0.refresh_account(&account.id, true));
            }
        }
        let reads: Vec<SharedAnswer<()>> = {
            let state = self.0.state();
            let pending = |account: &&AgentAccount| state.pending_reads.get(&account.id);
            stale
                .iter()
                .filter_map(pending)
                .map(|(_, read)| read.clone())
                .collect()
        };
        let deadline = Instant::now() + timeout;
        Box::pin(async move {
            if tokio::time::timeout_at(deadline, join_all(reads))
                .await
                .is_err()
            {
                let timeout = timeout.as_millis();
                tracing::warn!(
                    "[ACCOUNTS] Usage reads before ranking ran past {timeout} ms; ranking on the stored readings"
                );
            }
        })
    }
}

impl Drop for AccountUsageRefresher {
    fn drop(&mut self) {
        self.dispose();
    }
}
