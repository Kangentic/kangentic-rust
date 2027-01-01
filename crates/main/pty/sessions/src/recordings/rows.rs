//! `fixtures/recordings/rows.ts`

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::pty_handle::{PtyExitedError, PtyHandle, PtyId, PtyKillError};
use kangentic_pty_lifecycle::session_row::SessionRow;
use kangentic_shared_types::{SessionEvent, SessionRecord, SessionStatus, SpawnSessionInput};
use serde::Deserialize;
use serde_json::{Value, json};

use super::load;
use crate::queue::{GatedInput, QueueGate, QueueHost, SessionQueue, is_column_exempt};
use crate::registry::{
    ManagedSession, SessionRegistry, SuspendedPlaceholderInput, decide_suspend_db_action,
    filter_cache_by_project, is_synthetic_session_event,
};
use crate::testing::{FakeMain, StoryLog, session_manager_reporter};

/// 2026-01-02T03:04:05.678Z
const NOW_MS: f64 = 1_767_323_045_678.0;

struct NumberedPty(Option<u32>);

impl PtyHandle for NumberedPty {
    fn pty_id(&self) -> PtyId {
        PtyId(1)
    }

    fn pid(&self) -> Option<u32> {
        self.0
    }

    fn columns(&self) -> u32 {
        120
    }

    fn rows(&self) -> u32 {
        30
    }

    fn write(&self, _: &str) {}

    fn resize(&self, _: u32, _: u32) -> Result<(), PtyExitedError> {
        Ok(())
    }

    fn kill(&self) -> Result<(), PtyKillError> {
        Ok(())
    }

    fn seal_user_input(&self) {}
}

/// A row with these fields, and for the others what the recorder puts there.
fn row(fields: &Value) -> ManagedSession {
    let mut all = json!({
        "id": "one", "taskId": "task-one", "projectId": "project-one", "status": "running",
        "shell": "/bin/bash", "cwd": "/home/dev/project", "commandCwd": "/home/dev/project",
        "startedAt": "2026-01-02T03:04:05.678Z", "exitSequence": ["\u{3}"],
    });
    for (name, value) in fields.as_object().unwrap() {
        all[name] = value.clone();
    }
    let session: ManagedSession = serde_json::from_value(all).unwrap();
    if let Some(pty) = fields.get("pty") {
        let pid = pty["pid"].as_u64().map(|pid| u32::try_from(pid).unwrap());
        *session.pty.borrow_mut() = Some(Rc::new(NumberedPty(pid)));
    }
    session
}

#[test]
fn a_row_is_shown_as_the_original_shows_it() {
    for case in load("newer/to-session") {
        case.assert_returns(&row(&case.argument(0)).to_session());
    }
}

fn is_placeholder(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

/// A placeholder's id is random.
fn named(mut value: Value) -> Value {
    match &mut value {
        Value::Array(values) => *values = values.drain(..).map(named).collect(),
        Value::Object(fields) => {
            if let Some(id) = fields.get_mut("id")
                && is_placeholder(id.as_str().unwrap())
            {
                *id = json!("placeholder");
            }
        }
        _ => {}
    }
    value
}

fn ids(rows: &[Rc<ManagedSession>]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            if is_placeholder(&row.id) {
                "placeholder".to_owned()
            } else {
                row.id.clone()
            }
        })
        .collect()
}

fn placeholder_input(input: &Value) -> SuspendedPlaceholderInput {
    let text = |name: &str| input[name].as_str().unwrap().to_owned();
    SuspendedPlaceholderInput {
        task_id: text("taskId"),
        project_id: text("projectId"),
        cwd: text("cwd"),
        start_blocked_reason: serde_json::from_value(input["startBlockedReason"].clone()).unwrap(),
        suspended_by: serde_json::from_value(input["suspendedBy"].clone()).unwrap(),
    }
}

