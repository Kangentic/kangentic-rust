//! The recordings of `fixtures/record/usage.ts` and `fixtures/newer/usage.ts`, and the cases of `tests/unit/account-usage-refresher.test.ts` that
//! say what is reported.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_accounts::usage::{
    AccountUsageHost, AccountUsageRefresher, READ_BEFORE_RANKING_TIMEOUT, STARTUP_DELAY,
    USAGE_FRESH, USAGE_REFRESH_INTERVAL, USAGE_STALE_FOR_RANKING, UsageRefreshScope,
    needs_read_before_ranking,
};
use kangentic_agent_launch::accounts::{AnyError, PlanCheckError, PlanCheckFailure};
use kangentic_config::outside::Later;
use kangentic_shared_types::{AgentAccount, Number};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::script::{Outside, Sent, assign, replay, settle, wait};
use crate::service::Log;
use crate::{NOW_SECONDS, each_case, lock};

struct Facts {
    accounts: Vec<Value>,
    now_ms: i64,
    settled: usize,
}

struct World {
    outside: Arc<Outside>,
    facts: Arc<Mutex<Facts>>,
}

fn rows(accounts: &[Value]) -> Vec<AgentAccount> {
    serde_json::from_value(json!(accounts)).unwrap()
}

impl AccountUsageHost for World {
    fn list_accounts(&self) -> Result<Vec<AgentAccount>, AnyError> {
        let facts = lock(&self.facts);
        if facts.accounts.is_empty() {
            return Err("listAccounts failed".into());
        }
        Ok(rows(&facts.accounts))
    }

    fn refresh_usage(&self, account_id: &str) -> Later<Result<(), AnyError>> {
        let (facts, id) = (Arc::clone(&self.facts), account_id.to_owned());
        self.outside
            .later(json!(["refreshUsage", account_id]), move || {
                let mut facts = lock(&facts);
                let now = Timestamp::from_millisecond(facts.now_ms).unwrap();
                if let Some(row) = facts.accounts.iter_mut().find(|row| row["id"] == id) {
                    row["lastUsageAt"] = json!(format!("{now:.3}"));
                }
            })
    }

    fn refresh_identity(&self, account_id: &str) -> Later<Result<(), AnyError>> {
        self.outside
            .later(json!(["refreshIdentity", account_id]), || ())
    }

    fn check_home_identity(&self, account_id: &str) -> Later<Result<(), AnyError>> {
        self.outside
            .later(json!(["checkHomeIdentity", account_id]), || ())
    }

    fn check_plan(&self, account_id: &str) -> Later<Result<(), AnyError>> {
        self.outside.later(json!(["checkPlan", account_id]), || ())
    }

    fn on_startup(&self) {
        self.outside.tell(json!(["onStartup"]));
    }

    fn startup_gate(&self) -> Later<()> {
        let gate = self.outside.later(json!(["startupGate"]), || ());
        Box::pin(async move { gate.await.unwrap() })
    }

    fn on_read_settled(&self) -> Result<(), AnyError> {
        lock(&self.facts).settled += 1;
        Ok(())
    }

    #[expect(clippy::cast_precision_loss, reason = "a time a double holds")]
    fn now_ms(&self) -> Number {
        Number::new(lock(&self.facts).now_ms as f64)
    }
}

fn scope(name: &str) -> UsageRefreshScope {
    match name {
        "startup" => UsageRefreshScope::Startup,
        "scheduled" => UsageRefreshScope::Scheduled,
        _ => UsageRefreshScope::Requested,
    }
}

