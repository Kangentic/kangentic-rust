//! The recordings of `fixtures/record/session-move.ts`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_accounts::moves::session_move::{
    BETWEEN_TOOLS_SAFE_FOR, MoveOrigin, RECHECK_AFTER_TOOL_END, RestartOutcome, RunningSession,
    SafePoint, SessionAccountMover, SessionAccountMoverHost,
};
use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;
use kangentic_shared_types::AgentAccount;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::script::{Outside, assign, replay, settle, text, wait};
use crate::{each_case, lock};

struct World {
    outside: Arc<Outside>,
    accounts: Vec<AgentAccount>,
    sessions: Arc<Mutex<IndexMap<String, Value>>>,
}

fn running(sample: &Value) -> RunningSession {
    RunningSession {
        session_id: text(sample, "sessionId"),
        kind: serde_json::from_value(sample["kind"].clone()).unwrap(),
        project_id: text(sample, "projectId"),
        owner_id: text(sample, "ownerId"),
        agent: text(sample, "agent"),
        account_id: sample["accountId"].as_str().map(str::to_owned),
    }
}

fn is_running(sample: &Value) -> bool {
    sample["running"] != json!(false)
}

impl SessionAccountMoverHost for World {
    fn list_running(&self, agent: &str) -> Vec<RunningSession> {
        lock(&self.sessions)
            .values()
            .filter(|sample| sample["agent"] == agent && is_running(sample))
            .map(running)
            .collect()
    }

    fn find_running(&self, session_id: &str) -> Option<RunningSession> {
        lock(&self.sessions)
            .get(session_id)
            .filter(|sample| is_running(sample))
            .map(running)
    }