#[test]
fn the_registry_answers_as_the_original_does() {
    for case in load("session-registry") {
        let registry = SessionRegistry::default();
        let steps: Vec<Vec<Value>> = case.argument(0);
        let answers: Vec<Value> = steps
            .iter()
            .map(|step| {
                let value = step.get(1).unwrap_or(&Value::Null);
                let text = value.as_str().unwrap_or_default();
                named(match step[0].as_str().unwrap() {
                    "set" => {
                        registry.set(row(value));
                        Value::Null
                    }
                    "delete" => json!(registry.delete(text)),
                    "has" => json!(registry.has(text)),
                    "ids" => json!(ids(&registry.values())),
                    "list" => json!(registry.list_sessions()),
                    "summaries" => json!(registry.list_managed_summaries()),
                    "counts" => json!([registry.session_counts(), registry.count_running()]),
                    "task" => json!([
                        registry.find_by_task_id(text).map(|row| row.id.clone()),
                        ids(&registry.list_by_task_id(text)),
                        registry
                            .find_live_session_by_task_id(text)
                            .map(|session| session.id),
                        registry.has_session_for_task(text),
                        registry.has_live_session_for_task(text),
                    ]),
                    "session" => json!([
                        registry.is_session_teardown_in_flight(text),
                        registry.session_project_id(text),
                        registry.session_task_id(text),
                        registry.session_agent_name(text),
                        registry.session_permission_mode(text),
                        registry.session(text).map(|session| session.status),
                    ]),
                    "placeholder" => json!(
                        registry
                            .register_suspended_placeholder(placeholder_input(value), NOW_MS)
                            .map(|row| row.to_session())
                    ),
                    other => panic!("{other}"),
                })
            })
            .collect();
        case.assert_returns(&answers);
    }
}

/// The original compares the objects themselves.
#[test]
fn a_row_is_found_by_what_it_is_and_not_by_its_id() {
    let registry = SessionRegistry::default();
    let first = registry.set(row(&json!({})));
    let second = registry.set(row(&json!({ "status": "queued" })));
    let first_row: Rc<dyn SessionRow> = first.clone();
    let second_row: Rc<dyn SessionRow> = second.clone();
    assert!(Rc::ptr_eq(&registry.row_of(&first_row).unwrap(), &first));
    assert!(Rc::ptr_eq(&registry.row_of(&second_row).unwrap(), &second));
    registry.delete("one");
    assert_eq!(
        registry.row_of(&second_row).unwrap().status.get(),
        SessionStatus::Queued
    );
    let stranger: Rc<dyn SessionRow> = Rc::new(row(&json!({})));
    assert!(registry.row_of(&stranger).is_none());
}

#[test]
fn a_suspend_changes_the_record_as_the_original_decides() {
    let blank: Value = json!({
        "id": "", "task_id": "", "session_type": "", "isolated_swimlane_id": null, "start_head_sha": null,
        "command": "", "cwd": "", "permission_mode": null, "prompt": null, "exit_code": null, "started_at": "",
        "suspended_at": null, "exited_at": null, "suspended_by": null, "launch_failed_at": null,
        "agent_never_ran_at": null, "conversation_missing_at": null, "prompt_owed_swimlane_id": null,
        "owed_messages": null, "queued_at": null, "start_blocked_reason": null, "total_cost_usd": null,
        "total_input_tokens": null, "total_output_tokens": null, "model_id": null, "model_display_name": null,
        "used_percentage": null, "applied_model": null, "applied_effort": null, "total_duration_ms": null,
        "tool_call_count": null, "lines_added": null, "lines_removed": null, "files_changed": null,
        "tool_breakdown": null, "compaction_count": 0, "last_pty_cols": null, "last_pty_rows": null,
        "result_tokens_read_at": null, "transcript_path": null, "cli_target": null,
    });
    for case in load("suspend-db-action") {
        let fields: Option<serde_json::Map<String, Value>> = case.argument(0);
        let record: Option<SessionRecord> = fields.map(|fields| {
            let mut record = blank.clone();
            record.as_object_mut().unwrap().extend(fields);
            serde_json::from_value(record).unwrap()
        });
        case.assert_returns(&decide_suspend_db_action(record.as_ref()));
    }
}

