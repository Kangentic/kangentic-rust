//! The notifications to a phone, against recordings of the original.

use crate::common;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use common::{
    KeptLog, KeptReports, MemoryFiles, PausedClock, START, Step, cases, settle, steps, wait,
};
use kangentic_analytics::outside::{BoxError, Clock, Files};
use kangentic_mobile_bridge_relay::push::clear_ledger::{
    OutstandingNotification, PickedClear, PushClearIdentity, PushClearLedger,
};
use kangentic_mobile_bridge_relay::push::expo::{
    ExpoPost, ExpoPostOff, ExpoRequest, ExpoResponse, ExpoWakeChannel, Posting,
};
use kangentic_mobile_bridge_relay::push::notifier::{
    AutomationNotice, BoardChanged, EndedTurn, PushActivitySnapshot, PushNotifier,
    PushNotifierParts, PushTaskContext, PushTaskPlacement, PushWorld, SendNotice,
    WorkflowCompleteNotice, WorkflowTaskNotice, collect_connected_device_ids, redact_push_tokens,
    truncate_text,
};
use kangentic_mobile_bridge_relay::push::registration_store::{
    GuardedWrites, PushRegistration, PushRegistrationEntry, PushRegistrationState,
    PushRegistrationStore, Registrations,
};
use kangentic_mobile_bridge_relay::push::spawn_stall::SpawnStallWatcher;
use kangentic_mobile_bridge_relay::push::wake_channel::{
    DataKey, Sending, WakeChannel, WakeMessage, WakePriority, WakeResult,
};
use kangentic_protocol::crypto::push::{
    PushCategory, PushClearEntry, PushSessionKind, open_push_clear, open_push_envelope,
};
use kangentic_protocol::crypto::random::{RandomError, RandomSource, SystemRandom};
use kangentic_protocol::events::event::BoardChange;
use kangentic_protocol::events::payloads::PermissionWaitKind;
use kangentic_protocol::wire::payloads::PushPlatform;
use kangentic_shared_types::{ActivityState, MobileDeviceConnectionState};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap().to_owned()
}

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

/// Drops the members that are `null`, which the original leaves out.
fn without_nulls(mut value: Value) -> Value {
    if let Some(members) = value.as_object_mut() {
        members.retain(|_, member| !member.is_null());
    }
    value
}

fn registration(value: &Value) -> PushRegistration {
    PushRegistration {
        expo_push_token: text(value, "expoPushToken"),
        push_key_hex: text(value, "pushKeyHex"),
        platform: PushPlatform::from_wire(value["platform"].as_str().unwrap()).unwrap(),
        registered_at: text(value, "registeredAt"),
        categories: value["categories"].as_array().map(|names| {
            let names = names.iter().map(|name| name.as_str().unwrap());
            names
                .map(|name| PushCategory::from_wire(name).unwrap())
                .collect()
        }),
        accepts_clears: value["acceptsClears"].as_bool(),
    }
}

// ---------------------------------------------------------------- the notifier

fn context(value: &Value) -> PushTaskContext {
    PushTaskContext {
        project_id: text(value, "projectId"),
        task_id: text(value, "taskId"),
        task_title: text(value, "taskTitle"),
        session_kind: value["sessionKind"]
            .as_str()
            .map(|kind| PushSessionKind::from_wire(kind).unwrap()),
        swimlane_id: value["swimlaneId"].as_str().map(str::to_owned),
    }
}

fn snapshot(value: &Value) -> Option<PushActivitySnapshot> {
    value.is_object().then(|| PushActivitySnapshot {
        activity: read(&value["activity"]),
        permission_pending: value["permissionPending"].as_bool().unwrap(),
        permission_wait_kind: value["permissionWaitKind"]
            .as_str()
            .map(|kind| PermissionWaitKind::from_wire(kind).unwrap()),
    })
}

struct Facts {
    sends: Vec<Value>,
    removed: Vec<String>,
    held: Vec<String>,
    release: Option<SendNotice>,
    registrations: Vec<PushRegistrationEntry>,
    connected: Vec<String>,
    enabled: bool,
    /// What is said of one session or task. Any other gets the value for all.
    snapshots: HashMap<String, PushActivitySnapshot>,
    contexts: HashMap<String, PushTaskContext>,
    placements: HashMap<String, Value>,
    snapshot: Option<PushActivitySnapshot>,
    snapshot_follows: bool,
    /// Happens while the notifier asks what a session does.
    during_snapshot: Option<Box<dyn FnOnce() + Send>>,
    during_key: Option<Box<dyn FnOnce() + Send>>,
    context: Option<PushTaskContext>,
    /// `throws`, `null`, or the place.
    placement: Value,
    /// Whether every session is one, or the id of the one that is.
    step_session: Value,
    hold: bool,
    has_key: bool,
    seal_fails: bool,
    answers: Vec<String>,
    waiting: Vec<oneshot::Sender<String>>,
}