#[expect(clippy::cast_possible_truncation, reason = "a whole number")]
async fn run(accounts: Vec<Value>, steps: &[Value]) -> Vec<Value> {
    let outside = Arc::new(Outside::default());
    let facts = Arc::new(Mutex::new(Facts {
        accounts,
        now_ms: NOW_SECONDS.get() as i64 * 1000,
        settled: 0,
    }));
    let world = World {
        outside: Arc::clone(&outside),
        facts: Arc::clone(&facts),
    };
    let refresher = AccountUsageRefresher::new(Arc::new(world), None, Handle::current());
    let mut steady = Vec::new();
    for step in steps {
        if step.get("start").is_some() {
            refresher.start();
        } else if step.get("dispose").is_some() {
            refresher.dispose();
        } else if let Some(name) = step["refreshAll"].as_str() {
            let asked = refresher.refresh_all(scope(name));
            outside.answer(Ok(async move { asked.await.map(|()| Value::Null) }));
        } else if let Some(account_id) = step["refresh"].as_str() {
            let asked = refresher.refresh_account(account_id, step["force"] == json!(true));
            outside.answer(Ok::<_, AnyError>(async move {
                asked.await;
                Ok(Value::Null)
            }));
        } else if let Some(account_id) = step["share"].as_str() {
            let asked = refresher.read_shared(account_id);
            outside.answer(Ok::<_, AnyError>(async move {
                asked.await;
                Ok(Value::Null)
            }));
        } else if let Some(account_id) = step["checkHome"].as_str() {
            let asked = refresher.check_home(account_id);
            outside.answer(Ok::<_, AnyError>(async move {
                asked.await;
                Ok(Value::Null)
            }));
        } else if let Some(names) = step["rank"].as_array() {
            let mut ranked = rows(&lock(&facts).accounts);
            ranked.retain(|account| names.contains(&json!(account.id)));
            let timeout = step["timeoutMs"].as_u64();
            let timeout = timeout.map_or(READ_BEFORE_RANKING_TIMEOUT, Duration::from_millis);
            let asked = refresher.read_before_ranking(&ranked, timeout);
            outside.answer(Ok::<_, AnyError>(async move {
                asked.await;
                Ok(Value::Null)
            }));
        } else if let Some(account_id) = step["account"].as_str() {
            let mut facts = lock(&facts);
            let row = facts
                .accounts
                .iter_mut()
                .find(|row| row["id"] == account_id);
            assign(row.unwrap(), &step["is"]);
        } else if step.get("removeAll").is_some() {
            lock(&facts).accounts.clear();
        } else if let Some(total) = step["wait"].as_u64() {
            let pass = || lock(&facts).now_ms += 5000;
            wait(Duration::from_secs(total), Duration::from_secs(5), pass).await;
        } else {
            assert!(outside.step(step), "an unknown step: {step}");
        }
        settle().await;
        let mut taken = outside.take();
        let settled = std::mem::take(&mut lock(&facts).settled);
        taken.insert("settled".to_owned(), json!(settled));
        steady.push(Value::Object(taken));
    }
    steady
}

#[test]
fn reads_the_usage_as_the_original() {
    each_case("newer/account-usage-refresher", |case| {
        let steps = case.argument::<Vec<Value>>(1);
        case.assert_returns(&replay(run(case.argument(0), &steps)));
    });
    each_case("needs-read-before-ranking", |case| {
        case.assert_returns(&needs_read_before_ranking(
            &case.argument(0),
            case.argument(1),
        ));
    });
    each_case("account-usage-times", |case| {
        let times = [
            USAGE_REFRESH_INTERVAL,
            USAGE_FRESH,
            USAGE_STALE_FOR_RANKING,
            READ_BEFORE_RANKING_TIMEOUT,
            STARTUP_DELAY,
        ];
        case.assert_returns(&times.map(|time| time.as_millis()));
    });
}

/// A host whose every call fails.
struct Broken {
    accounts: Vec<AgentAccount>,
    no_plan_answer: bool,
}

impl AccountUsageHost for Broken {
    fn list_accounts(&self) -> Result<Vec<AgentAccount>, AnyError> {
        Ok(self.accounts.clone())
    }

    fn refresh_usage(&self, _: &str) -> Later<Result<(), AnyError>> {
        Box::pin(async { Err("usage".into()) })
    }

    fn refresh_identity(&self, _: &str) -> Later<Result<(), AnyError>> {
        Box::pin(async { Err("sign-in".into()) })
    }

    fn check_home_identity(&self, _: &str) -> Later<Result<(), AnyError>> {
        Box::pin(async { Err("home".into()) })
    }

    fn check_plan(&self, _: &str) -> Later<Result<(), AnyError>> {
        let error = if self.no_plan_answer {
            PlanCheckFailure::NoAnswer(PlanCheckError { cause: None })
        } else {
            PlanCheckFailure::Other("plan".into())
        };
        Box::pin(async { Err(error.into()) })
    }

    fn on_startup(&self) {}

    fn startup_gate(&self) -> Later<()> {
        Box::pin(async {})
    }

    fn on_read_settled(&self) -> Result<(), AnyError> {
        Err("follow".into())
    }

    fn now_ms(&self) -> Number {
        Number::new(NOW_SECONDS.get() * 1000.0)
    }
}