    fn accounts_of(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError> {
        self.outside.outcome("accountsOf")?;
        let of_agent = self
            .accounts
            .iter()
            .filter(|account| account.agent == agent);
        Ok(of_agent.cloned().collect())
    }

    fn is_handled_elsewhere(&self, session_id: &str) -> bool {
        let sessions = lock(&self.sessions);
        sessions
            .get(session_id)
            .is_some_and(|sample| sample["handled"] == json!(true))
    }

    fn safe_point(&self, session_id: &str) -> Later<Result<Option<SafePoint>, AnyError>> {
        let (sessions, id) = (Arc::clone(&self.sessions), session_id.to_owned());
        self.outside
            .later(json!(["safePoint", session_id]), move || {
                let sessions = lock(&sessions);
                let point = sessions.get(&id).and_then(|sample| sample.get("point"));
                point.map_or(Some(SafePoint::Idle), |point| {
                    serde_json::from_value(point.clone()).unwrap()
                })
            })
    }

    fn has_draft(&self, session_id: &str) -> Later<Result<bool, AnyError>> {
        let (sessions, id) = (Arc::clone(&self.sessions), session_id.to_owned());
        self.outside
            .later(json!(["hasDraft", session_id]), move || {
                let sessions = lock(&sessions);
                sessions
                    .get(&id)
                    .is_some_and(|sample| sample["draft"] == json!(true))
            })
    }

    fn restart_on(
        &self,
        session: RunningSession,
        account_id: String,
        point: SafePoint,
    ) -> Later<Result<RestartOutcome, AnyError>> {
        let sessions = Arc::clone(&self.sessions);
        let told = json!([
            "restartOn",
            session.session_id,
            session.account_id,
            account_id,
            point
        ]);
        self.outside.later(told, move || {
            let mut sessions = lock(&sessions);
            let Some(sample) = sessions.get(&session.session_id).cloned() else {
                return RestartOutcome::Moved;
            };
            let outcome = sample
                .get("restarts")
                .map_or(RestartOutcome::Moved, |outcome| {
                    serde_json::from_value(outcome.clone()).unwrap()
                });
            if outcome == RestartOutcome::Moved {
                sessions.shift_remove(&session.session_id);
                let id = format!("{}+", session.session_id);
                let mut moved = sample;
                assign(
                    &mut moved,
                    &json!({ "sessionId": id, "accountId": account_id }),
                );
                sessions.insert(id, moved);
            }
            outcome
        })
    }

    fn report_failure(&self, error: AnyError) {
        self.outside.tell(json!(["reported", error.to_string()]));
    }
}

async fn run(accounts: Vec<AgentAccount>, samples: Vec<Value>, steps: &[Value]) -> Vec<Value> {
    let outside = Arc::new(Outside::default());
    let samples = samples
        .into_iter()
        .map(|sample| (text(&sample, "sessionId"), sample));
    let sessions = Arc::new(Mutex::new(samples.collect::<IndexMap<String, Value>>()));
    let world = World {
        outside: Arc::clone(&outside),
        accounts,
        sessions: Arc::clone(&sessions),
    };
    let mover = SessionAccountMover::new(Arc::new(world), Handle::current());
    let mut steady = Vec::new();
    for step in steps {
        let named = |name: &str| step[name].as_str();
        if let Some(target) = named("request") {
            let origin = step.get("origin").map_or(MoveOrigin::Switch, |origin| {
                serde_json::from_value(origin.clone()).unwrap()
            });
            let asked = mover.request(named("agent").unwrap_or("claude"), target, origin);
            outside.answer(asked.map(|asked| async move {
                let outcome = asked.await?;
                Ok(json!({ "moved": outcome.moved, "pending": outcome.pending, "failed": outcome.failed }))
            }));
        } else if let Some(session_id) = named("check") {
            mover.check(session_id);
        } else if let Some(session_id) = named("toolEnded") {
            mover.note_tool_ended(session_id);
        } else if let Some(session_id) = named("dropRechecks") {
            mover.drop_rechecks(session_id);
        } else if let Some(session_id) = named("forget") {
            mover.forget(session_id);
        } else if let Some(agent) = named("cancelFollowing") {
            mover.cancel_following(agent);
        } else if let Some(session_id) = named("session") {
            if let Some(sample) = lock(&sessions).get_mut(session_id) {
                assign(sample, &step["is"]);
            }
        } else if step.get("dispose").is_some() {
            mover.dispose();
        } else if let Some(total) = step["wait"].as_u64() {
            wait(
                Duration::from_millis(total),
                Duration::from_millis(50),
                || {},
            )
            .await;
        } else {
            assert!(outside.step(step), "an unknown step: {step}");
        }
        settle().await;
        let mut taken = outside.take();
        let pending: Vec<String> = lock(&sessions)
            .keys()
            .filter(|session_id| mover.is_pending(session_id))
            .cloned()
            .collect();
        taken.insert("pending".to_owned(), json!(pending));
        steady.push(Value::Object(taken));
    }
    steady
}

#[test]
fn moves_running_sessions_as_the_original() {
    each_case("session-account-mover", |case| {
        let steps = case.argument::<Vec<Value>>(2);
        case.assert_returns(&replay(run(case.argument(0), case.argument(1), &steps)));
    });
    each_case("session-account-mover-times", |case| {
        case.assert_returns(&json!({
            "RECHECK_AFTER_TOOL_END_MS": RECHECK_AFTER_TOOL_END.map(|delay| delay.as_millis()),
            "BETWEEN_TOOLS_SAFE_FOR_MS": BETWEEN_TOOLS_SAFE_FOR.as_millis(),
        }));
    });
}

/// One session of an agent, on the first account.
fn on_one() -> Vec<Value> {
    vec![json!({
        "sessionId": "s1", "kind": "task", "projectId": "p", "ownerId": "t", "agent": "claude",
        "accountId": "one",
    })]
}

/// The turn can go on between the two looks, and then the session is left to run.
#[test]
fn restarts_nothing_that_left_its_safe_point_during_the_look_for_a_draft() {
    let steps = [
        json!({ "hold": "hasDraft" }),
        json!({ "request": "two" }),
        json!({ "session": "s1", "is": { "point": null } }),
        json!({ "release": "hasDraft" }),
    ];
    let steady = replay(run(Vec::new(), on_one(), &steps));
    let last = &steady[3];
    assert_eq!(last["pending"], json!(["s1"]));
    let told = last["told"].as_array().unwrap();
    assert!(told.iter().all(|one| one[0] != "restartOn"), "{told:?}");
}

/// Nobody waits for the move that follows a later request, so its failure has to be reported.
#[test]
fn reports_a_move_of_a_later_request_that_fails() {
    let steps = [
        json!({ "hold": "restartOn" }),
        json!({ "request": "two" }),
        json!({ "request": "three" }),
        json!({ "fail": "safePoint" }),
        json!({ "release": "restartOn" }),
    ];
    let steady = replay(run(Vec::new(), on_one(), &steps));
    let told = steady[4]["told"].as_array().unwrap();
    assert!(
        told.contains(&json!(["reported", "safePoint failed"])),
        "{told:?}"
    );
}
