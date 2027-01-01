//! More than one Claude account. What asks the CLI is not recorded, because the original starts it. Those cases are the
//! ones of `claude-account-reads.test.ts` and `claude-accounts.test.ts`.

use std::error::Error;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexSet;
use jiff::tz::TimeZone;
use kangentic_agent_claude::claude::accounts::*;
use kangentic_agent_claude::claude::launch::claude_json_lock::ClaudeJsonLock;
use kangentic_agent_claude::claude::launch::safe_mode::ClaudeCliVersions;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecFailure, ExecFailureKind, HostExecRequest,
};
use kangentic_agent_launch::accounts::{
    AccountIdentity, ConversationCarryInput, DeriveContext, EmptyUsageReadReason,
    FolderAccountSupport, HardlinkHolds, HomeIdentity, IdentifyError, IdentityReadError,
    IdentityReadReason, IdleUsageReading, PlanCheck, PlanCheckError, PlanCheckFailure, SharedEntry,
    SharedHow, UsageReadError,
};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::Number;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::claude_cli::claude_cli;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::outside::{Answer, Runs, Warnings};
use crate::{Computer, Step, each_case};

type Record = Map<String, Value>;

fn words(case: &Case, index: usize) -> IndexSet<String> {
    case.argument(index)
}

#[test]
fn an_account_takes_what_the_home_has() {
    each_case("account-state", |case| {
        let mut context = DeriveContext {
            removed_from_home: words(case, 2),
            ..DeriveContext::default()
        };
        let (source, current): (Record, Record) = (case.argument(0), case.argument(1));
        let next = derive_claude_account_state(&source, &current, &mut context);
        case.assert_returns(&json!([next, context.discarded_parts]));
    });
    each_case("account-settings", |case| {
        let context = DeriveContext {
            account_own_parts: words(case, 2),
            ..DeriveContext::default()
        };
        let (source, current): (Record, Record) = (case.argument(0), case.argument(1));
        case.assert_returns(&derive_claude_settings(&source, &current, &context));
    });
}

#[test]
fn names_what_a_user_sets() {
    each_case("user-config-parts", |case| {
        case.assert_returns(&claude_user_config_parts(&case.argument(0)));
    });
    each_case("settings-parts", |case| {
        case.assert_returns(&claude_settings_parts(&case.argument(0)));
    });
    each_case("settings-text", |case| {
        case.assert_returns(&parse_settings_text(&case.argument::<String>(0)));
    });
}

fn login_json(login: Option<HomeIdentity>) -> Value {
    login.map_or(
        Value::Null,
        |login| json!({ "email": login.email, "orgId": login.org_id }),
    )
}

#[test]
fn reads_who_is_signed_in() {
    each_case("auth-status", |case| {
        let identity = parse_claude_auth_status(&case.argument::<String>(0));
        case.assert_returns(&identity.map(|identity| {
            json!({
                "signedIn": identity.signed_in,
                "email": identity.email,
                "orgId": identity.org_id.unwrap(),
                "plan": identity.plan,
                "hasSubscription": identity.has_subscription,
            })
        }));
    });
    each_case("state-login", |case| {
        let state: Value = case.argument(0);
        case.assert_returns(&json!([
            login_json(claude_state_login(&state)),
            claude_plan_display_name(&state)
        ]));
    });
}

#[test]
fn reads_the_usage_claude_keeps() {
    let check = |case: &Case, zone: &TimeZone| {
        let max_age_ms = case
            .raw_argument(1)
            .map_or(IDLE_USAGE_MAX_AGE_MS, |_| case.argument(1));
        let read = read_claude_cached_usage(&case.argument(0), RECORDED_AT_MS, max_age_ms, zone);
        case.assert_returns(&match read {
            Ok(reading) => {
                json!({ "windows": reading.windows, "absentWindowIds": reading.absent_window_ids })
            }
            Err(UsageReadError::Empty(empty)) => {
                json!({ "empty": empty.reason, "cacheAge": empty.cache_age })
            }
            Err(UsageReadError::Unreadable(unreadable)) => json!({ "unreadable": unreadable.keys }),
            Err(UsageReadError::Other(error)) => unreachable!("{error}"),
        });
    };
    each_case("cached-usage", |case| check(case, &TimeZone::UTC));
    let new_york = TimeZone::get("America/New_York").unwrap();
    each_case("cached-usage-zone", |case| check(case, &new_york));
}

