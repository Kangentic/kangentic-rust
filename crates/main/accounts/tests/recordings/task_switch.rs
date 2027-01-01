//! The recordings of `fixtures/record/task-switch.ts`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_accounts::moves::task_switch::{
    Listening, SessionToRestart, SwitchRefusal, SwitchableSession, TaskAccountSwitchHost,
    TaskAccountSwitchResult, TaskAccountSwitcher, switch_task_account,
};
use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;
use kangentic_shared_types::{AgentAccount, Number};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::script::{replay, settle};
use crate::{NOW_SECONDS, each_case, lock};

type Listener = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct World {
    accounts: Vec<AgentAccount>,
    hidden: Vec<AgentAccount>,
    agent: Option<String>,
    can_move: Option<bool>,
    live: Mutex<Option<SwitchableSession>>,
    failure: Mutex<Option<String>>,
    is_refused: Mutex<bool>,
    /// The kind of read that fails next.
    unread: Mutex<Option<String>>,
    told: Mutex<Vec<Value>>,
    listeners: Arc<Mutex<Vec<(usize, Listener)>>>,
}

struct Listens(usize, Arc<Mutex<Vec<(usize, Listener)>>>);

impl Drop for Listens {
    fn drop(&mut self) {
        lock(&self.1).retain(|(id, _)| *id != self.0);
    }
}

impl World {
    fn reading(&self, name: &str) -> Result<(), AnyError> {
        let failed = lock(&self.unread).take_if(|unread| unread == name);
        failed.map_or(Ok(()), |name| Err(format!("{name} failed").into()))
    }
}

impl TaskAccountSwitchHost for World {
    fn live_session(&self, _: &str) -> Option<SwitchableSession> {
        lock(&self.live).clone()
    }

    fn agent_of(&self, _: &str) -> Option<String> {
        self.agent.clone()
    }

    fn sessions_can_move(&self, _: &str) -> Option<bool> {
        self.can_move
    }

    fn ordered(&self, _: &str) -> Result<Vec<AgentAccount>, AnyError> {
        self.reading("ordered")?;
        Ok(self.accounts.clone())
    }

    fn account_by_id(&self, account_id: &str) -> Result<Option<AgentAccount>, AnyError> {
        self.reading("accountById")?;
        let mut hidden = self.hidden.iter();
        Ok(hidden.find(|account| account.id == account_id).cloned())
    }

    fn on_turn_ended(&self, listener: Box<dyn Fn(&str) + Send + Sync>) -> Listening {
        let mut listeners = lock(&self.listeners);
        let id = listeners.last().map_or(0, |(id, _)| id + 1);
        listeners.push((id, listener.into()));
        Box::new(Listens(id, Arc::clone(&self.listeners)))
    }

    fn restart_on(
        &self,
        session: SessionToRestart,
        account_id: String,
        prompt: String,
    ) -> Later<Result<bool, AnyError>> {
        lock(&self.told).push(json!({ "restart": {
            "sessionId": session.session_id,
            "taskId": session.task_id,
            "projectId": session.project_id,
            "accountId": account_id,
            "prompt": prompt,
        } }));
        if std::mem::take(&mut *lock(&self.is_refused)) {
            return Box::pin(async { Ok(false) });
        }
        let failure = lock(&self.failure).take();
        Box::pin(async move { failure.map_or(Ok(true), |message| Err(message.into())) })
    }

    fn report_failure(&self, error: AnyError) {
        lock(&self.told).push(json!({ "reported": error.to_string() }));
    }

    fn turn_end_bound(&self) -> Duration {
        Duration::from_secs(60)
    }

    fn now_seconds(&self) -> Number {
        NOW_SECONDS
    }
}

fn session_of(value: &Value) -> Option<SwitchableSession> {
    let text = |name: &str| value[name].as_str().map(str::to_owned);
    Some(SwitchableSession {
        id: text("id")?,
        project_id: text("projectId")?,
        account_id: text("accountId"),
    })
}

fn answer(result: &TaskAccountSwitchResult) -> Value {
    match result {
        TaskAccountSwitchResult::Switched {
            account_name,
            agent,
        } => {
            json!({ "ok": true, "accountName": account_name, "agent": agent })
        }
        TaskAccountSwitchResult::Refused {
            reason,
            runnable,
            current,
        } => {
            let mut refused = json!({
                "ok": false,
                "reason": reason.as_str(),
                "runnable": runnable,
                "current": current,
            });
            if let SwitchRefusal::Full { frees_at } = reason {
                refused["freesAt"] = json!(frees_at);
            }
            refused
        }
    }
}