/// Everything around the notifier.
struct World {
    clock: Arc<PausedClock>,
    facts: Mutex<Facts>,
}

/// The push key and the public key of a phone.
fn keys_of(device_id: &str) -> ([u8; 32], [u8; 32]) {
    if device_id == "other-phone" {
        ([0xcd; 32], [7; 32])
    } else {
        ([0xab; 32], [9; 32])
    }
}

impl World {
    fn new() -> Arc<Self> {
        let android = json!({
            "expoPushToken": "ExponentPushToken[android-1]",
            "pushKeyHex": "ab".repeat(32),
            "platform": "android",
            "registeredAt": "2026-01-01T00:00:00.000Z",
            "acceptsClears": true,
        });
        let task = json!({
            "projectId": "project-1", "taskId": "task-1", "taskTitle": "Café ☕ sync", "swimlaneId": "lane-1",
        });
        Arc::new(Self {
            clock: PausedClock::start(),
            facts: Mutex::new(Facts {
                sends: Vec::new(),
                removed: Vec::new(),
                held: Vec::new(),
                release: None,
                registrations: vec![PushRegistrationEntry {
                    device_id: "android-1".to_owned(),
                    registration: registration(&android),
                }],
                connected: Vec::new(),
                enabled: true,
                snapshots: HashMap::new(),
                contexts: HashMap::new(),
                placements: HashMap::new(),
                snapshot: snapshot(&json!({ "activity": "permission", "permissionPending": true })),
                during_snapshot: None,
                during_key: None,
                snapshot_follows: true,
                context: Some(context(&task)),
                placement: json!({ "swimlaneId": "lane-1", "archived": false }),
                step_session: json!(false),
                hold: false,
                has_key: true,
                seal_fails: false,
                answers: Vec::new(),
                waiting: Vec::new(),
            }),
        })
    }

    fn facts(&self) -> MutexGuard<'_, Facts> {
        self.facts.lock().unwrap()
    }
}

impl PushWorld for World {
    fn is_bridge_enabled(&self) -> bool {
        self.facts().enabled
    }

    fn connected_device_ids(&self) -> HashSet<String> {
        self.facts().connected.iter().cloned().collect()
    }

    fn task_context(&self, session_id: &str) -> Option<PushTaskContext> {
        let facts = self.facts();
        facts
            .contexts
            .get(session_id)
            .or(facts.context.as_ref())
            .cloned()
    }

    fn task_context_by_task_id(&self, task_id: &str) -> Option<PushTaskContext> {
        self.task_context(task_id)
    }

    fn read_task_placement(
        &self,
        _: &str,
        task_id: &str,
    ) -> Result<Option<PushTaskPlacement>, BoxError> {
        let facts = self.facts();
        if facts.placement == "throws" {
            return Err("database is locked".into());
        }
        let placement = facts.placements.get(task_id).unwrap_or(&facts.placement);
        Ok(placement.is_object().then(|| PushTaskPlacement {
            swimlane_id: text(placement, "swimlaneId"),
            archived: placement["archived"].as_bool().unwrap(),
            last_move_origin: read(&placement["lastMoveOrigin"]),
        }))
    }

    fn device_static_public_key(&self, device_id: &str) -> Option<Vec<u8>> {
        let meanwhile = self.facts().during_key.take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        self.facts().has_key.then(|| keys_of(device_id).1.to_vec())
    }

    fn activity_snapshot(&self, session_id: &str) -> Option<PushActivitySnapshot> {
        let meanwhile = self.facts().during_snapshot.take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        let facts = self.facts();
        facts.snapshots.get(session_id).copied().or(facts.snapshot)
    }

    fn is_workflow_step_session(&self, session_id: &str) -> bool {
        let step_session = &self.facts().step_session;
        *step_session == true || *step_session == session_id
    }

    fn hold_for_design_agent(&self, session_id: &str, send_notice: SendNotice) -> bool {
        let mut facts = self.facts();
        if facts.hold {
            facts.held.push(session_id.to_owned());
            facts.release = Some(send_notice);
        }
        facts.hold
    }
}

impl Registrations for World {
    fn list(&self) -> Vec<PushRegistrationEntry> {
        self.facts().registrations.clone()
    }

    fn remove(&self, device_id: &str) {
        let mut facts = self.facts();
        facts.removed.push(device_id.to_owned());
        facts
            .registrations
            .retain(|entry| entry.device_id != device_id);
    }
}

impl RandomSource for World {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        if self.facts().seal_fails {
            return Err(RandomError("no random bytes".to_owned()));
        }
        SystemRandom.fill(bytes)
    }
}