#[test]
fn reads_whether_claude_takes_the_plan() {
    each_case("plan-refusal", |case| {
        case.assert_returns(&is_claude_plan_refusal(&case.argument::<String>(0)));
    });
    each_case("plan-check", |case| {
        let check = parse_claude_plan_check(&case.argument::<String>(0));
        case.assert_returns(&check.map(|check| match check {
            PlanCheck::Answered => json!({ "outcome": "answered" }),
            PlanCheck::Refused { text } => json!({ "outcome": "refused", "text": text }),
        }));
    });
}

const CLI: &str = "/usr/bin/claude";
const HOME: &str = "/accounts/2";
const STATE: &str = "/accounts/2/.claude.json";

/// The accounts of a made-up computer, and what they asked of it.
struct Accounts {
    support: FolderAccountSupport,
    computer: Computer,
    versions: Arc<ClaudeCliVersions>,
    runs: Runs,
    /// The files that were read as the app's own writer has to know.
    tracked: Arc<Mutex<Vec<String>>>,
}

impl Accounts {
    fn on(
        computer: Computer,
        answer: impl Fn(&HostExecRequest) -> Answer + Send + Sync + 'static,
    ) -> Self {
        let machine = computer.machine.clone();
        let (cli, runs) = claude_cli(machine.platform, Environment::default(), answer);
        let versions = Arc::new(ClaudeCliVersions::default());
        let tracked = Arc::<Mutex<Vec<String>>>::default();
        let (disk, seen) = (Arc::clone(&computer.disk), Arc::clone(&tracked));
        let read = move |path: &str| {
            seen.lock().unwrap().push(path.to_owned());
            disk.read_text(path)
        };
        let disk = Arc::clone(&computer.disk);
        let accounts = Arc::new(ClaudeAccounts::new(
            machine.clone(),
            Arc::new(cli),
            Arc::clone(&versions),
            ClaudeJsonLock::new(machine),
            Arc::new(read),
            Arc::new(move |from: &str, to: &str| disk.rename(from, to)),
        ));
        Self {
            support: accounts.support(),
            computer,
            versions,
            runs,
            tracked,
        }
    }

    fn answering(answer: impl Fn(&HostExecRequest) -> Answer + Send + Sync + 'static) -> Self {
        Self::on(Computer::with(FakeDisk::default(), Platform::Linux), answer)
    }

    fn with_state(self, state: &Value) -> Self {
        self.computer.disk.put(STATE, state.to_string());
        self
    }

    fn silent(computer: Computer) -> Self {
        Self::on(computer, |_| Answer::prints(""))
    }

    async fn identify(&self) -> Result<AccountIdentity, IdentityReadError> {
        match (self.support.identify)(CLI, Some(HOME)).await {
            Ok(identity) => Ok(identity),
            Err(IdentifyError::NoAnswer(error)) => Err(error),
            Err(IdentifyError::Other(error)) => unreachable!("{error}"),
        }
    }

    async fn usage(&self) -> Result<IdleUsageReading, UsageReadError> {
        let read = self.support.read_idle_usage.as_ref().unwrap();
        read(CLI, Some(HOME)).await.map(Option::unwrap)
    }

    async fn check(&self) -> Result<PlanCheck, PlanCheckError> {
        match (self.support.check_plan.as_ref().unwrap())(CLI, Some(HOME)).await {
            Ok(check) => Ok(check),
            Err(PlanCheckFailure::NoAnswer(error)) => Err(error),
            Err(PlanCheckFailure::Other(error)) => unreachable!("{error}"),
        }
    }
}

