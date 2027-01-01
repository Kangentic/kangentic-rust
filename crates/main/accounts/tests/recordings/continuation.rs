//! The recordings of `fixtures/record/continuation.ts` and `fixtures/newer/continuation.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_accounts::moves::continuation::{
    AccountContinuation, AccountContinuationHost, CONTINUE_PROMPT, LimitedSession, NotMoved,
    UsageFreshness,
};
use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;
use kangentic_shared_types::{
    AgentAccount, AgentAccountContinuationReason, AgentAccountsConfig, Number,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::script::{Outside, Sent, assign, replay, settle, text};
use crate::{NOW_SECONDS, each_case, lock};

type Live = IndexMap<String, Option<LimitedSession>>;

struct Facts {
    accounts: Vec<Value>,
    hidden: Vec<AgentAccount>,
    live: Live,
    fresh: HashMap<String, f64>,
    auto_switch: bool,
    continues: bool,
}

struct World {
    outside: Arc<Outside>,
    facts: Arc<Mutex<Facts>>,
    stays: bool,
    opening_prompt: Option<String>,
}

fn weekly(used: f64) -> Value {
    json!([{
        "id": "seven-day",
        "label": "7d weekly",
        "iconKind": "period",
        "usedPercentage": used,
        "resetsAt": NOW_SECONDS.get() + 3600.0,
        "windowDurationSeconds": 604_800,
    }])
}

impl AccountContinuationHost for World {
    fn read_config(&self) -> AgentAccountsConfig {
        let auto_switch = lock(&self.facts).auto_switch;
        serde_json::from_value(json!({ "orderMode": "manual", "autoSwitchAtLimit": auto_switch }))
            .unwrap()
    }

    fn find_task_session(&self, session_id: &str) -> Option<LimitedSession> {
        lock(&self.facts).live.get(session_id).cloned().flatten()
    }

    fn can_continue(&self, _: &str) -> bool {
        !self.stays
    }

    fn is_usage_limit_failure(&self, _: &str, detail: &str) -> bool {
        detail.contains("limit")
    }

    fn is_plan_refusal(&self, _: &str, detail: &str) -> bool {
        detail.contains("refused")
    }

    fn mark_refused(&self, session: &LimitedSession, detail: &str) -> Result<(), AnyError> {
        self.outside
            .now(json!(["markRefused", session.account_id, detail]))
    }

    fn notify_refused_waiting(&self, session: &LimitedSession) {
        self.outside
            .tell(json!(["refusedWaiting", session.session_id]));
    }

    fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError> {
        self.outside.now(json!(["ordered", agent]))?;
        Ok(serde_json::from_value(json!(lock(&self.facts).accounts)).unwrap())
    }

    fn account_by_id(&self, account_id: &str) -> Result<Option<AgentAccount>, AnyError> {
        let facts = lock(&self.facts);
        Ok(facts
            .hidden
            .iter()
            .find(|account| account.id == account_id)
            .cloned())
    }

    fn read_usage_now(
        &self,
        account_id: &str,
        freshness: UsageFreshness,
    ) -> Later<Result<(), AnyError>> {
        let (facts, id) = (Arc::clone(&self.facts), account_id.to_owned());
        self.outside
            .later(json!(["readUsageNow", account_id, freshness]), move || {
                let mut facts = lock(&facts);
                let fresh = facts.fresh.get(&id).copied();
                let row = facts
                    .accounts
                    .iter_mut()
                    .find(|account| account["id"] == id);
                if let Some((row, fresh)) = row.zip(fresh) {
                    row["lastUsage"] = weekly(fresh);
                }
            })
    }

    fn opening_prompt(&self, _: &LimitedSession) -> Option<String> {
        self.opening_prompt.clone()
    }

    fn continue_on(
        &self,
        session: LimitedSession,
        account_id: String,
        prompt: Option<String>,
    ) -> Later<Result<bool, AnyError>> {
        let facts = Arc::clone(&self.facts);
        let told = json!([
            "continueOn",
            session.session_id,
            session.account_id,
            account_id,
            prompt
        ]);
        self.outside.later(told, move || {
            let mut facts = lock(&facts);
            let continues = facts.continues;
            if continues && let Some(Some(live)) = facts.live.get_mut(&session.session_id) {
                live.account_id = account_id;
            }
            continues
        })
    }

    fn notify_switched(
        &self,
        session: &LimitedSession,
        account: &AgentAccount,
        reason: AgentAccountContinuationReason,
    ) {
        self.outside
            .tell(json!(["switched", session.session_id, account.id, reason]));
    }

    fn notify_all_full(&self, agent: &str, first_free: Option<(&AgentAccount, Number)>) {
        let (account_id, resets_at) = first_free
            .map(|(account, resets_at)| (&account.id, resets_at))
            .unzip();
        self.outside
            .tell(json!(["allFull", agent, account_id, resets_at]));
    }

    fn on_waiting(&self, session: &LimitedSession) {
        self.outside.tell(json!(["waiting", session.session_id]));
    }

    fn log_not_moved(&self, session: &LimitedSession, outcome: NotMoved, reason: &str) {
        let (id, account_id) = (&session.session_id, &session.account_id);
        self.outside
            .tell(json!(["logNotMoved", id, account_id, outcome, reason]));
    }

    fn now_seconds(&self) -> Number {
        NOW_SECONDS
    }
}

fn live_of(value: &Value) -> Live {
    let session_of = |value: &Value| LimitedSession {
        session_id: text(value, "sessionId"),
        task_id: text(value, "taskId"),
        project_id: text(value, "projectId"),
        agent: text(value, "agent"),
        account_id: text(value, "accountId"),
        resuming: value["resuming"] == json!(true),
    };
    let live = value.as_object().unwrap().iter();
    live.map(|(id, value)| (id.clone(), (!value.is_null()).then(|| session_of(value))))
        .collect()
}

async fn run(setup: &Value, steps: &[Value]) -> Vec<Value> {
    let outside = Arc::new(Outside::default());
    let hidden = setup.get("hidden").cloned().unwrap_or_else(|| json!([]));
    let facts = Arc::new(Mutex::new(Facts {
        accounts: setup["accounts"].as_array().unwrap().clone(),
        hidden: serde_json::from_value(hidden).unwrap(),
        live: live_of(&setup["live"]),
        fresh: HashMap::new(),
        auto_switch: true,
        continues: true,
    }));
    let opening_prompt = setup
        .get("openingPrompt")
        .map_or(Some("Read the handoff."), Value::as_str);
    let world = World {
        outside: Arc::clone(&outside),
        facts: Arc::clone(&facts),
        stays: setup["stays"] == json!(true),
        opening_prompt: opening_prompt.map(str::to_owned),
    };
    let sent = Arc::new(Sent::default());
    let continuation =
        AccountContinuation::new(Arc::new(world), sent.reports_into(), Handle::current());
    let of = |is: &dyn Fn(&str) -> bool| {
        let live = lock(&facts).live.keys().cloned().collect::<Vec<String>>();
        json!(
            live.into_iter()
                .filter(|id| is(id))
                .collect::<Vec<String>>()
        )
    };
    let handling = || of(&|id| continuation.is_handling(id));
    let mut steady = Vec::new();
    for step in steps {
        if let Some(session_id) = step["failed"].as_str() {
            let asked = continuation.on_turn_failure(session_id, &text(step, "detail"));
            outside.answer(Ok::<_, AnyError>(async move { Ok(json!(asked.await)) }));
        } else if let Some(session_id) = step["started"].as_str() {
            let asked = continuation.on_session_started(session_id);
            outside.answer(Ok::<_, AnyError>(async move { Ok(json!(asked.await)) }));
        } else if step.get("recheck").is_some() {
            let asked = continuation.recheck();
            outside.answer(Ok(async move { asked.await.map(|()| Value::Null) }));
        } else if let Some(session_id) = step["answered"].as_str() {
            continuation.note_answered(session_id);
        } else if let Some(session_id) = step["forget"].as_str() {
            continuation.forget_session(session_id);
        } else if let Some(live) = step.get("live") {
            lock(&facts).live.extend(live_of(live));
        } else if let Some(fresh) = step.get("fresh") {
            lock(&facts).fresh = serde_json::from_value(fresh.clone()).unwrap();
        } else if let Some(account_id) = step["account"].as_str() {
            let mut facts = lock(&facts);
            let row = facts
                .accounts
                .iter_mut()
                .find(|row| row["id"] == account_id);
            assign(row.unwrap(), &step["is"]);
        } else if let Some(account_id) = step["removed"].as_str() {
            lock(&facts).accounts.retain(|row| row["id"] != account_id);
        } else if let Some(auto_switch) = step["autoSwitch"].as_bool() {
            lock(&facts).auto_switch = auto_switch;
        } else if let Some(continues) = step["continues"].as_bool() {
            lock(&facts).continues = continues;
        } else {
            assert!(outside.step(step), "an unknown step: {step}");
        }
        let at_once = handling();
        settle().await;
        let mut taken = outside.take();
        taken.insert("handling".to_owned(), at_once);
        taken.insert("handlingAfter".to_owned(), handling());
        let at_limit = of(&|id| continuation.is_waiting_at_limit(id));
        taken.insert("atLimit".to_owned(), at_limit);
        steady.push(Value::Object(taken));
    }
    steady.push(json!({ "reported": sent.stages() }));
    steady
}

#[test]
fn continues_sessions_as_the_original() {
    each_case("newer/account-continuation", |case| {
        let steps = case.argument::<Vec<Value>>(1);
        case.assert_returns(&replay(run(&case.argument(0), &steps)));
    });
    each_case("continue-prompt", |case| {
        case.assert_returns(&CONTINUE_PROMPT)
    });
}