async fn run(setup: &Value, steps: &[Value]) -> Vec<Value> {
    let or = |name: &str, default: Value| setup.get(name).cloned().unwrap_or(default);
    let live = or(
        "live",
        json!({ "id": "session-1", "projectId": "project-1", "accountId": "alice" }),
    );
    let world = Arc::new(World {
        accounts: serde_json::from_value(or("accounts", json!([]))).unwrap(),
        hidden: serde_json::from_value(or("hidden", json!([]))).unwrap(),
        agent: or("agent", json!("claude")).as_str().map(str::to_owned),
        can_move: or("canMove", json!(true)).as_bool(),
        live: Mutex::new(session_of(&live)),
        ..World::default()
    });
    let switcher = TaskAccountSwitcher::new(Arc::<World>::clone(&world), Handle::current());
    for step in steps {
        if let Some(name) = step["switch"].as_str() {
            let task_id = step["task"].as_str().unwrap_or("task-1");
            let result = switch_task_account(Some(&switcher), task_id, name);
            lock(&world.told).push(match result {
                Ok(result) => answer(&result),
                Err(error) => json!({ "failed": error.to_string() }),
            });
        } else if let Some(session_id) = step["turnEnded"].as_str() {
            let listeners: Vec<Listener> = lock(&world.listeners)
                .iter()
                .map(|(_, listener)| Arc::clone(listener))
                .collect();
            for listener in listeners {
                listener(session_id);
            }
        } else if let Some(wait) = step["wait"].as_u64() {
            tokio::time::advance(Duration::from_millis(wait)).await;
        } else if let Some(live) = step.get("live") {
            *lock(&world.live) = session_of(live);
        } else if let Some(message) = step["failNext"].as_str() {
            *lock(&world.failure) = Some(message.to_owned());
        } else if step["refuseNext"] == json!(true) {
            *lock(&world.is_refused) = true;
        } else if let Some(name) = step["unread"].as_str() {
            *lock(&world.unread) = Some(name.to_owned());
        } else {
            switcher.dispose();
        }
        settle().await;
        let listeners = lock(&world.listeners).len();
        lock(&world.told).push(json!({ "listeners": listeners }));
    }
    lock(&world.told).clone()
}

#[test]
fn switches_a_task_as_the_original() {
    each_case("switch-task-account", |case| {
        let steps = case.argument::<Vec<Value>>(1);
        case.assert_returns(&replay(run(&case.argument(0), &steps)));
    });
    each_case("switch-with-no-switcher", |case| {
        case.assert_returns(&answer(
            &switch_task_account(None, "task-1", "bob@example.com").unwrap(),
        ));
    });
}

/// A telling of the turn's end can be on its way when the listener is taken away.
#[test]
fn restarts_a_session_once_however_often_the_end_of_its_turn_is_told() {
    let bob = json!({
        "id": "bob", "agent": "claude", "kind": "folder", "folderPath": "/accounts/bob", "keyFilePath": null,
        "keyNames": [], "email": "bob@example.com", "orgId": null, "plan": null, "status": "ok", "position": 1,
        "historyPrivate": false, "lastUsage": null, "lastUsageAt": null, "absentWindowIds": [],
        "refusedAt": null, "refusalText": null, "createdAt": "2026-01-01T00:00:00.000Z",
    });
    let live = json!({ "id": "session-1", "projectId": "project-1", "accountId": "alice" });
    let world = Arc::new(World {
        accounts: serde_json::from_value(json!([bob])).unwrap(),
        agent: Some("claude".to_owned()),
        can_move: Some(true),
        live: Mutex::new(session_of(&live)),
        ..World::default()
    });
    replay(async {
        let switcher = TaskAccountSwitcher::new(Arc::<World>::clone(&world), Handle::current());
        switch_task_account(Some(&switcher), "task-1", "bob@example.com").unwrap();
        let listener = Arc::clone(&lock(&world.listeners)[0].1);
        listener("session-1");
        listener("session-1");
        settle().await;
    });
    let told = lock(&world.told);
    let restarts = told.iter().filter(|told| told.get("restart").is_some());
    assert_eq!(restarts.count(), 1, "{told:?}");
}