fn answer_with(answer: &str) -> Result<WakeResult, BoxError> {
    match answer {
        "gone" => Ok(WakeResult::DeviceNotRegistered),
        "failed" => Ok(WakeResult::SendFailed {
            detail: "Expo push API responded 500".to_owned(),
        }),
        "throws" => Err("socket reset".into()),
        "failed with the token" => Ok(WakeResult::SendFailed {
            detail: "refused for ExponentPushToken[android-1]".to_owned(),
        }),
        "throws with the token" => Err("no route to ExponentPushToken[android-1]".into()),
        _ => Ok(WakeResult::Delivered),
    }
}

impl WakeChannel for World {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a time in milliseconds is exact"
    )]
    fn send(&self, message: WakeMessage) -> Sending {
        let device_id = message.token.strip_prefix("ExponentPushToken[").unwrap();
        let (key, device) = keys_of(device_id.strip_suffix(']').unwrap());
        let now = self.clock.now() as f64;
        let sealed = match message.data_key {
            DataKey::Envelope => {
                serde_json::to_value(open_push_envelope(&key, &device, &message.blob, now).unwrap())
            }
            DataKey::Clear => {
                serde_json::to_value(open_push_clear(&key, &device, &message.blob, now).unwrap())
            }
        };
        let sent = without_nulls(json!({
            "token": message.token,
            "title": message.title,
            "body": message.body,
            "dataKey": message.data_key.as_str(),
            "priority": message.priority,
            "mutableContent": message.mutable_content,
            "contentAvailable": message.content_available,
            "sealed": sealed.unwrap(),
        }));
        let mut facts = self.facts();
        facts
            .sends
            .push(json!({ "at": self.clock.elapsed(), "message": sent }));
        let answer = if facts.answers.is_empty() {
            "ok".to_owned()
        } else {
            facts.answers.remove(0)
        };
        if answer != "later" {
            return Box::pin(async move { answer_with(&answer) });
        }
        let (answer, waiting) = oneshot::channel();
        facts.waiting.push(answer);
        Box::pin(async move { answer_with(&waiting.await.unwrap()) })
    }
}

/// Tells the notifier of an event. `false` when the step is no event.
fn tell(notifier: &PushNotifier, step: &Step) -> bool {
    let notice = step.value(1);
    match step.name() {
        "activity" => notifier.session_activity(step.text(1), read(step.value(2))),
        "exit" => notifier.session_exit(step.text(1), step.number(2), step.value(3) == true),
        "plan-exit" => notifier.plan_exit(step.text(1)),
        "turn-ended" => notifier.turn_ended(&EndedTurn {
            project_id: step.text(1).to_owned(),
            task_id: step.text(2).to_owned(),
            turn_started_at: step.value(3).as_i64().map(|offset| START + offset),
        }),
        "session-changed" => notifier.session_changed(step.text(1), &read(step.value(2))),
        "board" => notifier.board_changed(&BoardChanged {
            project_id: "project-1".to_owned(),
            change: BoardChange::from_wire(step.text(1)).unwrap(),
            ids: read(step.value(2)),
        }),
        "stalled" => notifier.notify_task_stalled(step.text(1)),
        "workflow-task" => notifier.notify_workflow_task(WorkflowTaskNotice {
            task: context(notice),
            detail: text(notice, "detail"),
        }),
        "workflow-complete" => notifier.notify_workflow_complete(WorkflowCompleteNotice {
            project_id: text(notice, "projectId"),
            workflow_id: text(notice, "workflowId"),
            title: text(notice, "title"),
            task_count: read(&notice["taskCount"]),
        }),
        "automation" => notifier.notify_automation(AutomationNotice {
            project_id: text(notice, "projectId"),
            task_id: text(notice, "taskId"),
            task_title: text(notice, "taskTitle"),
            title: text(notice, "title"),
            body: text(notice, "body"),
        }),
        "dispose" => notifier.dispose(),
        _ => return false,
    }
    true
}

