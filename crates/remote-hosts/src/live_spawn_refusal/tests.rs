use super::*;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Mutex;

use crate::lock;

#[derive(Clone, Deserialize)]
struct Seen {
    id: String,
    /// Missing is the task itself, and `null` is none.
    #[serde(default = "own_task")]
    task: Option<String>,
    #[serde(default)]
    dead: bool,
}

fn own_task() -> Option<String> {
    Some("task-1".to_owned())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Setting {
    looks: Vec<Option<Vec<Seen>>>,
    #[serde(default)]
    look_ms: u64,
    #[serde(default)]
    held: HashSet<String>,
    #[serde(default = "nothing")]
    running: Option<HashSet<String>>,
    #[serde(default)]
    hang_up_fails: bool,
    #[serde(default)]
    hang_up_ms: u64,
    wait_ms: Option<u64>,
    poll_ms: Option<u64>,
}

fn nothing() -> Option<HashSet<String>> {
    Some(HashSet::new())
}

struct Host {
    setting: Setting,
    asked: Mutex<Vec<Value>>,
}

impl Host {
    fn ask(&self, what: Value) -> usize {
        let mut asked = lock(&self.asked);
        asked.push(what);
        asked.iter().filter(|asked| asked[0] == "snapshot").count()
    }
}

fn sorted(ids: &HashSet<String>) -> Vec<&String> {
    let mut ids: Vec<_> = ids.iter().collect();
    ids.sort();
    ids
}

impl LiveRefusalHost for Host {
    fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>> {
        let looked = self.ask(json!(["snapshot", host_id]));
        let looks = &self.setting.looks;
        let seen = looks[(looked - 1).min(looks.len() - 1)].clone();
        let look = Duration::from_millis(self.setting.look_ms);
        Box::pin(async move {
            tokio::time::sleep(look).await;
            let sessions = seen.ok_or_else(|| HostError::new("the link is down"))?;
            let record = |seen: Seen| HelperSessionRecord {
                session_id: seen.id,
                task_id: seen.task,
                project_id: "project-1".to_owned(),
                pid: 41,
                alive: !seen.dead,
                exit_code: None,
                wire_pty_id: None,
                in_alt_screen: false,
            };
            Ok(HelperSnapshot {
                owner_epoch: 1,
                daemon_pid: 40,
                daemon_started_at: String::new(),
                sessions: sessions.into_iter().map(record).collect(),
                running: None,
            })
        })
    }

    fn held_here(&self, host_id: &str) -> HashSet<String> {
        self.ask(json!(["held", host_id]));
        self.setting.held.clone()
    }

    fn running_record_ids(&self, project_id: &str) -> Result<HashSet<String>> {
        self.ask(json!(["running", project_id]));
        self.setting
            .running
            .clone()
            .ok_or_else(|| HostError::new("not open"))
    }

    fn hang_up(&self, terminals: HangUp) -> Later<Result<usize>> {
        let wait = u64::try_from(terminals.wait.as_millis()).unwrap();
        self.ask(json!([
            "hangUp",
            terminals.host_id,
            terminals.project_id,
            sorted(&terminals.session_ids),
            sorted(&terminals.keep_session_ids),
            wait,
        ]));
        let (takes, fails) = (
            Duration::from_millis(self.setting.hang_up_ms),
            self.setting.hang_up_fails,
        );
        Box::pin(async move {
            tokio::time::sleep(takes).await;
            if fails {
                Err(HostError::new("still running"))
            } else {
                Ok(terminals.session_ids.len())
            }
        })
    }
}

// runs-here: the host is a list of answers, and nothing starts.
#[tokio::test(start_paused = true)]
async fn finds_out_what_became_of_the_other_terminal() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "settle-live-refusal") {
        let host = Host {
            setting: case.argument(0),
            asked: Mutex::default(),
        };
        let input = LiveRefusalInput {
            host_id: "host-1".to_owned(),
            task_id: "task-1".to_owned(),
            project_id: "project-1".to_owned(),
            session_id: "new".to_owned(),
        };
        let wait = host
            .setting
            .wait_ms
            .map_or(LIVE_REFUSAL_WAIT, Duration::from_millis);
        let poll = host
            .setting
            .poll_ms
            .map_or(LIVE_REFUSAL_POLL, Duration::from_millis);
        let settled = settle_live_refusal(&host, &input, wait, poll).await;
        let ran_for = u64::try_from(settled.ran_for.as_millis()).unwrap();
        let mut shown = json!({ "outcome": settled.outcome.as_str(), "ranForMs": ran_for });
        if let Some(live) = settled.live_session_ids {
            shown["liveSessionIds"] = json!(live);
        }
        shown["cleared"] = settled.outcome.is_cleared().into();
        shown["asked"] = json!(*lock(&host.asked));
        case.assert_returns(&shown);
    }
}

#[test]
fn removes_only_what_the_host_says_is_over() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "sibling-host-removal") {
        let (held, live): (HashSet<String>, Option<Vec<String>>) = (case.argument(1), case.argument(2));
        let removal = sibling_host_removal(&case.argument::<String>(0), &held, live.as_deref());
        let unsettled = LiveRefusalSettlement::unsettled();
        let unsettled =
            json!({ "outcome": unsettled.outcome.as_str(), "ranForMs": unsettled.ran_for.as_secs() });
        case.assert_returns(&json!([removal.as_str(), unsettled]));
    }
}

#[test]
fn knows_the_refusal_by_its_code() {
    let mut error = HostError::new("refused");
    assert!(!is_live_spawn_refusal(&error));
    error.error.code = Some("SPAWN_REFUSED_LIVE".to_owned());
    assert!(is_live_spawn_refusal(&error));
}
