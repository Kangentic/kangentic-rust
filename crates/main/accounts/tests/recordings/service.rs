//! The recordings of `fixtures/record/service.ts`: one service on a database and a disk in memory.

use std::fmt::{Debug, Write};
use std::io::ErrorKind;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_accounts::error::AccountError;
use kangentic_accounts::homes::folder::{
    AccountFolderProblem, AccountFolderProblemCode, AccountFolderReport, AccountFolders,
    FolderDisk, FolderError, FolderHost, ProvisionInput,
};
use kangentic_accounts::homes::inherited_home::{DefaultHomeOrigin, InheritedHomes};
use kangentic_accounts::report::AccountReports;
use kangentic_accounts::service::accounts::SpawnAccounts;
use kangentic_accounts::service::background_stop::stop_background_session_on_account;
use kangentic_accounts::service::{
    AccountAdapter, AccountService, AccountServiceHost, DoubtCause, PlanOutcome, ResolvedAccount,
    SpawnRequest, SpawnResume, conversation_account_of, note_launch_not_signed_in,
    resolve_background_run_account, resolve_spawn_account, resume_account_match,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::shared::cli_output_shape::{
    CliAnswerShape, CliOutputLengthBucket, UnreadableCliOutput,
};
use kangentic_agent_common::utility_process::off_main_exec::{ExecFailureKind, ExecRunFailure};
use kangentic_agent_launch::accounts::{
    AccountIdentity, AccountSupportBase, AgentAccountSupport, AnyError, CopyFile, DeriveJson,
    EmptyUsageReadError, EmptyUsageReadReason, FolderAccountSupport, HomeIdentity, IdentifyError,
    IdentityReadError, IdentityReadReason, IdleUsageReading, KeyFileAccountSupport, PlanCheck,
    PlanCheckError, PlanCheckFailure, SharedEntry, SharedHow, UnreadableUsageError, UsageCacheAge,
    UsageReadError,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_config::outside::Later;
use kangentic_database::{Stamps, global_in_memory};
use kangentic_db_repositories::{AccountUsageSource, AgentAccountRepository};
use kangentic_pty_host::scheduling_gap::{GapMark, GapSource, SchedulingGap};
use kangentic_shared_domain::agent::ListedAgent;
use kangentic_shared_types::{AgentAccount, AgentAccountsConfig, Number, RateLimitWindow};
use kangentic_transition_engine::transition_engine::{ResumedConversation, StartAccounts};
use rusqlite::Connection;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::agent::agent_that_stops;
use crate::fake_disk::FakeDisk;
use crate::folder::{JsonOn, NothingRead};
use crate::script::{Outside, assign, replay, settle, text};
use crate::{NOW_SECONDS, each_case, lock};

type Facts = Arc<Mutex<Value>>;

/// The same defaults as `world()`.
fn world(start: &Value) -> Value {
    let mut facts = json!({
        "config": { "orderMode": "automatic", "autoSwitchAtLimit": true },
        "environment": {},
        "cliPaths": {
            "claude": "/bin/claude", "codex": "/bin/codex", "bare": "/bin/bare", "keys": "/bin/keys",
            "plain": "/bin/plain",
        },
        "remote": [],
        "listed": null,
        "saves": true,
        "version": "2.1.319 (Claude Code)",
        "gap": "no",
        "moved": 0,
        "unfocused": false,
        "stopsIn": null,
        "lockFails": false,
        "says": {},
    });
    assign(&mut facts, start);
    facts
}

/// Milliseconds since 1970, which only a step moves.
#[derive(Clone)]
struct Time(Arc<AtomicI64>);

impl Clock for Time {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct TestStamps {
    time: Time,
    ids: AtomicU32,
}

impl Stamps for TestStamps {
    fn now(&self) -> String {
        let now = Timestamp::from_millisecond(self.time.now_ms()).unwrap();
        format!("{now:.3}")
    }

    fn new_id(&self) -> String {
        format!(
            "00000000-0000-4000-8000-{:012}",
            self.ids.fetch_add(1, Ordering::SeqCst) + 1
        )
    }
}

/// What would be sent, written as the recording has it.
#[derive(Default)]
struct Shown(Mutex<Vec<Value>>);

impl ErrorReports for Shown {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let mut tags = details.tags;
        let mut tag = |name: &str| tags.shift_remove(name);
        let (problem, agent) = (tag("account_problem"), tag("agent"));
        tag("subsystem");
        let shown = match problem {
            Some(problem) => {
                let cause = details.contexts.get("cause").map(|cause| &cause["name"]);
                json!([problem, agent, details.contexts["account"], cause, tags])
            }
            None => json!(["failure", tags["stage"], error.error().name]),
        };
        lock(&self.0).push(shown);
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl UsageEvents for Shown {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        assert_eq!(name, "app_error");
        let props = json!(props);
        let shown = json!([
            "count",
            props["account_problem"],
            props["agent"],
            props["reason"]
        ]);
        lock(&self.0).push(shown);
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

fn home_name(folder: Option<&str>) -> &str {
    folder.map_or("own", |folder| folder.rsplit('/').next().unwrap())
}

fn is_word<Word: Copy>(
    words: &[Word],
    text: &Value,
    name: impl Fn(Word) -> &'static str,
) -> Option<Word> {
    let wanted = text.as_str()?;
    words.iter().copied().find(|word| name(*word) == wanted)
}

fn cause_of(failure: &Value) -> Option<AnyError> {
    let has_cause = failure["cause"] == json!(true);
    has_cause.then(|| Caught::named("TypeError", "the cause").into())
}

fn run_failure_of(failure: &Value) -> Option<ExecRunFailure> {
    let kinds = [
        ExecFailureKind::Timeout,
        ExecFailureKind::Signal,
        ExecFailureKind::ExitCode,
    ];
    let run = failure.get("run")?;
    Some(ExecRunFailure {
        kind: is_word(&kinds, &run["kind"], ExecFailureKind::as_str).unwrap(),
        exit_code: run["exitCode"].as_i64(),
    })
}

fn identity_of(answer: Result<Value, AnyError>) -> Result<AccountIdentity, IdentifyError> {
    let answer = answer.map_err(IdentifyError::Other)?;
    if let Some(reason) = answer["error"].as_str() {
        let mut error = IdentityReadError::new(if reason == "identity-unreadable" {
            IdentityReadReason::Unreadable
        } else {
            IdentityReadReason::RunFailed
        });
        error.cause = cause_of(&answer);
        error.run_failure = run_failure_of(&answer);
        error.output = answer.get("output").map(|_| UnreadableCliOutput {
            shape: CliAnswerShape::LeadingText,
            length: CliOutputLengthBucket::Under100,
        });
        return Err(error.into());
    }
    let optional = |name: &str| answer[name].as_str().map(str::to_owned);
    Ok(AccountIdentity {
        signed_in: answer["signedIn"] == json!(true),
        email: optional("email"),
        org_id: answer.get("orgId").map(|_| optional("orgId")),
        plan: optional("plan"),
        has_subscription: answer["hasSubscription"].as_bool(),
    })
}

fn usage_of(answer: Result<Value, AnyError>) -> Result<Option<IdleUsageReading>, UsageReadError> {
    let answer = answer.map_err(UsageReadError::Other)?;
    let windows =
        |value: &Value| serde_json::from_value::<Vec<RateLimitWindow>>(value.clone()).unwrap();
    if answer.is_null() {
        return Ok(None);
    }
    if answer.is_array() {
        return Ok(Some(windows(&answer).into()));
    }
    if answer.get("error").is_none() {
        return Ok(Some(IdleUsageReading {
            windows: windows(&answer["windows"]),
            absent_window_ids: serde_json::from_value(answer["absentWindowIds"].clone()).unwrap(),
            fetched_at_ms: answer["fetchedAtMs"].as_f64().map(Number::new),
        }));
    }
    let reasons = [
        EmptyUsageReadReason::RunFailed,
        EmptyUsageReadReason::StateUnreadable,
        EmptyUsageReadReason::StateNotRecord,
        EmptyUsageReadReason::NoCache,
        EmptyUsageReadReason::CacheStale,
        EmptyUsageReadReason::CliTooOld,
        EmptyUsageReadReason::NoWindows,
        EmptyUsageReadReason::NoAnswer,
    ];
    let Some(reason) = is_word(&reasons, &answer["error"], EmptyUsageReadReason::as_str) else {
        let keys = answer["keys"].as_str().unwrap_or_default().to_owned();
        return Err(UnreadableUsageError { keys }.into());
    };
    let ages = [
        UsageCacheAge::Under1Hour,
        UsageCacheAge::Under1Day,
        UsageCacheAge::Over1Day,
    ];
    let mut error = EmptyUsageReadError::new(reason);
    error.cause = cause_of(&answer);
    error.run_failure = run_failure_of(&answer);
    error.cache_age = is_word(&ages, &answer["cacheAge"], UsageCacheAge::as_str);
    Err(error.into())
}

fn plan_of(answer: Result<Value, AnyError>) -> Result<PlanCheck, PlanCheckFailure> {
    let answer = answer.map_err(PlanCheckFailure::Other)?;
    match answer["outcome"].as_str() {
        Some("answered") => Ok(PlanCheck::Answered),
        Some(_) => Ok(PlanCheck::Refused {
            text: answer["text"].as_str().map(str::to_owned),
        }),
        None => Err(PlanCheckFailure::NoAnswer(PlanCheckError { cause: None })),
    }
}

/// Makes the adapters of `adaptersOf`.
struct Adapters {
    facts: Facts,
    outside: Arc<Outside>,
}

impl Adapters {
    /// What the CLI, or a home when there is no path of one, says of a home.
    fn ask(
        &self,
        name: &'static str,
        agent: &'static str,
        usual: Value,
    ) -> impl Fn(Option<&str>, Option<&str>) -> Later<Result<Value, AnyError>>
    + Send
    + Sync
    + 'static
    + use<> {
        let (facts, outside) = (Arc::clone(&self.facts), Arc::clone(&self.outside));
        move |cli_path, folder| {
            let (facts, usual) = (Arc::clone(&facts), usual.clone());
            let home = home_name(folder).to_owned();
            let mut told = vec![json!(name), json!(agent)];
            told.extend(cli_path.map(|path| json!(path)));
            told.push(json!(home));
            outside.later(json!(told), move || {
                let answer = lock(&facts)["says"][format!("{name} {agent} {home}")].clone();
                if answer.is_null() { usual } else { answer }
            })
        }
    }

    fn folder_support(&self, agent: &'static str) -> FolderAccountSupport {
        let upper = agent.to_uppercase();
        let variable = format!("{upper}_HOME");
        let identify = self.ask(
            "identify",
            agent,
            json!({ "signedIn": false, "email": null, "plan": null, "hasSubscription": null }),
        );
        FolderAccountSupport {
            base: AccountSupportBase {
                overriding_credential_env_vars: vec![
                    format!("{upper}_KEY"),
                    format!("{upper}_TOKEN"),
                ],
                ..AccountSupportBase::default()
            },
            home_env_vars: vec![variable.clone()],
            account_env: Arc::new(move |folder, default_home| {
                IndexMap::from([
                    (variable.clone(), folder.to_owned()),
                    (format!("{variable}_FROM"), default_home.to_owned()),
                ])
            }),
            default_home: Arc::new(move || format!("/home/dev/.{agent}")),
            builtin_home: None,
            account_data_subfolder: None,
            login_args: vec!["login".to_owned()],
            login_email_args: None,
            read_home_identity: None,
            login_files: None,
            login_is_interactive: false,
            home_logins_kept_apart: false,
            shared_entries: Vec::new(),
            carry_conversation: None,
            conversations_stay_on_account: false,
            unproven: false,
            is_conversation_refusal: None,
            identify: Arc::new(move |cli_path, folder| {
                let answer = identify(Some(cli_path), folder);
                Box::pin(async move { identity_of(answer.await) })
            }),
            read_idle_usage: None,
            check_plan: None,
        }
    }

    fn add_usage(&self, support: &mut FolderAccountSupport, agent: &'static str) {
        let usage = self.ask("usage", agent, Value::Null);
        support.read_idle_usage = Some(Arc::new(move |cli_path, folder| {
            let answer = usage(Some(cli_path), folder);
            Box::pin(async move { usage_of(answer.await) })
        }));
    }

    fn add_plan_and_home(&self, support: &mut FolderAccountSupport, agent: &'static str) {
        let plan = self.ask("plan", agent, json!({ "outcome": "answered" }));
        support.check_plan = Some(Arc::new(move |cli_path, folder| {
            let answer = plan(Some(cli_path), folder);
            Box::pin(async move { plan_of(answer.await) })
        }));
        let home = self.ask("home", agent, Value::Null);
        support.read_home_identity = Some(Arc::new(move |folder| {
            let answer = home(None, folder);
            Box::pin(async move {
                let answer = answer.await.unwrap();
                Some(HomeIdentity {
                    email: answer["email"].as_str()?.to_owned(),
                    org_id: answer["orgId"].as_str().map(str::to_owned),
                })
            })
        }));
    }

    fn shared_entries(&self) -> Vec<SharedEntry> {
        let mut state = DeriveJson::new(|source, current, _| {
            let mut all = current.clone();
            all.extend(source.clone());
            all
        });
        let facts = Arc::clone(&self.facts);
        state.lock = Some(Arc::new(move |_, work| {
            if lock(&facts)["lockFails"] == json!(true) {
                Box::pin(async { Err("lock failed".into()) })
            } else {
                work
            }
        }));
        let settings = CopyFile {
            required: true,
            report_replaced: true,
            transform: None,
        };
        [
            ("settings.json", SharedHow::CopyFile(settings)),
            ("projects", SharedHow::OwnDir),
            (
                "notes.md",
                SharedHow::Text(Arc::new(|home| Some(format!("@{home}/notes.md\n")))),
            ),
            ("state.json", SharedHow::DeriveJson(Box::new(state))),
        ]
        .map(|(name, how)| SharedEntry {
            name: name.to_owned(),
            how,
        })
        .into()
    }

    fn all(&self) -> Vec<AccountAdapter> {
        let mut claude = self.folder_support("claude");
        claude.builtin_home = Some(Arc::clone(&claude.default_home));
        claude.shared_entries = self.shared_entries();
        claude.home_logins_kept_apart = true;
        claude.base.usage_windows = serde_json::from_value(json!([
            { "id": "five-hour", "label": "5h session", "iconKind": "session" },
            { "id": "seven-day", "label": "7d weekly", "iconKind": "period" },
        ]))
        .unwrap();
        claude.login_email_args = Some(Arc::new(|email| {
            vec!["--email".to_owned(), email.to_owned()]
        }));
        self.add_usage(&mut claude, "claude");
        self.add_plan_and_home(&mut claude, "claude");
        let outside = Arc::clone(&self.outside);
        claude.carry_conversation = Some(Arc::new(move |input| {
            let told = json!([
                "carry",
                input.agent_session_id,
                input.cwd,
                input.default_home,
                input.to_home,
                input.homes
            ]);
            outside.later(told, || ())
        }));

        let mut codex = self.folder_support("codex");
        codex.account_data_subfolder = Some(".codex".to_owned());
        codex.login_is_interactive = true;
        codex.conversations_stay_on_account = true;
        codex.unproven = true;
        self.add_usage(&mut codex, "codex");

        let mut bare = self.folder_support("bare");
        self.add_plan_and_home(&mut bare, "bare");

        let keys = KeyFileAccountSupport {
            base: AccountSupportBase::default(),
            key_env_vars: vec!["API_*".to_owned(), "OTHER_KEY".to_owned()],
            env_file_var: Some("ENV_FILE".to_owned()),
        };
        let folder = |support| Some(AgentAccountSupport::Folder(Box::new(support)));
        [
            ("claude", folder(claude), true),
            ("codex", folder(codex), false),
            ("plain", None, true),
            ("bare", folder(bare), false),
            ("keys", Some(AgentAccountSupport::KeyFile(keys)), false),
        ]
        .map(|(name, support, reports_rate_limits)| AccountAdapter {
            name: name.to_owned(),
            support: support.map(Arc::new),
            reports_rate_limits,
        })
        .into()
    }
}

struct Host {
    facts: Facts,
    outside: Arc<Outside>,
    database: Mutex<Connection>,
    stamps: TestStamps,
    adapters: Vec<AccountAdapter>,
    folders: AccountFolders,
    disk: Arc<FakeDisk>,
    /// Folder refreshes under way, which run on threads of their own.
    refreshing: Arc<AtomicUsize>,
    refreshes_started: AtomicUsize,
    time: Time,
}

impl Host {
    fn fact(&self, name: &str) -> Value {
        lock(&self.facts)[name].clone()
    }

    fn fact_later<Answer: Send + 'static>(
        &self,
        told: Value,
        answer: impl FnOnce(&Value) -> Answer + Send + 'static,
    ) -> Later<Result<Answer, AnyError>> {
        let facts = Arc::clone(&self.facts);
        if self.fact("answersAtOnce") == json!(true) {
            self.outside.tell(told);
            return Box::pin(std::future::ready(Ok(answer(&lock(&facts)))));
        }
        self.outside.later(told, move || answer(&lock(&facts)))
    }

    fn path_later(&self, call: &str, agent: &str) -> Later<Result<Option<String>, AnyError>> {
        let name = agent.to_owned();
        self.fact_later(json!([call, agent]), move |facts| {
            facts["cliPaths"][name].as_str().map(str::to_owned)
        })
    }

    async fn settled(&self) {
        loop {
            let started = self.refreshes_started.load(Ordering::SeqCst);
            let is_quiet = self.refreshing.load(Ordering::SeqCst) == 0;
            settle().await;
            // What follows a refresh may start another one.
            if is_quiet && started == self.refreshes_started.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    /// Every row with what the list does not say of it, by id in the order of the list.
    fn stored(&self) -> IndexMap<String, Value> {
        let database = lock(&self.database);
        let rows = AgentAccountRepository::new(&*database, &self.stamps);
        let shown = |account: AgentAccount| {
            let picked = rows.picked_for(&account.agent).unwrap().as_ref() == Some(&account.id);
            let source = rows.usage_source_of(&account.id).unwrap();
            let source = source.map(|source| match source {
                AccountUsageSource::Idle => "idle",
                AccountUsageSource::Live => "live",
            });
            let mut row = json!(account);
            assign(&mut row, &json!({ "picked": picked, "source": source }));
            (account.id, row)
        };
        rows.list().unwrap().into_iter().map(shown).collect()
    }

    fn removed_names(&self) -> IndexMap<String, String> {
        let database = lock(&self.database);
        AgentAccountRepository::new(&*database, &self.stamps)
            .removed_names()
            .unwrap()
    }
}

impl GapSource for Host {
    fn mark(&self) -> GapMark {
        GapMark {
            host_run: Some(1),
            seen: 0,
        }
    }

    fn since(&self, _mark: &GapMark) -> SchedulingGap {
        self.outside.tell(json!(["gapSince"]));
        serde_json::from_value(self.fact("gap")).unwrap()
    }
}

impl AccountServiceHost for Host {
    fn with_accounts(&self, work: &mut dyn FnMut(&AgentAccountRepository<'_>)) {
        let database = lock(&self.database);
        work(&AgentAccountRepository::new(&*database, &self.stamps));
    }

    fn adapter(&self, agent: &str) -> Option<AccountAdapter> {
        let mut adapters = self.adapters.iter();
        adapters.find(|adapter| adapter.name == agent).cloned()
    }

    fn adapters(&self) -> Vec<AccountAdapter> {
        self.adapters.clone()
    }

    fn config(&self) -> AgentAccountsConfig {
        serde_json::from_value(self.fact("config")).unwrap()
    }

    fn write_config(&self, next: AgentAccountsConfig) {
        let next = json!(next);
        self.outside.tell(json!(["writeConfig", next]));
        lock(&self.facts)["config"] = next;
    }

    fn disk(&self) -> &dyn FolderDisk {
        &*self.disk
    }

    fn refresh_folder(
        &self,
        input: ProvisionInput,
    ) -> Later<Result<AccountFolderReport, FolderError>> {
        let refreshing = Arc::clone(&self.refreshing);
        refreshing.fetch_add(1, Ordering::SeqCst);
        self.refreshes_started.fetch_add(1, Ordering::SeqCst);
        let refreshed = self.folders.provision(input);
        let is_private = self.fact("historyPrivate").as_bool();
        Box::pin(async move {
            let mut report = refreshed.await;
            refreshing.fetch_sub(1, Ordering::SeqCst);
            if let (Ok(report), Some(is_private)) = (&mut report, is_private) {
                report.history_private = is_private;
                if is_private {
                    report.problems.push(AccountFolderProblem {
                        entry: "projects".to_owned(),
                        code: AccountFolderProblemCode::HistoryPrivate,
                        detail: String::new(),
                        shape: None,
                        link_target: None,
                    });
                }
            }
            report
        })
    }

    fn cli_path(&self, agent: &str) -> Later<Result<Option<String>, AnyError>> {
        self.path_later("cliPath", agent)
    }

    fn listed_cli_path(&self, agent: &str) -> Later<Result<Option<String>, AnyError>> {
        self.path_later("listedCliPath", agent)
    }

    fn cli_version(&self, agent: &str) -> Later<Result<Option<String>, AnyError>> {
        self.fact_later(json!(["cliVersion", agent]), |facts| {
            facts["version"].as_str().map(str::to_owned)
        })
    }

    fn uses_remote_target(
        &self,
        agent: &str,
        known_cli_path: Option<&str>,
    ) -> Later<Result<bool, AnyError>> {
        let name = json!(agent);
        self.fact_later(json!(["remote", agent, known_cli_path]), move |facts| {
            facts["remote"].as_array().unwrap().contains(&name)
        })
    }

    fn on_refused(&self, account_id: &str) -> Result<(), AnyError> {
        self.outside.now(json!(["onRefused", account_id]))
    }

    fn on_changed(&self) -> Result<(), AnyError> {
        self.outside.now(json!(["onChanged"]))
    }

    fn read_listed_agents(&self) -> Option<Vec<ListedAgent>> {
        self.outside.tell(json!(["readListed"]));
        serde_json::from_value(self.fact("listed")).unwrap()
    }

    fn save_listed_agents(&self, agents: &[ListedAgent]) -> bool {
        self.outside.tell(json!(["saveListed", agents]));
        self.fact("saves") == json!(true)
    }

    fn environment(&self) -> Environment {
        serde_json::from_value(self.fact("environment")).unwrap()
    }

    fn default_home_origin(&self, agent: &str, home_variables: &[String]) -> DefaultHomeOrigin {
        InheritedHomes::default().origin(
            agent,
            home_variables,
            &self.environment(),
            Platform::Linux,
        )
    }

    fn scheduling_gap(&self) -> &dyn GapSource {
        self
    }

    fn read_before_ranking(&self, accounts: Vec<AgentAccount>) -> Later<Result<(), AnyError>> {
        let mut told = vec![json!("readBeforeRanking")];
        told.extend(accounts.iter().map(|account| json!(account.id)));
        self.outside.later(json!(told), || ())
    }

    #[expect(clippy::cast_possible_truncation, reason = "a small number")]
    fn repoint_sessions(
        &self,
        home_account_id: &str,
        to_account_id: &str,
    ) -> Result<usize, AnyError> {
        self.outside
            .now(json!(["repoint", home_account_id, to_account_id]))?;
        Ok(self.fact("moved").as_u64().unwrap() as usize)
    }

    fn app_unfocused_since(&self, since_ms: Number) -> bool {
        self.outside.tell(json!(["unfocusedSince", since_ms]));
        self.fact("unfocused") == json!(true)
    }

    #[expect(clippy::cast_precision_loss, reason = "a time a double holds")]
    fn now_ms(&self) -> Number {
        Number::new(self.time.now_ms() as f64)
    }
}

fn shown_resolved(account: Option<ResolvedAccount>) -> Value {
    json!(account.map(
        |ResolvedAccount {
             id,
             agent,
             kind,
             env,
         }| { json!({ "id": id, "agent": agent, "kind": kind, "env": env }) }
    ))
}

/// The values a call has in a script, where the word `undefined` is a value that is not there.
struct Values(Vec<Value>);

impl Values {
    fn raw(&self, index: usize) -> Option<&Value> {
        self.0
            .get(index)
            .filter(|value| **value != json!("undefined"))
    }

    fn get<Wanted: DeserializeOwned>(&self, index: usize) -> Wanted {
        serde_json::from_value(self.raw(index).cloned().unwrap_or_default()).unwrap()
    }

    fn text(&self, index: usize) -> String {
        self.get(index)
    }

    fn spawn(&self) -> SpawnRequest {
        SpawnRequest {
            agent: self.text(0),
            override_account_id: self.get(1),
            conversation_account_id: self
                .raw(2)
                .map(|ran_on| serde_json::from_value(ran_on.clone()).unwrap()),
            resume: self
                .raw(3)
                .filter(|resume| !resume.is_null())
                .map(|resume| SpawnResume {
                    agent_session_id: text(resume, "agentSessionId"),
                    cwd: text(resume, "cwd"),
                }),
            skips_usage_reads: self.raw(4) == Some(&json!(false)),
        }
    }
}

type Answer = Later<Result<Value, AnyError>>;

fn now<Given: Serialize>(answer: Result<Given, AccountError>) -> Answer {
    let answer = answer.map(|answer| json!(answer));
    Box::pin(std::future::ready(answer.map_err(AnyError::from)))
}

fn later<Given: Serialize + 'static>(answer: Later<Result<Given, AccountError>>) -> Answer {
    Box::pin(async move { Ok(json!(answer.await?)) })
}

/// Calls a method of the service, or one that takes the service, which `stopService` took away.
fn call(
    host: &Host,
    all: &Arc<AccountService>,
    running: &mut bool,
    name: &str,
    values: Values,
) -> Answer {
    let service = Arc::clone(all);
    let given = running.then(|| Arc::clone(all));
    let id = || values.text(0);
    match name {
        "stopService" => {
            *running = false;
            now(Ok(()))
        }
        "refreshFolder" => {
            let account = lock_account(host, &id());
            later(service.refresh_folder(account))
        }
        "refreshIdentity" => later(service.refresh_identity(&id())),
        "checkHomeIdentity" => later(service.check_home_identity(&id())),
        "refreshUsage" => later(service.refresh_usage(&id())),
        "checkPlan" => {
            let checked = service.check_plan(&id());
            Box::pin(async move {
                Ok(json!(match checked.await? {
                    PlanOutcome::Answered => "answered",
                    PlanOutcome::Refused => "refused",
                }))
            })
        }
        "checkPlanWhenInDoubt" => {
            let cause = match values.text(1).as_str() {
                "failed-run" => DoubtCause::FailedRun,
                _ => DoubtCause::StaleUsage,
            };
            later(service.check_plan_when_in_doubt(&id(), cause))
        }
        "notePlanRefused" => now(service.note_plan_refused(&id(), &values.text(1))),
        "noteSessionNotSignedIn" => now(service.note_session_not_signed_in(&id())),
        "noteLaunchNotSignedIn" => {
            let account: Option<String> = values.get(1);
            now(note_launch_not_signed_in(
                given.as_deref(),
                Some(&values.text(0)),
                account.as_deref(),
            ))
        }
        "loginCommand" => {
            let command = service.login_command(&id());
            Box::pin(async move {
                Ok(json!(command.await?.map(|command| {
                    let mut shown =
                        json!({ "cliPath": command.cli_path, "args": command.args, "env": command.env });
                    if let Some(cwd) = command.cwd {
                        shown["cwd"] = json!(cwd);
                    }
                    shown
                })))
            })
        }
        "createFolderAccount" => later(service.create_folder_account(&id())),
        "completeLogin" => {
            let ended = service.complete_login(&id());
            Box::pin(async move {
                let ended = ended.await?;
                Ok(json!({ "account": ended.account, "duplicateOf": ended.duplicate_of }))
            })
        }
        "addKeyFileAccount" => {
            let added = service.add_key_file_account(&values.text(0), &values.text(1));
            now(added.map(|added| match added {
                Ok(account) => json!({ "ok": true, "account": account }),
                Err(refusal) => json!({ "ok": false, "reason": refusal }),
            }))
        }
        "nextFolderPath" => now(Ok(service.next_folder_path(&id()))),
        "ensureDefaultAccount" => now(service.ensure_default_account(&id())),
        "ordered" => now(service.ordered(&id())),
        "followsOrderMode" => now(Ok(service.follows_order_mode(&id()))),
        "isUnproven" => now(Ok(service.is_unproven(&id()))),
        "reconcileDuplicateLogins" => now(service.reconcile_duplicate_logins(&id())),
        "recordUsage" => {
            let windows: Option<Vec<RateLimitWindow>> = values.get(0);
            now(service.record_usage(&windows.unwrap_or_default()))
        }
        "remove" => now(service.remove(&id())),
        "reorder" => now(service.reorder(&id(), &values.get::<Vec<String>>(1))),
        "clearPicks" => now(service.clear_picks()),
        "switchTo" => now(service.switch_to(&id())),
        "envsForBackgroundStop" => {
            let account: Option<String> = values.get(1);
            now(service.envs_for_background_stop(&id(), account.as_deref()))
        }
        "listForTab" => later(service.list_for_tab()),
        "cards" => later(service.cards()),
        "runsWhereHomesDoNotReach" => {
            let reaches = service.runs_where_homes_do_not_reach(&id(), &values.text(1));
            Box::pin(async move { Ok(json!(reaches.await)) })
        }
        "resolveForSpawn" => {
            let resolved = service.resolve_for_spawn(values.spawn());
            Box::pin(async move { Ok(shown_resolved(resolved.await?)) })
        }
        "resolveSpawnAccount" => {
            let request = values.spawn();
            if !request.skips_usage_reads {
                return on_this_thread(resolve_for_start(given, request));
            }
            Box::pin(async move {
                Ok(shown_resolved(
                    resolve_spawn_account(given.as_deref(), request).await,
                ))
            })
        }
        "resolveBackgroundRunAccount" => Box::pin(async move {
            let (agent, cli_path) = (values.text(0), values.text(1));
            let resolved =
                resolve_background_run_account(given.as_deref(), &agent, &cli_path).await;
            Ok(json!(resolved.map(|account| {
                json!({ "id": account.id, "env": account.env })
            })))
        }),
        "stopBackgroundSession" => {
            let (facts, outside) = (Arc::clone(&host.facts), Arc::clone(&host.outside));
            let stop = move |env: Option<&Environment>| {
                let facts = Arc::clone(&facts);
                let home = env.and_then(|env| env.values().next()).map(String::as_str);
                let home = json!(home_name(home));
                outside.later(json!(["stop", env]), move || {
                    lock(&facts)["stopsIn"] == home
                })
            };
            let (agent, account): (String, Option<String>) = (values.text(0), values.get(1));
            if account.is_none() {
                return on_this_thread(stop_for_start(given, agent, stop));
            }
            Box::pin(async move {
                let stopped = stop_background_session_on_account(
                    given.as_deref(),
                    &agent,
                    account.as_deref(),
                    &stop,
                );
                Ok(json!(stopped.await?))
            })
        }
        _ => unreachable!("no call {name}"),
    }
}

/// The answer of work that stays on the thread of the test, as a start does.
fn on_this_thread(work: impl Future<Output = Result<Value, AnyError>> + 'static) -> Answer {
    let (tell, told) = oneshot::channel();
    tokio::task::spawn_local(async move { tell.send(work.await).unwrap() });
    Box::pin(async move { told.await? })
}

/// `resolveSpawnAccount`, as a start asks for it.
async fn resolve_for_start(
    service: Option<Arc<AccountService>>,
    request: SpawnRequest,
) -> Result<Value, AnyError> {
    let accounts = SpawnAccounts {
        service: Arc::new(
            service
                .as_deref()
                .cloned()
                .map_or_else(OnceLock::new, OnceLock::from),
        ),
        stop: Arc::new(|_| unreachable!("nothing is stopped")),
    };
    let conversation = request
        .conversation_account_id
        .as_ref()
        .map(Option::as_deref);
    let resume = request.resume.as_ref().map(|resume| ResumedConversation {
        agent_session_id: &resume.agent_session_id,
        cwd: &resume.cwd,
    });
    let chosen = request.override_account_id.as_deref();
    let account = accounts
        .resolve(&request.agent, chosen, conversation, resume)
        .await;
    Ok(json!(account.map(|account| {
        json!({ "id": account.id, "agent": account.agent, "kind": account.kind, "env": account.env })
    })))
}

/// `stopBackgroundSessionOnAccount`, as a start asks for it.
async fn stop_for_start(
    service: Option<Arc<AccountService>>,
    agent: String,
    stop: impl Fn(Option<&Environment>) -> Later<Result<bool, AnyError>> + Send + Sync + 'static,
) -> Result<Value, AnyError> {
    let asked_agent = agent.clone();
    let accounts = SpawnAccounts {
        service: Arc::new(
            service
                .as_deref()
                .cloned()
                .map_or_else(OnceLock::new, OnceLock::from),
        ),
        stop: Arc::new(move |asked| {
            let what = [&asked.agent, &asked.agent_session_id, &asked.cli_path];
            assert_eq!(what, [&asked_agent, "talk", "/bin/agent"]);
            stop(asked.env.as_ref())
        }),
    };
    let stopped = |stops: bool| {
        accounts.stop_background_session(&agent_that_stops(&agent, stops), "talk", "/bin/agent")
    };
    assert!(
        !stopped(false).await?,
        "an agent without such sessions is not asked"
    );
    Ok(json!(stopped(true).await?))
}

fn lock_account(host: &Host, account_id: &str) -> AgentAccount {
    let mut row = host.stored().shift_remove(account_id).unwrap();
    let members = row.as_object_mut().unwrap();
    members.shift_remove("picked");
    members.shift_remove("source");
    serde_json::from_value(row).unwrap()
}

fn host(disk: Arc<FakeDisk>, sql: &str, start: &Value) -> Host {
    #[expect(clippy::cast_possible_truncation, reason = "a whole number")]
    let time = Time(Arc::new(AtomicI64::new(NOW_SECONDS.get() as i64 * 1000)));
    let stamps = TestStamps {
        time: time.clone(),
        ids: AtomicU32::new(0),
    };
    let database = global_in_memory(&stamps).unwrap();
    database.execute_batch(sql).unwrap();
    stamps.ids.store(0, Ordering::SeqCst);
    let folder_host = FolderHost {
        disk: disk.clone(),
        writer: Arc::new(JsonOn(disk.clone())),
        open_reads: Arc::new(NothingRead),
        clock: Arc::new(time.clone()),
        platform: Platform::Linux,
        environment: Environment::new(),
        temp_folder: "/tmp".to_owned(),
        home_folder: "/home/dev".to_owned(),
    };
    let facts: Facts = Arc::new(Mutex::new(world(start)));
    let outside = Arc::new(Outside::default());
    let adapters = Adapters {
        facts: Arc::clone(&facts),
        outside: Arc::clone(&outside),
    };
    Host {
        adapters: adapters.all(),
        facts,
        outside,
        database: Mutex::new(database),
        stamps,
        folders: AccountFolders::new(folder_host, Handle::current()),
        disk,
        refreshing: Arc::default(),
        refreshes_started: AtomicUsize::default(),
        time,
    }
}

async fn run(disk: Arc<FakeDisk>, sql: &str, start: &Value, steps: Vec<Value>) -> Vec<Value> {
    let host = Arc::new(host(disk, sql, start));
    let shown = Arc::new(Shown::default());
    let reports = AccountReports::new(shown.clone(), shown.clone(), Platform::Linux);
    let reports = Arc::new(reports);
    let service = Arc::new(AccountService::new(
        host.clone(),
        Arc::clone(&reports),
        Platform::Linux,
        "/config".to_owned(),
        Handle::current(),
    ));
    let mut running = true;
    let mut before = host.stored();
    let mut names = host.removed_names();
    let mut steady = Vec::new();
    for step in steps {
        if let Some(name) = step["call"].as_str() {
            let values = Values(step["values"].as_array().unwrap().clone());
            host.outside
                .answer(Ok(call(&host, &service, &mut running, name, values)));
        } else if step["set"].is_object() {
            assign(&mut lock(&host.facts), &step["set"]);
        } else if step["says"].is_object() {
            assign(&mut lock(&host.facts)["says"], &step["says"]);
        } else if let Some(seconds) = step["wait"].as_f64() {
            let passed = Duration::from_secs_f64(seconds);
            host.time
                .0
                .fetch_add(i64::try_from(passed.as_millis()).unwrap(), Ordering::SeqCst);
            tokio::time::advance(passed).await;
        } else if let Some(path) = step["write"].as_str() {
            host.disk.put(path, step["text"].as_str().unwrap());
        } else if let Some(path) = step["remove"].as_str() {
            host.disk.remove(path);
        } else {
            assert!(host.outside.step(&step), "an unknown step: {step}");
        }
        host.settled().await;
        let after = host.stored();
        let changed = after
            .iter()
            .filter(|(id, row)| before.get(*id) != Some(*row));
        let changed: Vec<&Value> = changed.map(|(_, row)| row).collect();
        let gone: Vec<&String> = before
            .keys()
            .filter(|id| !after.contains_key(*id))
            .collect();
        let mut taken: Map<String, Value> = host.outside.take();
        taken.insert(
            "reports".to_owned(),
            json!(std::mem::take(&mut *lock(&shown.0))),
        );
        taken.insert("rows".to_owned(), json!(changed));
        taken.insert("gone".to_owned(), json!(gone));
        let names_now = host.removed_names();
        if names_now != names {
            taken.insert("removed".to_owned(), json!(names_now));
        }
        reports.reset();
        steady.push(Value::Object(taken));
        (before, names) = (after, names_now);
    }
    steady
}

#[test]
fn serves_the_accounts_as_the_original() {
    for fixture in [
        "account-service-sign-ins",
        "account-service-changes",
        "account-service-logins",
        "account-service-plans",
        "account-service-usage",
        "account-service-spawns",
        "account-service-cards",
        "account-service-mixed",
        "newer/account-service-early-resets",
    ] {
        each_case(fixture, |case| {
            let disk = Arc::new(FakeDisk::of(case));
            let (sql, start): (String, Value) = (case.argument(0), case.argument(1));
            let steady = replay(run(disk.clone(), &sql, &start, case.argument(2)));
            case.assert_returns(&steady);
            case.assert_files(&disk.files());
        });
    }
}

/// Only a shared history that could not be linked makes it private, and the recorder has no links.
#[test]
fn keeps_whether_the_history_of_a_folder_is_private() {
    let sql = "INSERT INTO agent_accounts (id, agent, kind, folder_path, status, position, created_at) \
               VALUES ('two', 'claude', 'folder', '/config/accounts/claude/two', 'ok', 1, 't');";
    let disk = Arc::new(FakeDisk::default());
    let refresh = json!({ "call": "refreshFolder", "values": ["two"] });
    let steps = vec![
        refresh.clone(),
        json!({ "set": { "historyPrivate": true } }),
        refresh.clone(),
        refresh.clone(),
        json!({ "set": { "historyPrivate": false } }),
        refresh,
    ];
    let steady = replay(run(disk, sql, &json!({}), steps));
    let kept = |step: usize| steady[step]["rows"][0]["historyPrivate"].clone();
    assert_eq!(
        [kept(0), kept(2), kept(3), kept(5)],
        [Value::Null, json!(true), Value::Null, json!(false)]
    );
    // A private history is shown in the list. It is no problem to report.
    assert_eq!(steady[2]["reports"], json!([]));
}

/// A promise that is settled still answers after its caller went on. An answer of the host can be there at once here.
#[test]
fn lists_what_was_saved_before_an_answer_that_is_there_at_once() {
    let sql = "DELETE FROM agent_accounts;";
    let steps = vec![
        json!({ "call": "listForTab", "values": [] }),
        json!({ "call": "listForTab", "values": [] }),
    ];
    let start = json!({ "answersAtOnce": true });
    let steady = replay(run(Arc::new(FakeDisk::default()), sql, &start, steps));
    let answer = |step: usize| &steady[step]["answers"][0][1];
    assert_eq!(
        (&answer(0)["cards"], &answer(0)["checked"]),
        (&json!([]), &json!(false))
    );
    assert_eq!(answer(1)["checked"], json!(true));
    assert!(!answer(1)["cards"].as_array().unwrap().is_empty());
}

/// The recorder has no links.
#[test]
fn reports_where_a_link_of_the_user_leads() {
    let sql = "INSERT INTO agent_accounts (id, agent, kind, folder_path, status, position, created_at) \
               VALUES ('two', 'claude', 'folder', '/config/accounts/claude/two', 'ok', 1, 't');";
    let disk = Arc::new(FakeDisk::default());
    disk.put_folder("/elsewhere");
    disk.put_link("/config/accounts/claude/two/projects", "/elsewhere");
    let steps = vec![json!({ "call": "refreshFolder", "values": ["two"] })];
    let steady = replay(run(disk, sql, &json!({}), steps));
    let reports = steady[0]["reports"].as_array().unwrap();
    let report = reports
        .iter()
        .find(|report| report[2]["entry"] == "projects")
        .unwrap();
    assert_eq!(report[0], "folder-entry-user-owned");
    let known = ["reason", "shape", "link_target"].map(|name| report[2][name].as_str().unwrap());
    assert_eq!(known, ["link-elsewhere", "link-elsewhere", "other"]);
}

/// The recorder reads the same table after each step, so it cannot take it away.
#[test]
fn stops_a_background_session_without_a_list_of_accounts() {
    let asked = replay(async {
        let host = host(
            Arc::new(FakeDisk::default()),
            "DROP TABLE agent_accounts;",
            &json!({}),
        );
        let shown = Arc::new(Shown::default());
        let service = AccountService::new(
            Arc::new(host),
            Arc::new(AccountReports::new(shown.clone(), shown, Platform::Linux)),
            Platform::Linux,
            "/config".to_owned(),
            Handle::current(),
        );
        assert!(service.envs_for_background_stop("claude", None).is_err());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let stop = {
            let asked = Arc::clone(&asked);
            move |env: Option<&Environment>| -> Later<Result<bool, AnyError>> {
                lock(&asked).push(env.cloned());
                Box::pin(std::future::ready(Ok(true)))
            }
        };
        let stopped = stop_background_session_on_account(Some(&service), "claude", None, &stop);
        assert!(stopped.await.unwrap());
        std::mem::take(&mut *lock(&asked))
    });
    assert_eq!(asked, [None]);
}

#[test]
fn finds_the_account_of_a_conversation_as_the_original() {
    each_case("conversation-account", |case| {
        let records: Vec<(Option<String>, Option<String>)> = case.argument(0);
        let talk: Option<String> = case.argument(1);
        let records = records
            .iter()
            .map(|(talk, account)| (talk.as_deref(), account.as_deref()));
        let ran_on = conversation_account_of(records, talk.as_deref(), case.argument(2));
        case.assert_returns(&ran_on.map_or(json!("none"), |account| json!({ "account": account })));
    });
    each_case("resume-account-match", |case| {
        let ran_on: Option<String> = case.argument(0);
        let ran_on = (ran_on.as_deref() != Some("none")).then_some(ran_on.as_deref());
        let resolved: Option<Value> = case.argument(1);
        let resolved = resolved.map(|account| ResolvedAccount {
            id: text(&account, "id"),
            agent: "claude".to_owned(),
            kind: serde_json::from_value(account["kind"].clone()).unwrap(),
            env: Environment::new(),
        });
        case.assert_returns(&resume_account_match(ran_on, resolved.as_ref()));
    });
}

#[test]
fn adds_no_account_when_its_folder_cannot_be_made() {
    let disk = Arc::new(FakeDisk::default());
    let folder = "/config/accounts/claude/2";
    disk.fail("write", folder, ErrorKind::PermissionDenied);
    let steps = vec![json!({ "call": "createFolderAccount", "values": ["claude"] })];
    let steady = replay(run(disk, "DELETE FROM agent_accounts;", &json!({}), steps));
    assert!(steady[0]["answers"][0][1]["failed"].is_string());
    let rows = steady[0]["rows"].as_array().unwrap();
    assert!(rows.iter().all(|row| row["kind"] == "default"));
}

#[test]
fn starts_no_session_on_a_file_of_keys_of_an_agent_that_signs_in_to_folders() {
    let sql = "INSERT INTO agent_accounts (id, agent, kind, key_file_path, status, position, created_at) \
               VALUES ('k', 'claude', 'key-file', '/keys/claude.env', 'ok', 1, 't');";
    let start = json!({ "config": { "orderMode": "manual", "autoSwitchAtLimit": true } });
    let steps = vec![json!({ "call": "resolveForSpawn", "values": ["claude", "k"] })];
    let steady = replay(run(Arc::new(FakeDisk::default()), sql, &start, steps));
    let resolved = &steady[0]["answers"][0][1];
    assert_eq!(
        (&resolved["kind"], &resolved["env"]),
        (&json!("default"), &json!({}))
    );
}

#[test]
fn asks_no_cli_who_a_file_of_keys_is_signed_in_as() {
    let sql = "INSERT INTO agent_accounts (id, agent, kind, key_file_path, status, position, created_at) \
               VALUES ('k', 'claude', 'key-file', '/keys/claude.env', 'ok', 1, 't'); \
               INSERT INTO agent_accounts (id, agent, kind, status, position, created_at) \
               VALUES ('own', 'keys', 'default', 'ok', 1, 't');";
    let steps = vec![
        json!({ "call": "refreshIdentity", "values": ["k"] }),
        json!({ "call": "checkHomeIdentity", "values": ["own"] }),
    ];
    let steady = replay(run(Arc::new(FakeDisk::default()), sql, &json!({}), steps));
    for step in &steady {
        assert_eq!((&step["told"], &step["rows"]), (&json!([]), &json!([])));
    }
}

/// Keeps the message of each line of the log.
#[derive(Clone, Default)]
pub struct Log(pub Arc<Mutex<Vec<String>>>);

struct Message<'a>(&'a mut String);

impl tracing::field::Visit for Message<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl tracing::Subscriber for Log {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.target().starts_with("kangentic_accounts")
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = String::new();
        event.record(&mut Message(&mut line));
        lock(&self.0).push(line);
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}

#[test]
fn says_in_the_log_that_an_account_signed_out_and_why_its_usage_is_not_read() {
    let log = Log::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening = tracing::subscriber::set_default(log.clone());
    let sql = "INSERT INTO agent_accounts (id, agent, kind, folder_path, status, position, created_at) \
               VALUES ('two', 'claude', 'folder', '/config/accounts/claude/two', 'ok', 1, 't');";
    let steps = vec![
        json!({ "call": "refreshIdentity", "values": ["two"] }),
        json!({ "call": "refreshUsage", "values": ["two"] }),
    ];
    replay(run(Arc::new(FakeDisk::default()), sql, &json!({}), steps));
    let lines = lock(&log.0);
    for line in [
        "[ACCOUNTS] A folder account of claude is now signed-out",
        "[ACCOUNTS] Usage read skipped: a folder account is signed-out",
    ] {
        assert!(lines.iter().any(|one| one == line), "{line}: {lines:?}");
    }
}

/// The picks are read after the accounts, so only that read fails here.
#[test]
fn fails_the_list_when_the_picks_cannot_be_read() {
    let sql = "INSERT INTO agent_accounts (id, agent, kind, folder_path, status, position, created_at) \
               VALUES ('two', 'claude', 'folder', '/config/accounts/claude/two', 'ok', 1, 't'); \
               ALTER TABLE agent_accounts RENAME COLUMN picked_at TO gone;";
    let start = json!({
        "listed": [{ "agent": "claude", "unsupportedTarget": false }],
        "answersAtOnce": true,
    });
    replay(async {
        let host = host(Arc::new(FakeDisk::default()), sql, &start);
        let shown = Arc::new(Shown::default());
        let service = AccountService::new(
            Arc::new(host),
            Arc::new(AccountReports::new(shown.clone(), shown, Platform::Linux)),
            Platform::Linux,
            "/config".to_owned(),
            Handle::current(),
        );
        assert!(service.list_for_tab().await.is_err());
    });
}