/// Changes what the notifier finds.
fn change(world: &World, step: &Step) {
    let value = step.value(1);
    let is_on = value == true;
    let mut facts = world.facts();
    match step.name() {
        "snapshot" => {
            facts.snapshot_follows = false;
            facts.snapshots.clear();
            facts.snapshot = snapshot(value);
        }
        "registrations" => {
            let entries = value.as_array().unwrap().iter();
            let entries = entries.map(|entry| PushRegistrationEntry {
                device_id: text(entry, "deviceId"),
                registration: registration(entry),
            });
            facts.registrations = entries.collect();
        }
        "connected" => facts.connected = read(value),
        "enabled" => facts.enabled = is_on,
        "context" => facts.context = value.is_object().then(|| context(value)),
        "context-of" => {
            let known = context(step.value(2));
            facts.contexts.insert(step.text(1).to_owned(), known);
        }
        "placement" => facts.placement = value.clone(),
        "placement-of" => {
            let placement = step.value(2).clone();
            facts.placements.insert(step.text(1).to_owned(), placement);
        }
        "step-session" => facts.step_session = value.clone(),
        "hold" => facts.hold = is_on,
        "key" => facts.has_key = is_on,
        "seal-fails" => facts.seal_fails = is_on,
        "answers" => facts.answers = read(value),
        "answer" => {
            let index = usize::try_from(step.number(1)).unwrap();
            let waiting = facts.waiting.remove(index);
            waiting.send(step.text(2).to_owned()).unwrap();
        }
        "release" => {
            let release = facts.release.take().unwrap();
            drop(facts);
            release();
        }
        other => panic!("unknown step {other}"),
    }
}

fn notifier(world: &Arc<World>, reports: &Arc<KeptReports>) -> PushNotifier {
    PushNotifier::new(PushNotifierParts {
        world: Arc::clone(world) as Arc<dyn PushWorld>,
        registrations: Arc::clone(world) as Arc<dyn Registrations>,
        wake_channel: Arc::clone(world) as Arc<dyn WakeChannel>,
        reports: Arc::clone(reports) as _,
        random: Arc::clone(world) as Arc<dyn RandomSource>,
        clock: Arc::clone(&world.clock) as Arc<dyn Clock>,
        runtime: Handle::current(),
    })
}

/// Paused time, and one thread for work that waits for the disk, so that [`rest`] knows when it is done.
fn in_paused_time(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .max_blocking_threads(1)
        .build()
        .unwrap()
        .block_on(test);
}

/// Lets everything go on that can, a registration that is being removed included.
async fn rest() {
    settle().await;
    tokio::task::spawn_blocking(|| ()).await.unwrap();
    settle().await;
}

async fn take_steps(notifier: &PushNotifier, world: &World, steps: &[Step]) {
    for step in steps {
        if step.name() == "activity" && world.facts().snapshot_follows {
            let known = snapshot(&json!({
                "activity": step.text(2),
                "permissionPending": step.text(2) == "permission",
                "permissionWaitKind": step.value(3),
            }));
            let session_id = step.text(1).to_owned();
            world.facts().snapshots.insert(session_id, known.unwrap());
        }
        if step.name() == "wait" {
            wait(step.number(1), step.value(2).as_i64().unwrap_or(500)).await;
        } else if !tell(notifier, step) {
            change(world, step);
        }
        rest().await;
    }
}

#[test]
fn notifies_and_clears_as_the_original_does() {
    in_paused_time(async {
        for case in cases("push-notifier") {
            let world = World::new();
            let reports = Arc::new(KeptReports::default());
            let notifier = notifier(&world, &reports);
            take_steps(&notifier, &world, &steps(&case, 0)).await;
            notifier.dispose();
            let facts = world.facts();
            case.assert_returns(&json!({
                "sends": facts.sends,
                "removed": facts.removed,
                "held": facts.held,
                "reports": reports.all(),
            }));
        }
    });
}

/// The original has one thread, where no event can come in the middle of a step.
#[test]
fn an_answer_that_comes_while_its_prompt_goes_out_takes_it_back() {
    in_paused_time(async {
        let world = World::new();
        let notifier = notifier(&world, &Arc::default());
        let sessions = notifier.clone();
        world.facts().during_snapshot = Some(Box::new(move || {
            let answer = move || sessions.session_activity("session-1", ActivityState::Thinking);
            std::thread::spawn(answer).join().unwrap();
        }));
        notifier.session_activity("session-1", ActivityState::Permission);
        wait(10_000, 500).await;
        let facts = world.facts();
        let sent = facts.sends.iter();
        let sent: Vec<_> = sent
            .map(|send| (&send["at"], &send["message"]["dataKey"]))
            .collect();
        assert_eq!(
            sent,
            [
                (&json!(2000), &json!("blob")),
                (&json!(7000), &json!("clear"))
            ]
        );
    });
}

#[test]
fn a_send_that_fails_leaves_no_push_token_in_the_log() {
    in_paused_time(async {
        let log = KeptLog::default();
        let _logs_here = log.keep_here();
        let world = World::new();
        let notifier = notifier(&world, &Arc::default());
        for answer in ["failed with the token", "throws with the token"] {
            world.facts().answers = vec![answer.to_owned()];
            notifier.plan_exit("session-1");
            rest().await;
        }
        world.facts().answers = vec!["ok".to_owned(), "failed with the token".to_owned()];
        notifier.plan_exit("session-1");
        notifier.board_changed(&BoardChanged {
            project_id: "project-1".to_owned(),
            change: BoardChange::TaskDeleted,
            ids: vec!["task-1".to_owned()],
        });
        wait(6000, 500).await;
        let lines = log.0.lock().unwrap().join("\n");
        assert_eq!(
            lines.matches("ExponentPushToken[redacted]").count(),
            3,
            "{lines}"
        );
        assert!(!lines.contains("ExponentPushToken[android-1]"));
    });
}