/// A run that failed, as each case needs it.
fn failure(change: impl FnOnce(&mut ExecFailure)) -> ExecFailure {
    let mut failure = ExecFailure {
        message: "Command failed: claude\nat /accounts/2".to_owned(),
        code: None,
        exit_code: None,
        killed: false,
        signal: None,
        stdout: String::new(),
        stderr: String::new(),
        cmd: None,
    };
    change(&mut failure);
    failure
}

/// How each kind of failed run ends.
fn failed_runs() -> [(ExecFailure, ExecFailureKind, Option<i64>); 3] {
    let killed = failure(|failure| {
        failure.killed = true;
        failure.signal = Some("SIGTERM".to_owned());
        // A run that is out of time gave no answer, whatever it printed.
        failure.stdout = json!({ "loggedIn": false }).to_string();
    });
    let exited = failure(|failure| failure.exit_code = Some(2));
    let missing = failure(|failure| failure.code = Some("ENOENT".to_owned()));
    [
        (killed, ExecFailureKind::Timeout, None),
        (exited, ExecFailureKind::ExitCode, Some(2)),
        (missing, ExecFailureKind::SpawnError, None),
    ]
}

/// One line for each entry, as the recording has them.
fn entry_json(entry: &SharedEntry) -> Value {
    let name = &entry.name;
    match &entry.how {
        SharedHow::LinkDir {
            conversation_bearing,
            only_on,
        } => {
            assert!(only_on.is_none());
            json!([name, "link-dir", conversation_bearing])
        }
        SharedHow::HardlinkFile { holds } => {
            // The original says of a file that holds no conversations that it does not, and an account without the link
            // is marked all the same.
            assert_eq!(*holds, HardlinkHolds::PromptHistory);
            json!([name, "hardlink-file", false])
        }
        SharedHow::CopyFile(copy) => {
            assert!(!copy.required && copy.transform.is_none());
            json!([name, "copy-file", copy.report_replaced])
        }
        SharedHow::DeriveJson(derived) => {
            assert!(!derived.required && derived.user_parts.is_some());
            json!([
                name,
                "derive-json",
                derived.keep_account_parts,
                derived.write_source,
                derived.lock.is_some(),
                derived.parse.is_some(),
            ])
        }
        SharedHow::Text(_) => json!([name, "text"]),
        SharedHow::OwnDir => json!([name, "own-dir"]),
    }
}

#[test]
fn says_what_an_account_of_claude_is() {
    each_case("account-support", |case| {
        let support = Accounts::silent(Computer::of(case)).support;
        assert!(
            !support.login_is_interactive
                && !support.conversations_stay_on_account
                && !support.unproven
        );
        let limits = support.base.is_usage_limit_failure.unwrap();
        let is_limit =
            ["rate_limit", "a rate_limit b", "Rate limit", ""].map(|detail| limits(detail));
        let entries: Vec<Value> = support.shared_entries.iter().map(entry_json).collect();
        case.assert_returns(&json!({
            "kind": "folder",
            "accountEnv": (support.account_env)(HOME, "/home/dev/.claude"),
            "homeEnvVars": support.home_env_vars,
            "loginArgs": support.login_args,
            "loginEmailArgs": (support.login_email_args.unwrap())("dev@example.com"),
            "homeLoginsKeptApart": support.home_logins_kept_apart,
            "sharedEntries": entries,
            "usageWindows": support.base.usage_windows,
            "overridingCredentialEnvVars": support.base.overriding_credential_env_vars,
            "isUsageLimitFailure": is_limit,
        }));
        assert!((support.base.is_plan_refusal.unwrap())("billing_error"));
    });
}

