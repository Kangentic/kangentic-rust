//! The recording of `fixtures/record/order-follow.ts`.

use std::sync::{Arc, Mutex};

use kangentic_accounts::moves::order_follow::{AutomaticOrderFollower, AutomaticOrderFollowerHost};
use kangentic_accounts::moves::session_move::MoveRequestOutcome;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;
use kangentic_shared_types::{AgentAccount, AgentAccountsConfig, Number};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::script::{Outside, assign, replay, settle, text};
use crate::{NOW_SECONDS, each_case, lock};

struct World {
    outside: Arc<Outside>,
    /// The last value each step set, under the step's name.
    facts: Arc<Mutex<Value>>,
}

impl World {
    fn is_listed(&self, list: &str, agent: &str) -> bool {
        lock(&self.facts)[list]
            .as_array()
            .unwrap()
            .contains(&json!(agent))
    }
}

impl AutomaticOrderFollowerHost for World {
    fn read_config(&self) -> AgentAccountsConfig {
        let order_mode = lock(&self.facts)["orderMode"].clone();
        serde_json::from_value(json!({ "orderMode": order_mode, "autoSwitchAtLimit": true }))
            .unwrap()
    }

    fn agents(&self) -> Result<Vec<String>, AnyError> {
        self.outside.now(json!(["agents"]))?;
        Ok(vec!["claude".to_owned(), "codex".to_owned()])
    }

    fn follows_order_mode(&self, agent: &str) -> bool {
        !self.is_listed("ownOrder", agent)
    }

    fn sessions_can_move(&self, agent: &str) -> bool {
        !self.is_listed("stays", agent)
    }

    fn ordered(&self, agent: &str) -> Result<Vec<AgentAccount>, AnyError> {
        self.outside.now(json!(["ordered", agent]))?;
        let ordered = lock(&self.facts)["ordered"].get(agent).cloned();
        Ok(ordered.map_or_else(Vec::new, |ordered| serde_json::from_value(ordered).unwrap()))
    }

    fn request(
        &self,
        agent: &str,
        account_id: &str,
    ) -> Result<Later<Result<MoveRequestOutcome, AnyError>>, AnyError> {
        self.outside.outcome("requestAtOnce")?;
        let facts = Arc::clone(&self.facts);
        Ok(self
            .outside
            .later(json!(["request", agent, account_id]), move || {
                let count = |name: &str| {
                    lock(&facts)["moves"][name]
                        .as_u64()
                        .unwrap()
                        .try_into()
                        .unwrap()
                };
                MoveRequestOutcome {
                    moved: count("moved"),
                    pending: count("pending"),
                    failed: count("failed"),
                }
            }))
    }

    fn cancel_following(&self, agent: &str) {
        self.outside.tell(json!(["cancelFollowing", agent]));
    }

    fn notify_following(&self, agent: &str, account: &AgentAccount) {
        self.outside.tell(json!(["following", agent, account.id]));
    }

    fn report_failure(&self, error: AnyError) {
        self.outside.tell(json!(["reported", error.to_string()]));
    }

    fn now_seconds(&self) -> Number {
        let later = lock(&self.facts)["now"].as_f64().unwrap();
        Number::new(NOW_SECONDS.get() + later)
    }
}

async fn run(steps: &[Value]) -> Vec<Value> {
    let outside = Arc::new(Outside::default());
    let facts = Arc::new(Mutex::new(json!({
        "orderMode": "automatic",
        "ordered": {},
        "stays": [],
        "ownOrder": [],
        "moves": { "moved": 1, "pending": 0, "failed": 0 },
        "now": 0,
    })));
    let world = World {
        outside: Arc::clone(&outside),
        facts: Arc::clone(&facts),
    };
    let follower = AutomaticOrderFollower::new(Arc::new(world), Handle::current());
    let mut steady = Vec::new();
    for step in steps {
        if step.get("evaluate").is_some() {
            let evaluated = follower.evaluate();
            outside.answer(Ok(async move { evaluated.map(|()| Value::Null) }));
        } else if let Some(account_id) = step["noteTop"].as_str() {
            follower.note_top(&text(step, "agent"), account_id);
        } else if !outside.step(step) {
            assign(&mut lock(&facts), step);
        }
        settle().await;
        steady.push(Value::Object(outside.take()));
    }
    steady
}

#[test]
fn follows_the_first_account_as_the_original() {
    each_case("automatic-order-follower", |case| {
        let steps = case.argument::<Vec<Value>>(0);
        case.assert_returns(&replay(run(&steps)));
    });
}