#[test]
fn a_session_that_starts_leaves_a_plan_that_waits_on_the_phone() {
    in_paused_time(async {
        let world = World::new();
        let notifier = notifier(&world, &Arc::default());
        notifier.plan_exit("session-1");
        rest().await;
        let started = json!({
            "id": "session-2", "taskId": "task-1", "projectId": "project-1", "pid": 1,
            "status": "running", "shell": "bash", "cwd": "/repo",
            "startedAt": "2026-01-01T00:00:00.000Z", "exitCode": null, "resuming": false,
            "agentSessionId": null, "accountId": null,
        });
        notifier.session_changed("session-2", &read(&started));
        wait(10_000, 500).await;
        assert_eq!(world.facts().sends.len(), 1);
    });
}

#[test]
fn a_link_that_is_switched_off_tells_the_phone_nothing_more() {
    in_paused_time(async {
        let world = World::new();
        let notifier = notifier(&world, &Arc::default());
        notifier.dispose();
        notifier.session_activity("session-1", ActivityState::Permission);
        notifier.session_exit("session-1", 1, false);
        notifier.plan_exit("session-1");
        wait(10_000, 500).await;
        assert_eq!(world.facts().sends.len(), 0);
    });
}

/// The switch can be thrown from another thread while a notice is being made.
#[test]
fn a_notice_that_is_under_way_when_the_link_goes_off_is_not_sent() {
    in_paused_time(async {
        let world = World::new();
        let notifier = notifier(&world, &Arc::default());
        let switch = notifier.clone();
        world.facts().during_key = Some(Box::new(move || switch.dispose()));
        notifier.plan_exit("session-1");
        wait(10_000, 500).await;
        assert_eq!(world.facts().sends.len(), 0);
    });
}

#[test]
fn a_notice_that_a_design_agent_held_is_not_sent_once_the_notifier_is_gone() {
    in_paused_time(async {
        let world = World::new();
        let notifier = notifier(&world, &Arc::default());
        world.facts().hold = true;
        let idle = snapshot(&json!({ "activity": "idle", "permissionPending": false }));
        world.facts().snapshot = idle;
        notifier.session_activity("session-1", ActivityState::Thinking);
        notifier.session_activity("session-1", ActivityState::Idle);
        wait(45_000, 500).await;
        assert_eq!(world.facts().held, ["session-1"]);
        drop(notifier);
        let release = world.facts().release.take().unwrap();
        release();
        rest().await;
        assert_eq!(world.facts().sends.len(), 0);
    });
}

#[test]
fn takes_push_tokens_out_of_a_text() {
    for case in cases("redact-push-tokens") {
        case.assert_returns(&redact_push_tokens(&case.argument::<String>(0)));
    }
    for case in cases("describe-thrown-send") {
        let error: BoxError = case.argument::<String>(0).into();
        case.assert_returns(&redact_push_tokens(&error.to_string()));
    }
}