#[test]
fn a_cache_is_cut_to_one_project() {
    for case in load("cache-by-project") {
        let (cache, projects): (IndexMap<String, u32>, HashMap<String, String>) =
            (case.argument(0), case.argument(1));
        let project_of = |session_id: &str| projects.get(session_id).cloned();
        case.assert_returns(&filter_cache_by_project(
            cache,
            project_of,
            &case.argument::<String>(2),
        ));
    }
}

#[test]
fn an_event_the_app_made_is_told_from_a_hook() {
    for case in load("synthetic-event") {
        case.assert_returns(&is_synthetic_session_event(
            &case.argument::<SessionEvent>(0),
        ));
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QueueScript {
    max: Option<f64>,
    active: usize,
    starts: HashMap<String, Start>,
    steps: Vec<Vec<Value>>,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Start {
    Works((u64,)),
    Fails(u64, String),
}

struct Host {
    main: MainThread,
    log: StoryLog,
    active: Rc<Cell<usize>>,
    starts: HashMap<String, Start>,
}

impl QueueHost for Host {
    fn active_count(&self) -> usize {
        self.active.get()
    }

    fn is_shutting_down(&self) -> bool {
        false
    }

    fn spawn(&self, input: SpawnSessionInput) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.active.set(self.active.get() + 1);
        self.log.note(json!(["starts", input.id, input.command]));
        let (delay, failure) = match self.starts.get(&input.task_id).cloned() {
            Some(Start::Fails(delay, failure)) => (delay, Some(failure)),
            Some(Start::Works((delay,))) => (delay, None),
            None => (0, None),
        };
        let (main, log, active) = (self.main.clone(), self.log.clone(), self.active.clone());
        let end = move || match failure {
            Some(failure) => {
                active.set(active.get() - 1);
                Err(Caught::named("TypeError", &failure))
            }
            None => {
                log.note(json!(["started", input.id]));
                Ok(())
            }
        };
        if delay == 0 {
            // All of it runs within the call.
            let ended = end();
            return Box::pin(async { ended });
        }
        Box::pin(async move {
            main.sleep(Duration::from_millis(delay)).await;
            end()
        })
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GateScript {
    holds: Vec<String>,
    throws: Vec<String>,
}

struct Gate {
    script: GateScript,
    log: StoryLog,
}

impl Gate {
    fn check(&self, name: &str) -> Result<(), Caught> {
        if self.script.throws.iter().any(|throws| throws == name) {
            return Err(Caught::named("RangeError", &format!("{name} failed")));
        }
        Ok(())
    }

    fn holds(&self, input: &GatedInput<'_>) -> bool {
        !is_column_exempt(input) && self.script.holds.iter().any(|task| task == input.task_id)
    }
}

impl QueueGate for Gate {
    fn must_wait(&self, input: &GatedInput<'_>, queued: &[GatedInput<'_>]) -> Result<bool, Caught> {
        self.check("mustWait")?;
        let tasks: Vec<&str> = queued.iter().map(|input| input.task_id).collect();
        self.log.note(json!(["asked", input.task_id, tasks]));
        Ok(self.holds(input))
    }

    fn pick(&self, queued: &[GatedInput<'_>]) -> Result<Option<usize>, Caught> {
        self.check("pick")?;
        Ok(queued.iter().position(|input| !self.holds(input)))
    }

    fn count_blocked(&self, queued: &[GatedInput<'_>]) -> Result<usize, Caught> {
        self.check("countBlocked")?;
        Ok(queued.iter().filter(|input| self.holds(input)).count())
    }
}

fn queue_input(task_id: &str, fields: Option<&Value>) -> SpawnSessionInput {
    let mut input = json!({
        "id": format!("session-{task_id}"), "taskId": task_id, "projectId": "project-one",
        "command": format!("run {task_id}"), "cwd": "/home/dev", "startPath": "board",
    });
    for (name, value) in fields.and_then(Value::as_object).into_iter().flatten() {
        input[name] = value.clone();
    }
    serde_json::from_value(input).unwrap()
}

fn queue_step(queue: &Rc<SessionQueue>, host: &Host, step: &[Value]) -> Option<Value> {
    let limit = |max: &Value| max.as_f64().unwrap_or(f64::INFINITY);
    let text = |index: usize| step[index].as_str().unwrap();
    let start = || queue_input(text(2), step.get(3));
    match text(1) {
        "add" => queue.enqueue(start()),
        "remove" => return Some(json!(queue.remove(text(2)))),
        "replace" => return Some(json!(queue.replace_command(text(2), text(3)))),
        "freed" => queue.notify_slot_freed(),
        "max" => queue.set_max_concurrent(limit(&step[2])),
        "gate" => queue.set_gate(Rc::new(Gate {
            script: serde_json::from_value(step[2].clone()).unwrap(),
            log: host.log.clone(),
        })),
        "active" => host
            .active
            .set(usize::try_from(step[2].as_u64().unwrap()).unwrap()),
        "ask" if step[2].is_null() => return Some(json!(queue.should_queue(None))),
        "ask" => return Some(json!(queue.should_queue(Some(&(&start()).into())))),
        "blocks" => return Some(json!(queue.gate_blocks(&(&start()).into()))),
        "clear" => queue.clear(),
        "look" => {
            let ids: Vec<Option<String>> =
                queue.entries().into_iter().map(|input| input.id).collect();
            // Infinity is written as null.
            let max = queue.max_concurrent_sessions();
            return Some(json!([queue.len(), queue.blocked_count(), ids, max]));
        }
        other => panic!("{other}"),
    }
    None
}

#[test]
fn starts_wait_in_line_as_in_the_original() {
    for case in load("session-queue") {
        let script: QueueScript = case.argument(0);
        let fake = FakeMain::new();
        let host = Rc::new(Host {
            main: fake.main(),
            log: fake.log.clone(),
            active: Rc::new(Cell::new(script.active)),
            starts: script.starts,
        });
        let weak: Weak<Host> = Rc::downgrade(&host);
        let queue = Rc::new(SessionQueue::new(
            weak,
            fake.main(),
            session_manager_reporter(&fake.log),
            script.max.unwrap_or(f64::INFINITY),
        ));
        fake.log.with_lines(|| {
            let mut now = 0;
            for step in &script.steps {
                let at = step[0].as_u64().unwrap();
                if at > now {
                    fake.advance(at - now);
                    now = at;
                }
                if let Some(answer) = queue_step(&queue, &host, step) {
                    fake.log.note(json!([step[1], answer]));
                }
            }
            fake.advance(10_000);
            fake.log
                .note(json!(["ends", queue.len(), host.active.get()]));
        });
        case.assert_returns(&fake.log.take());
    }
}

/// The original's flag is the app's own, so no recording turns it on.
#[test]
fn nothing_starts_while_the_app_quits() {
    struct Quitting(RefCell<Vec<Option<String>>>);

    impl QueueHost for Quitting {
        fn active_count(&self) -> usize {
            0
        }

        fn is_shutting_down(&self) -> bool {
            true
        }

        fn spawn(&self, input: SpawnSessionInput) -> LocalBoxFuture<'static, Result<(), Caught>> {
            self.0.borrow_mut().push(input.id);
            Box::pin(async { Ok(()) })
        }
    }

    let fake = FakeMain::new();
    let host = Rc::new(Quitting(RefCell::default()));
    let weak: Weak<Quitting> = Rc::downgrade(&host);
    let reporter = session_manager_reporter(&fake.log);
    let queue = Rc::new(SessionQueue::new(weak, fake.main(), reporter, 5.0));
    queue.enqueue(queue_input("a", None));
    queue.notify_slot_freed();
    fake.advance(10);
    assert!(host.0.borrow().is_empty());
    assert_eq!(queue.len(), 1);
}