/// The stages of what one pass reports.
fn reported(scope: UsageRefreshScope, more: &Value, no_plan_answer: bool) -> Vec<String> {
    let mut row = json!({
        "id": "one", "agent": "claude", "kind": "folder", "folderPath": "/accounts/one", "keyFilePath": null,
        "keyNames": [], "email": null, "orgId": null, "plan": null, "status": "ok", "position": 1,
        "historyPrivate": false, "lastUsage": null, "lastUsageAt": null, "absentWindowIds": [],
        "refusedAt": null, "refusalText": null, "createdAt": "2026-01-01T00:00:00.000Z",
    });
    assign(&mut row, more);
    let host = Broken {
        accounts: rows(&[row]),
        no_plan_answer,
    };
    let sent = Arc::new(Sent::default());
    replay(async {
        let refresher = AccountUsageRefresher::new(
            Arc::new(host),
            Some(sent.reports_into()),
            Handle::current(),
        );
        refresher.refresh_all(scope).await.unwrap();
    });
    sent.stages()
}

#[test]
fn reports_each_read_that_fails_under_its_stage() {
    // A stage is reported once a run, though more than one read of this pass settles.
    assert_eq!(
        reported(UsageRefreshScope::Requested, &json!({}), false),
        ["usage_read", "follow_order"]
    );
    let hidden = json!({ "hiddenAt": "2026-01-01T00:00:00.000Z" });
    assert_eq!(
        reported(UsageRefreshScope::Scheduled, &hidden, false),
        ["sign_in_read", "follow_order"]
    );
    let refused = json!({ "refusedAt": "2026-01-01T00:00:00.000Z" });
    assert_eq!(
        reported(UsageRefreshScope::Scheduled, &refused, false),
        ["plan_check", "follow_order"]
    );
    // A check turn that gave no answer is no defect.
    assert_eq!(
        reported(UsageRefreshScope::Scheduled, &refused, true),
        ["follow_order"]
    );
}

fn alone() -> Value {
    json!({
        "id": "one", "agent": "claude", "kind": "folder", "folderPath": "/accounts/one", "keyFilePath": null,
        "keyNames": [], "email": null, "orgId": null, "plan": null, "status": "ok", "position": 1,
        "historyPrivate": false, "lastUsage": null, "lastUsageAt": null, "absentWindowIds": [],
        "refusedAt": null, "refusalText": null, "createdAt": "2026-01-01T00:00:00.000Z",
    })
}

/// How often the steps asked the host for this.
fn asked(steady: &[Value], name: &str) -> usize {
    let told = steady
        .iter()
        .flat_map(|step| step["told"].as_array().unwrap());
    told.filter(|told| told[0] == name).count()
}

#[test]
fn looks_at_a_home_once_for_all_who_ask_while_a_look_waits() {
    let look = json!({ "checkHome": "one" });
    let release = json!({ "release": "checkHomeIdentity" });
    let steps = [
        json!({ "hold": "checkHomeIdentity" }),
        look.clone(),
        // The first look runs by now, so this one waits and the last joins it.
        look.clone(),
        look,
        release.clone(),
        release.clone(),
        release,
    ];
    let steady = replay(run(vec![alone()], &steps));
    assert_eq!(asked(&steady, "checkHomeIdentity"), 2);
}

/// The accounts are gone by then, so a look at them would fail the pass.
#[test]
fn ends_a_pass_without_a_look_at_the_accounts_when_it_was_disposed_meanwhile() {
    let steps = [
        json!({ "hold": "refreshUsage" }),
        json!({ "refreshAll": "requested" }),
        json!({ "dispose": true }),
        json!({ "removeAll": true }),
        json!({ "release": "refreshUsage" }),
    ];
    let steady = replay(run(vec![alone()], &steps));
    assert_eq!(steady[4]["answers"], json!([[0, null]]));
}

#[test]
fn says_in_the_log_that_a_scheduled_pass_could_not_read_the_accounts() {
    let log = Log::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening = tracing::subscriber::set_default(log.clone());
    let steps = [
        json!({ "removeAll": true }),
        json!({ "start": true }),
        json!({ "wait": 30 }),
    ];
    replay(run(vec![alone()], &steps));
    let lines = lock(&log.0);
    let line = "[ACCOUNTS] A pass over the accounts failed: listAccounts failed";
    assert!(lines.iter().any(|one| one == line), "{lines:?}");
}
