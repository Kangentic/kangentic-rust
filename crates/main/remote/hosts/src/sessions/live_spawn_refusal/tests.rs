use super::*;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::error::HostError;
use crate::lock;

/// All times here are in milliseconds after this one.
const START_MS: i64 = 1_000_000;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Seen {
    id: String,
    /// Missing is the task itself, and `null` is none.
    #[serde(default = "own_task")]
    task: Option<String>,
    #[serde(default)]
    dead: bool,
    code: Option<i64>,
    /// From this time on it has exited, or the host has no record of it.
    dead_from_ms: Option<u64>,
    forgotten_from_ms: Option<u64>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LetGo {
    kill_ms: Option<i64>,
    #[serde(default)]
    parked: bool,
}

/// What the app has let go of from this time on.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LetGoFrom {
    from_ms: u64,
    terminals: IndexMap<String, LetGo>,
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
    #[serde(default)]
    let_go: Vec<LetGoFrom>,
    looks_after_hang_up: Option<Vec<Option<Vec<Seen>>>>,
    hang_up_ends: Option<usize>,
    #[serde(default)]
    used_after_hang_up: bool,
}

fn nothing() -> Option<HashSet<String>> {
    Some(HashSet::new())
}

struct Host {
    setting: Setting,
    started: Instant,
    asked: Arc<Mutex<Vec<Value>>>,
    killed: Mutex<HashMap<String, i64>>,
    is_hung_up: Arc<AtomicBool>,
}

impl Host {
    fn new(setting: Setting) -> Self {
        Self {
            setting,
            started: Instant::now(),
            asked: Arc::default(),
            killed: Mutex::default(),
            is_hung_up: Arc::default(),
        }
    }

    fn ask(&self, what: Value) {
        lock(&self.asked).push(what);
    }

    fn passed_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap()
    }

    /// What the host says at this look. The last answer stays, and a hangup has answers of its own.
    fn seen(&self) -> Option<Vec<Seen>> {
        let after = self.setting.looks_after_hang_up.as_ref();
        let after = after.filter(|_| self.is_hung_up.load(Ordering::SeqCst));
        let asked = lock(&self.asked);
        let counted = asked.iter().rev();
        let counted = counted.take_while(|asked| after.is_none() || asked[0] != "hangUp");
        let looked = counted.filter(|asked| asked[0] == "snapshot").count();
        let looks = after.unwrap_or(&self.setting.looks);
        looks[(looked - 1).min(looks.len() - 1)].clone()
    }
}

impl LetGoTerminals for Host {
    fn let_go(&self, _host_id: &str) -> IndexMap<String, LetGoTerminal> {
        if self.setting.used_after_hang_up && self.is_hung_up.load(Ordering::SeqCst) {
            return IndexMap::new();
        }
        let passed_ms = self.passed_ms();
        let mut times = self.setting.let_go.iter().rev();
        let Some(now) = times.find(|time| time.from_ms <= passed_ms) else {
            return IndexMap::new();
        };
        let killed = lock(&self.killed);
        let terminals = now.terminals.iter().map(|(id, terminal)| {
            let sent_before = terminal.kill_ms.map(|kill_ms| START_MS + kill_ms);
            let terminal = LetGoTerminal {
                kill_sent_at_ms: killed.get(id).copied().or(sent_before),
                parked: terminal.parked,
            };
            (id.clone(), terminal)
        });
        terminals.collect()
    }

    fn kill(&self, host_id: &str, session_id: &str) {
        self.ask(json!(["kill", host_id, session_id]));
        lock(&self.killed).insert(session_id.to_owned(), self.now_ms());
    }

    fn settle_gone(&self, host_id: &str, session_id: &str, exit_code: Option<i64>) {
        self.ask(json!(["gone", host_id, session_id, exit_code]));
    }
}

fn sorted(ids: &HashSet<String>) -> Vec<&String> {
    let mut ids: Vec<_> = ids.iter().collect();
    ids.sort();
    ids
}

impl LiveRefusalHost for Host {
    fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>> {
        self.ask(json!(["snapshot", host_id]));
        let (seen, started) = (self.seen(), self.started);
        let look = Duration::from_millis(self.setting.look_ms);
        Box::pin(async move {
            tokio::time::sleep(look).await;
            let mut sessions = seen.ok_or_else(|| HostError::new("the link is down"))?;
            let passed_ms = u64::try_from(started.elapsed().as_millis()).unwrap();
            let is_past = |time: Option<u64>| time.is_some_and(|time| time <= passed_ms);
            sessions.retain(|seen| !is_past(seen.forgotten_from_ms));
            let record = |seen: Seen| HelperSessionRecord {
                session_id: seen.id,
                task_id: seen.task,
                project_id: "project-1".to_owned(),
                pid: 41,
                alive: !seen.dead && !is_past(seen.dead_from_ms),
                exit_code: seen.code,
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

    fn let_go(&self) -> &dyn LetGoTerminals {
        self
    }

    fn now_ms(&self) -> i64 {
        START_MS + i64::try_from(self.passed_ms()).unwrap()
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
        let ends = self.setting.hang_up_ends;
        let is_hung_up = self.is_hung_up.clone();
        Box::pin(async move {
            tokio::time::sleep(takes).await;
            is_hung_up.store(true, Ordering::SeqCst);
            if fails {
                Err(HostError::new("still running"))
            } else {
                Ok(ends.unwrap_or(terminals.session_ids.len()))
            }
        })
    }
}

// runs-here: the host is a list of answers, and nothing starts.
#[tokio::test(start_paused = true)]
async fn finds_out_what_became_of_the_other_terminal() {
    plays("settle-live-refusal").await;
}

/// The start of a task's next agent is refused as long as such a terminal lives. One that is still in its time to exit,
/// that a record names or that a session uses would be a working agent ended.
// runs-here: the host is a list of answers, and nothing starts.
#[tokio::test(start_paused = true)]
async fn ends_a_terminal_that_was_let_go_of_once_it_had_its_time() {
    plays("newer/settle-let-go").await;
}

async fn plays(recording: &str) {
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let host = Host::new(case.argument(0));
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
        let mut shown =
            json!({ "outcome": settled.outcome.as_str(), "ranForMs": settled.ran_for_ms });
        if let Some(old_kill) = settled.old_kill {
            shown["oldKill"] = old_kill.as_str().into();
        }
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
        let (held, live): (Vec<String>, Option<Vec<String>>) = (case.argument(1), case.argument(2));
        let removal =
            match sibling_host_removal(&case.argument::<String>(0), &held, live.as_deref()) {
                SiblingHostRemoval::Now => "now",
                SiblingHostRemoval::AtExit => "at_exit",
                SiblingHostRemoval::Keep => "keep",
            };
        let unsettled = unsettled_refusal();
        assert_eq!(unsettled.live_session_ids, None);
        let unsettled =
            json!({ "outcome": unsettled.outcome.as_str(), "ranForMs": unsettled.ran_for_ms });
        case.assert_returns(&json!([removal, unsettled]));
    }
}