#[test]
fn cuts_a_text_at_whole_characters() {
    for case in cases("truncate-text") {
        case.assert_returns(&truncate_text(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
}

#[test]
fn counts_only_a_live_connection() {
    for case in cases("connected-device-ids") {
        let states: Vec<(String, MobileDeviceConnectionState)> = case.argument(0);
        let connected = collect_connected_device_ids(
            states
                .iter()
                .map(|(device_id, state)| (device_id.as_str(), *state)),
        );
        let mut connected: Vec<_> = connected.into_iter().collect();
        connected.sort();
        case.assert_returns(&connected);
    }
}

// ---------------------------------------------------------------- the ledger

fn identity(task: &str) -> PushClearIdentity {
    PushClearIdentity {
        category: PushCategory::InputRequired,
        project_id: "project-1".to_owned(),
        task_id: task.to_owned(),
        session_id: format!("session-{task}"),
        session_kind: None,
    }
}

fn entry(task: &str, notified_at: f64) -> PushClearEntry {
    let identity = identity(task);
    PushClearEntry {
        category: identity.category,
        project_id: identity.project_id,
        task_id: identity.task_id,
        session_id: identity.session_id,
        notified_at,
        session_kind: None,
    }
}

fn shown(notification: &OutstandingNotification) -> Value {
    let identity = &notification.identity;
    without_nulls(json!({
        "identity": {
            "category": identity.category,
            "projectId": identity.project_id,
            "taskId": identity.task_id,
            "sessionId": identity.session_id,
        },
        "notifiedAt": notification.notified_at,
        "swimlaneId": notification.swimlane_id,
        "boundAtResolution": notification.bound_at_resolution.then_some(true),
    }))
}

fn ledger_step(
    ledger: &mut PushClearLedger,
    replaced_records: &mut Vec<Option<OutstandingNotification>>,
    step: &Step,
) -> Value {
    let lane = |index| step.value(index).as_str();
    let mut record = |ledger: &mut PushClearLedger, swimlane_id: Option<&str>, is_bound| {
        let notification = OutstandingNotification {
            identity: identity(step.text(2)),
            notified_at: step.number(3),
            swimlane_id: swimlane_id.map(str::to_owned),
            bound_at_resolution: is_bound,
        };
        let replaced = ledger.record_dispatched(step.text(1), step.text(2), notification);
        let answer = replaced.as_ref().map_or(Value::Null, shown);
        if !is_bound {
            replaced_records.push(replaced);
        }
        answer
    };
    let one = |step: &Step| {
        let notified_at = step.value(3).as_f64().unwrap();
        [PickedClear {
            key: step.text(2).to_owned(),
            entry: entry(step.text(2), notified_at),
        }]
    };
    match step.name() {
        "record" => return record(ledger, Some(lane(4).unwrap_or("lane-1")), false),
        "bound" => return record(ledger, None, true),
        "forget" => {
            let replaced = replaced_records[usize::try_from(step.number(4)).unwrap()].clone();
            ledger.forget_if_unchanged(step.text(1), step.text(2), step.number(3), replaced);
        }
        "resolve" => {
            let connected: Option<HashSet<String>> = read(step.value(3));
            let devices = ledger.resolve(
                |notification| notification.identity.task_id == step.text(1),
                &connected.unwrap_or_default(),
                step.number(2),
            );
            return json!(devices);
        }
        "rebaseline" => ledger.rebaseline(
            |notification| notification.identity.task_id == step.text(1),
            step.text(2),
        ),
        "outstanding" => {
            let project = lane(2).unwrap_or("project-1");
            return ledger
                .outstanding_for_task(project, step.text(1))
                .map(shown)
                .collect();
        }
        "pick" => {
            let at_most = step.value(2).as_u64().unwrap_or(99);
            let pick =
                ledger.pick_for_message(step.text(1), |entries| entries.len() as u64 <= at_most);
            let picked = pick.picked.iter();
            let picked: Vec<_> = picked
                .map(|pick| json!({ "key": pick.key, "entry": pick.entry }))
                .collect();
            return json!({ "picked": picked, "unsentLeft": pick.unsent_left });
        }
        "sent" => {
            let mut pick = ledger.pick_for_message(step.text(1), |_| true);
            pick.picked.retain(|pick| pick.key == step.text(2));
            ledger.mark_standalone_sent(step.text(1), &pick.picked);
        }
        "stale-sent" => ledger.mark_standalone_sent(step.text(1), &one(step)),
        "remove" => ledger.remove_if_unchanged(step.text(1), &one(step)),
        "prune" => ledger.prune(step.number(1)),
        "drop-pending" => ledger.drop_pending(step.text(1)),
        "drop-device" => ledger.drop_device(step.text(1)),
        "clear" => ledger.clear(),
        other => panic!("unknown step {other}"),
    }
    Value::Null
}

#[test]
fn keeps_the_clears_a_phone_is_owed() {
    for case in cases("push-clear-ledger") {
        let mut ledger = PushClearLedger::default();
        let mut replaced_records = Vec::new();
        let answers: Vec<_> = steps(&case, 0)
            .iter()
            .map(|step| ledger_step(&mut ledger, &mut replaced_records, step))
            .collect();
        case.assert_returns(&answers);
    }
}

// ---------------------------------------------------------------- Expo's service

struct RecordedExpo {
    clock: Arc<PausedClock>,
    answers: Vec<Value>,
    calls: Mutex<Vec<Value>>,
}

impl ExpoPost for RecordedExpo {
    fn post(&self, request: ExpoRequest) -> Posting {
        let mut calls = self.calls.lock().unwrap();
        let answer = self.answers[calls.len()].clone();
        let headers: Value = request.headers.into_iter().collect();
        calls.push(json!({
            "at": self.clock.elapsed(),
            "url": request.url,
            "method": request.method,
            "headers": headers,
            "body": request.body,
        }));
        Box::pin(async move {
            if let Some(error) = answer["error"].as_str() {
                return Err(error.into());
            }
            let is_readable = answer["unreadable"] != true;
            Ok(ExpoResponse {
                status: read(&answer["status"]),
                json: answer.get("json").cloned().filter(|_| is_readable),
            })
        })
    }
}

fn result_json(result: &WakeResult) -> Value {
    match result {
        WakeResult::Delivered => json!({ "delivered": true }),
        WakeResult::DeviceNotRegistered => {
            json!({ "delivered": false, "reason": "device-not-registered" })
        }
        WakeResult::SendFailed { detail } => {
            json!({ "delivered": false, "reason": "send-failed", "detail": detail })
        }
    }
}

fn wake_message(value: &Value) -> WakeMessage {
    WakeMessage {
        token: text(value, "token"),
        title: value["title"].as_str().map(str::to_owned),
        body: value["body"].as_str().map(str::to_owned),
        blob: text(value, "blob"),
        data_key: if value["dataKey"] == "clear" {
            DataKey::Clear
        } else {
            DataKey::Envelope
        },
        priority: WakePriority::from_text(value["priority"].as_str().unwrap()).unwrap(),
        mutable_content: value["mutableContent"] == true,
        content_available: value["contentAvailable"] == true,
    }
}

#[tokio::test(start_paused = true)]
async fn asks_expo_as_the_original_does() {
    for case in cases("expo-push") {
        let expo = Arc::new(RecordedExpo {
            clock: PausedClock::start(),
            answers: case.argument(1),
            calls: Mutex::default(),
        });
        let channel = ExpoWakeChannel::new(Arc::clone(&expo) as Arc<dyn ExpoPost>);
        let sending = tokio::spawn(channel.send(wake_message(&case.argument(0))));
        settle().await;
        wait(6000, 1000).await;
        let result = sending.await.unwrap().unwrap();
        let calls = expo.calls.lock().unwrap().clone();
        case.assert_returns(&json!({ "calls": calls, "result": result_json(&result) }));
    }
}

#[tokio::test]
async fn a_message_that_is_dropped_counts_as_delivered() {
    let channel = ExpoWakeChannel::new(Arc::new(ExpoPostOff));
    let message = json!({ "token": "t", "blob": "b", "priority": "high" });
    assert_eq!(
        channel.send(wake_message(&message)).await.unwrap(),
        WakeResult::Delivered
    );
}

// ---------------------------------------------------------------- the registrations file

/// Writes as app-core's `safeWriteJson` does, and keeps the failures it is told of.
struct TestWrites {
    files: Arc<MemoryFiles>,
    failures: Mutex<Vec<(&'static str, &'static str)>>,
}

impl TestWrites {
    fn new(files: &Arc<MemoryFiles>) -> Arc<Self> {
        Arc::new(Self {
            files: Arc::clone(files),
            failures: Mutex::default(),
        })
    }
}

impl GuardedWrites for TestWrites {
    fn write_json(&self, path: &Path, value: &Value, _source: &'static str) {
        let text = serde_json::to_string_pretty(value).unwrap();
        self.files.write(path, &format!("{text}\n")).unwrap();
    }

    fn report_failure(&self, _error: &io::Error, source: &'static str, stage: &'static str) {
        self.failures.lock().unwrap().push((source, stage));
    }
}

#[test]
fn keeps_the_registrations_in_a_file() {
    for case in cases("push-registrations") {
        let files = MemoryFiles::with(case.files());
        let reports = Arc::new(KeptReports::default());
        let open = || {
            PushRegistrationStore::new(
                Path::new("/data"),
                Arc::clone(&files) as Arc<dyn Files>,
                TestWrites::new(&files),
                Arc::clone(&reports) as _,
            )
        };
        let mut store = open();
        let mut answers = Vec::new();
        for step in steps(&case, 1) {
            let mut answer = Value::Null;
            match step.name() {
                "list" => answer = serde_json::to_value(store.list()).unwrap(),
                "state" => answer = json!(store.registration_state(step.text(1))),
                "upsert" => store.upsert(step.text(1), registration(step.value(2))),
                "remove" => store.remove(step.text(1)),
                "restart" => store = open(),
                other => panic!("unknown step {other}"),
            }
            answers.push(answer);
        }
        case.assert_returns(&json!({ "answers": answers, "reports": reports.all() }));
        case.assert_files(&files.all());
    }
}

/// Files that cannot be read until `free` is set.
struct HeldFiles {
    files: Arc<MemoryFiles>,
    free: Mutex<bool>,
    failure: fn() -> io::Error,
}

impl Files for HeldFiles {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if *self.free.lock().unwrap() {
            return self.files.read(path);
        }
        Err((self.failure)())
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        self.files.write(path, text)
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.files.create_folder(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.files.rename(from, to)
    }
}

/// From the original's own test, because the recorder cannot make a read fail.
#[test]
fn writes_nothing_over_a_file_it_could_not_read() {
    keeps_the_file_behind(|| io::ErrorKind::ResourceBusy.into());
}

/// Rust calls ERROR_BAD_NETPATH a missing file.
#[test]
fn writes_nothing_over_the_file_of_a_network_share_that_does_not_answer() {
    keeps_the_file_behind(|| io::Error::from_raw_os_error(53));
}

fn keeps_the_file_behind(failure: fn() -> io::Error) {
    let stored = json!({
        "expoPushToken": "ExponentPushToken[abc]",
        "pushKeyHex": "ab".repeat(32),
        "platform": "android",
        "registeredAt": "2026-01-01T00:00:00.000Z",
    });
    let file = json!({ "device-1": stored }).to_string();
    let path = "/data/mobile-push-registrations.json".to_owned();
    let files = MemoryFiles::with(&[(path, file)].into());
    let before = files.all();
    let held = Arc::new(HeldFiles {
        files: Arc::clone(&files),
        free: Mutex::new(false),
        failure,
    });
    let writes = TestWrites::new(&files);
    let reports = Arc::new(KeptReports::default());
    let store = PushRegistrationStore::new(
        Path::new("/data"),
        Arc::clone(&held) as _,
        Arc::clone(&writes) as _,
        Arc::clone(&reports) as _,
    );

    assert_eq!(
        store.registration_state("device-1"),
        PushRegistrationState::Unknown
    );
    assert!(store.list().is_empty());
    store.remove("device-1");
    store.upsert("device-2", registration(&stored));
    assert_eq!(files.all(), before);
    let failure = ("mobile_push_registrations", "read_before_write");
    assert_eq!(*writes.failures.lock().unwrap(), [failure]);
    let stages: HashSet<_> = reports
        .all()
        .iter()
        .map(|report| report["tags"]["stage"].to_string())
        .collect();
    assert_eq!(stages, ["\"push_registrations_load\"".to_owned()].into());

    *held.free.lock().unwrap() = true;
    assert_eq!(
        store.registration_state("device-1"),
        PushRegistrationState::Registered
    );
    assert_eq!(
        store.registration_state("device-2"),
        PushRegistrationState::Absent
    );
}

// ---------------------------------------------------------------- an agent that is slow to start

#[tokio::test(start_paused = true)]
async fn tells_of_a_task_that_prepares_for_long() {
    for case in cases("spawn-stall-watcher") {
        let clock = PausedClock::start();
        let stalls = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&stalls);
        let watcher = SpawnStallWatcher::new(
            Handle::current(),
            Box::new(move |task_id| kept.lock().unwrap().push(json!([task_id, clock.elapsed()]))),
        );
        for step in steps(&case, 0) {
            match step.name() {
                "preparing" => watcher.transition(step.text(1), true),
                "done" => watcher.transition(step.text(1), false),
                "wait" => wait(step.number(1), 500).await,
                "dispose" => watcher.dispose(),
                other => panic!("unknown step {other}"),
            }
        }
        case.assert_returns(&*stalls.lock().unwrap());
    }
}

/// A disk where nothing can be moved.
struct StuckFiles(Arc<MemoryFiles>);

impl Files for StuckFiles {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.0.read(path)
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        self.0.write(path, text)
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.0.create_folder(path)
    }

    fn rename(&self, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

#[test]
fn a_damaged_file_of_registrations_that_cannot_be_moved_is_still_reported() {
    let files = MemoryFiles::with(&std::collections::BTreeMap::new());
    files.create_folder(Path::new("/data")).unwrap();
    let path = Path::new("/data").join("mobile-push-registrations.json");
    files.write(&path, "{ half a file").unwrap();
    let reports = Arc::new(KeptReports::default());
    let store = PushRegistrationStore::new(
        Path::new("/data"),
        Arc::new(StuckFiles(Arc::clone(&files))),
        TestWrites::new(&files),
        Arc::clone(&reports) as _,
    );
    assert!(store.list().is_empty());
    assert_eq!(reports.all()[0]["name"], "PushRegistrationsCorruptError");
}

#[test]
fn a_send_that_failed_after_its_answer_does_not_bring_the_notification_back() {
    let mut ledger = PushClearLedger::default();
    let notification = |notified_at| OutstandingNotification {
        identity: identity("task-1"),
        notified_at,
        swimlane_id: None,
        bound_at_resolution: false,
    };
    ledger.record_dispatched("phone", "other", notification(1));
    ledger.forget_if_unchanged("phone", "gone", 1, Some(notification(1)));
    let left = ledger.outstanding_for_task("project-1", "task-1");
    assert_eq!(left.count(), 1);
}