#[test]
fn says_where_the_files_of_an_account_are() {
    for (fixture, platform) in [
        ("account-paths-linux", Platform::Linux),
        ("account-paths-win32", Platform::Windows),
        ("account-paths-darwin", Platform::MacOs),
    ] {
        each_case(fixture, |case| {
            let home: String = case.argument(0);
            let support = Accounts::silent(Computer::with(FakeDisk::default(), platform)).support;
            let mut paths = Vec::new();
            for entry in &support.shared_entries {
                if let SharedHow::DeriveJson(derived) = &entry.how
                    && let (Some(source), Some(target)) =
                        (&derived.source_path, &derived.target_path)
                {
                    paths.extend([source(&home), target(&home)]);
                }
            }
            paths.extend((support.login_files.unwrap())(Some(&home)));
            case.assert_returns(&paths);
        });
    }
    each_case("account-memory", |case| {
        let support = Accounts::silent(Computer::of(case)).support;
        let texts = support
            .shared_entries
            .iter()
            .filter_map(|entry| match &entry.how {
                SharedHow::Text(text) => Some(text(&case.argument::<String>(0))),
                _ => None,
            });
        case.assert_returns(&texts.collect::<Vec<_>>());
    });
}

#[tokio::test]
async fn the_first_account_is_the_home_the_user_has() {
    let environment = Environment::from([("CLAUDE_CONFIG_DIR".to_owned(), "/mine".to_owned())]);
    let computer = Computer::with_environment(FakeDisk::default(), Platform::Linux, environment);
    computer.disk.put(
        "/mine/.claude.json",
        json!({ "oauthAccount": { "planDisplayName": "Ultra" } }).to_string(),
    );
    let accounts = Accounts::on(computer, |_| {
        Answer::prints(json!({ "loggedIn": true, "planTier": "max" }).to_string())
    });
    let support = &accounts.support;
    assert_eq!((support.default_home)(), "/mine");
    assert_eq!(
        (support.builtin_home.as_ref().unwrap())(),
        "/home/dev/.claude"
    );
    let files = support.login_files.as_ref().unwrap();
    assert_eq!(files(None), ["/mine/.credentials.json"]);
    let identity = (support.identify)(CLI, None).await.unwrap();
    assert_eq!(identity.plan.as_deref(), Some("Ultra"));
    // The user's own login runs as in their own terminal.
    let run = &accounts.runs.all()[0];
    let home_of_the_run = run
        .options
        .env
        .as_ref()
        .and_then(|env| env.get("CLAUDE_CONFIG_DIR"));
    assert!(home_of_the_run.cloned() == std::env::var("CLAUDE_CONFIG_DIR").ok());
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LoginStep {
    Change(Step),
    Ask(#[expect(dead_code, reason = "it is always the same word")] String),
}

#[test]
fn reads_a_login_again_when_its_file_changed() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    each_case("account-logins", |case| {
        let accounts = Accounts::silent(Computer::of(case));
        let read = accounts.support.read_home_identity.as_ref().unwrap();
        let home: Option<String> = case.argument(0);
        let mut logins = Vec::new();
        for step in case.argument::<Vec<LoginStep>>(1) {
            match step {
                LoginStep::Change(step) => step.apply(&accounts.computer.disk),
                LoginStep::Ask(_) => {
                    logins.push(login_json(runtime.block_on(read(home.as_deref()))))
                }
            }
        }
        case.assert_returns(&logins);
        assert!(accounts.runs.lines().is_empty());
        assert!(!accounts.tracked.lock().unwrap().is_empty());
    });
}

#[tokio::test]
async fn a_signed_out_home_fails_and_still_answers() {
    let exited = failure(|failure| {
        failure.exit_code = Some(1);
        failure.stdout = json!({ "loggedIn": false }).to_string();
    });
    let accounts = Accounts::answering(move |_| Answer::ends(exited.clone()));
    assert!(!accounts.identify().await.unwrap().signed_in);
    assert!(accounts.tracked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_run_without_an_answer_says_how_it_ended() {
    for (failure, kind, exit_code) in failed_runs() {
        let accounts = Accounts::answering(move |_| Answer::ends(failure.clone()));
        let error = accounts.identify().await.unwrap_err();
        assert_eq!(error.reason, IdentityReadReason::RunFailed);
        let ended = error.run_failure.unwrap();
        assert_eq!((ended.kind, ended.exit_code), (kind, exit_code));
        assert!(
            error
                .source()
                .unwrap()
                .to_string()
                .starts_with("Command failed")
        );

        let Err(UsageReadError::Empty(error)) = accounts.usage().await else {
            panic!("{kind:?} read some usage");
        };
        assert_eq!(error.reason, EmptyUsageReadReason::RunFailed);
        let ended = error.run_failure.unwrap();
        assert_eq!((ended.kind, ended.exit_code), (kind, exit_code));
        assert!(error.source().is_some());

        assert!(accounts.check().await.unwrap_err().cause.is_some());
    }
}

#[tokio::test]
async fn an_answer_that_is_none_says_its_shape_alone() {
    for (output, shape, length) in [
        ("", "empty", "0"),
        (
            "Update available\n{\"loggedIn\":true,\"email\":\"dev@example.com\"}",
            "leading_text",
            "<100",
        ),
        (
            "{\"loggedIn\":true,\"email\":\"dev@example.com\"}\nUpdate available",
            "trailing_text",
            "<100",
        ),
        ("{\"status\":\"active\"}", "json_without_answer", "<100"),
        ("null", "json_without_answer", "<100"),
    ] {
        let accounts = Accounts::answering(move |_| Answer::prints(output));
        let error = accounts.identify().await.unwrap_err();
        assert_eq!(error.reason, IdentityReadReason::Unreadable);
        assert_eq!(
            json!(error.output),
            json!({ "shape": shape, "length": length })
        );
        let said = format!("{error:?} {error}");
        assert!(
            !said.contains("dev@example") && !said.contains("Update"),
            "{said}"
        );
    }
}

#[tokio::test]
async fn an_account_has_the_plan_name_its_file_keeps() {
    let status = json!({ "loggedIn": true, "authMethod": "claude.ai", "email": "dev@example.com", "planTier": "max_20x" });
    let accounts = Accounts::answering(move |_| Answer::prints(status.to_string()));
    let mut expected = AccountIdentity {
        signed_in: true,
        email: Some("dev@example.com".to_owned()),
        org_id: Some(None),
        plan: Some("Max 20x".to_owned()),
        has_subscription: Some(true),
    };
    assert_eq!(accounts.identify().await.unwrap(), expected);
    let accounts = accounts.with_state(&json!({ "oauthAccount": { "planDisplayName": "Ultra" } }));
    expected.plan = Some("Ultra".to_owned());
    assert_eq!(accounts.identify().await.unwrap(), expected);
    assert_eq!(*accounts.tracked.lock().unwrap(), [STATE, STATE]);
    assert_eq!(
        accounts.runs.lines()[0],
        r#"/usr/bin/claude ["auth", "status"]"#
    );
    let options = &accounts.runs.all()[0].options;
    assert_eq!(options.timeout, Some(Duration::from_secs(30)));
    assert_eq!(options.env.as_ref().unwrap()["CLAUDE_CONFIG_DIR"], HOME);
}

fn cached_usage(fetched_at_ms: i64, utilization: &Value) -> Value {
    json!({ "cachedUsageUtilization": { "fetchedAtMs": fetched_at_ms, "utilization": utilization } })
}

#[tokio::test]
async fn reads_the_usage_a_run_brought() {
    let week = json!({ "utilization": 1, "resets_at": "2026-11-19T00:00:00+00:00" });
    let usage = json!({ "seven_day": week, "five_hour": null });
    let accounts = Accounts::answering(|_| Answer::prints(""))
        .with_state(&cached_usage(RECORDED_AT_MS, &usage));
    let reading = accounts.usage().await.unwrap();
    let windows: Vec<&str> = reading
        .windows
        .iter()
        .map(|window| window.id.as_str())
        .collect();
    assert_eq!(windows, ["seven-day"]);
    assert_eq!(reading.absent_window_ids.unwrap(), ["five-hour"]);
    // When Claude read it, which tells an early reset from an old answer.
    assert_eq!(
        reading.fetched_at_ms,
        RECORDED_AT_MS.to_string().parse().ok().map(Number::new)
    );
    assert_eq!(*accounts.tracked.lock().unwrap(), [STATE]);
    assert_eq!(
        accounts.runs.lines(),
        [r#"/usr/bin/claude ["-p", "/usage", "--no-session-persistence", "--safe-mode"]"#]
    );
    let options = &accounts.runs.all()[0].options;
    assert_eq!(options.timeout, Some(Duration::from_secs(30)));
    assert_eq!(options.env.as_ref().unwrap()["CLAUDE_CONFIG_DIR"], HOME);
    // The run did not read it again.
    accounts.computer.clock.advance(60 * 60 * 1000);
    let Err(UsageReadError::Empty(stale)) = accounts.usage().await else {
        panic!("took an old answer");
    };
    assert_eq!(stale.reason, EmptyUsageReadReason::CacheStale);
}

#[tokio::test]
async fn a_state_that_cannot_be_read_has_a_reason_of_its_own() {
    let accounts = Accounts::answering(|_| Answer::prints(""));
    for text in [None, Some(r#"{"cachedUsageUtilization": {"fetchedAt"#)] {
        if let Some(text) = text {
            accounts.computer.disk.put(STATE, text);
        }
        let read = accounts.usage().await;
        assert!(
            matches!(&read, Err(UsageReadError::Empty(empty)) if empty.reason == EmptyUsageReadReason::StateUnreadable),
            "{read:?}"
        );
    }
}

#[tokio::test]
async fn an_old_claude_is_not_run() {
    let accounts = Accounts::answering(|_| Answer::prints(""));
    accounts.versions.note(CLI, Some("2.1.168"));
    let read = accounts.usage().await;
    assert!(
        matches!(&read, Err(UsageReadError::Empty(empty)) if empty.reason == EmptyUsageReadReason::CliTooOld),
        "{read:?}"
    );
    assert!(accounts.check().await.unwrap_err().cause.is_none());
    assert!(accounts.runs.lines().is_empty());
}

#[tokio::test]
async fn the_log_keeps_the_first_line_of_a_failed_run() {
    let warnings = Warnings::listen();
    let accounts = Accounts::answering(|_| Answer::ends(failure(|_| {})));
    assert!(accounts.usage().await.is_err());
    assert_eq!(
        warnings.all(),
        ["[ACCOUNTS] Claude usage run failed: Command failed: claude"]
    );
}

fn refused() -> String {
    let answer = json!({
        "type": "result",
        "is_error": true,
        "api_error_code": "oauth_not_allowed_for_organization",
        "result": "Your plan has lapsed.",
    });
    answer.to_string()
}

#[tokio::test]
async fn one_short_turn_tells_whether_claude_takes_the_account() {
    let answered = json!({ "type": "result", "is_error": false, "result": "Hello" });
    let accounts = Accounts::answering(move |_| Answer::prints(answered.to_string()));
    assert_eq!(accounts.check().await.unwrap(), PlanCheck::Answered);
    assert_eq!(
        accounts.runs.lines(),
        [
            r#"/usr/bin/claude ["-p", "hi", "--output-format", "json", "--no-session-persistence", "--safe-mode"]"#
        ]
    );
    let options = &accounts.runs.all()[0].options;
    assert_eq!(options.timeout, Some(Duration::from_secs(60)));
    assert_eq!(options.env.as_ref().unwrap()["CLAUDE_CONFIG_DIR"], HOME);

    let accounts = Accounts::answering(|_| {
        Answer::ends(failure(|failure| {
            failure.exit_code = Some(1);
            failure.stdout = refused();
        }))
    });
    let text = Some("Your plan has lapsed.".to_owned());
    assert_eq!(accounts.check().await.unwrap(), PlanCheck::Refused { text });

    let out_of_time = Accounts::answering(|_| {
        Answer::ends(failure(|failure| {
            failure.killed = true;
            failure.stdout = refused();
        }))
    });
    assert!(out_of_time.check().await.unwrap_err().cause.is_some());
    let no_answer = Accounts::answering(|_| Answer::prints("not json"));
    assert!(no_answer.check().await.unwrap_err().cause.is_none());
}

#[tokio::test]
async fn a_resume_on_another_home_brings_its_conversation() {
    const ID: &str = "8c4cb30b-352c-4d33-ba24-3c53324bfd49";
    let accounts = Accounts::answering(|_| Answer::prints(""));
    let disk = &accounts.computer.disk;
    disk.put(
        &format!("/home/dev/.claude/projects/-repo/{ID}.jsonl"),
        "{}\n",
    );
    let input = ConversationCarryInput {
        agent_session_id: ID.to_owned(),
        cwd: "/repo".to_owned(),
        default_home: "/mine".to_owned(),
        to_home: HOME.to_owned(),
        homes: vec!["/mine".to_owned(), HOME.to_owned()],
    };
    let carry = accounts.support.carry_conversation.as_ref().unwrap();
    carry(input.clone()).await.unwrap();
    let copied = format!("/mine/projects/-repo/{ID}.jsonl");
    assert!(disk.files().contains_key(&copied));
    disk.remove(&copied);
    disk.fail(
        "write",
        "/mine/projects/-repo",
        io::ErrorKind::PermissionDenied,
    );
    assert!(carry(input).await.is_err());
}

#[tokio::test]
async fn the_state_of_an_account_is_written_under_claudes_lock() {
    let accounts = Accounts::answering(|_| Answer::prints(""));
    accounts.computer.disk.put(STATE, "{}");
    let entries = &accounts.support.shared_entries;
    let lock = entries.iter().find_map(|entry| match &entry.how {
        SharedHow::DeriveJson(derived) => derived.lock.clone(),
        _ => None,
    });
    let disk = Arc::clone(&accounts.computer.disk);
    let is_locked = move || disk.stat("/accounts/2/.claude.json.lock").is_ok();
    let inside = is_locked.clone();
    let work = Box::pin(async move {
        assert!(inside());
        Ok(())
    });
    lock.unwrap()(STATE, work).await.unwrap();
    assert!(!is_locked());
}

#[tokio::test]
async fn a_login_that_could_not_be_read_is_read_again() {
    let state = json!({ "oauthAccount": { "emailAddress": "dev@example.com" } });
    let accounts = Accounts::answering(|_| Answer::prints("")).with_state(&state);
    let disk = &accounts.computer.disk;
    disk.fail_times("read", STATE, io::ErrorKind::PermissionDenied, 1);
    let read = accounts.support.read_home_identity.as_ref().unwrap();
    assert_eq!(read(Some(HOME)).await, None);
    let login = read(Some(HOME)).await.unwrap();
    assert_eq!(login.email, "dev@example.com");
}

#[test]
fn the_settings_of_an_account_keep_what_only_the_account_changed() {
    let support = Accounts::silent(Computer::with(FakeDisk::default(), Platform::Linux)).support;
    let settings = support
        .shared_entries
        .iter()
        .find(|entry| entry.name == "settings.json")
        .unwrap();
    let SharedHow::DeriveJson(derived) = &settings.how else {
        unreachable!("the settings are made from those of the home");
    };
    let record = |value: Value| serde_json::from_value::<Record>(value).unwrap();
    let source = record(json!({ "env": { "THEME": "dark" } }));
    let current = record(json!({ "env": { "THEME": "light", "MINE": "a" } }));
    let mut context = DeriveContext {
        account_own_parts: IndexSet::from(["env/MINE".to_owned()]),
        ..DeriveContext::default()
    };
    let next = (derived.derive)(&source, &current, &mut context);
    assert_eq!(
        next,
        record(json!({ "env": { "THEME": "dark", "MINE": "a" } }))
    );
}
