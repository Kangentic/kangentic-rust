//! The record of when each session worked, over a real project database in memory.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use jiff::tz::TimeZone;
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_shared_domain::activity_engine::ActivityDisposition;
use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshotRecentTransition, Session,
};
use rusqlite::{Connection, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{Step, json as answer, load, steps};
use crate::timers::ManualClock;
use crate::{
    ActivityIntervalRecorder, ActivityIntervalStore, IntervalAgent, IntervalError, IntervalHost,
    IntervalSweep, OpenIntervalInput, SessionActivityInterval, StoreWork,
};

fn project_database() -> Connection {
    let database = project_in_memory(&SystemStamps).unwrap();
    database.pragma_update(None, "foreign_keys", "OFF").unwrap();
    database
}

fn given(result: Result<impl Serialize, IntervalError>) -> Value {
    match result {
        Ok(value) => answer(value),
        Err(error) => Value::String(error.to_string()),
    }
}

fn run_store(database: &Connection, step: &Step, zone: &TimeZone) -> Value {
    let store = ActivityIntervalStore::new(database);
    match step.method.as_str() {
        "session" => {
            let ends: [Option<String>; 2] = [step.argument(1), step.argument(2)];
            database
                .execute(
                    "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, suspended_at, exited_at)
                     VALUES (?, 'task-a', 'claude_agent', 'claude', '/home/dev', '2026-01-01T00:00:00.000Z', ?, ?)",
                    params![step.text(0), ends[0], ends[1]],
                )
                .unwrap();
            Value::Null
        }
        "openInterval" => given(store.open_interval(&step.argument(0), &step.text(1))),
        "closeOpenInterval" => {
            given(store.close_open_interval(&step.text(0), step.argument(1), &step.text(2)))
        }
        "hasOpenInterval" => given(store.has_open_interval(&step.text(0))),
        "closeIntervalsLeftOpen" => {
            given(store.close_intervals_left_open(&step.argument::<HashSet<String>>(0), zone))
        }
        "getForTask" => given(store.for_task(&step.text(0), step.argument(1))),
        "getForSession" => given(store.for_session(&step.text(0))),
        "getActivityTotals" => given(store.activity_totals(step.argument(0), step.argument(1))),
        other => panic!("{other}"),
    }
}

#[test]
fn keeps_intervals_in_the_database() {
    for (fixture, zone) in [
        ("interval-store", "UTC"),
        ("interval-store-new-york", "America/New_York"),
    ] {
        let zone = TimeZone::get(zone).unwrap();
        for case in load(fixture) {
            let database = project_database();
            let answers: Vec<Value> = steps(&case)
                .iter()
                .map(|step| run_store(&database, step, &zone))
                .collect();
            case.assert_returns(&answers);
        }
    }
}

#[test]
fn reads_a_row_of_another_version() {
    for case in load("interval-odd-row") {
        let database = project_database();
        database
            .execute(
                "INSERT INTO session_activity_intervals
                   (session_id, task_id, disposition, state, previous_state, enter_trigger, started_ms, started_at, recorded_at, reason_kind, agent)
                 VALUES ('one', NULL, 'paused', 'dreaming', 'idle', 'x', 5, 'a', 'b', 'new-kind', 'someone')",
                [],
            )
            .unwrap();
        // And one that a version from before the reason and agent columns wrote.
        database
            .execute(
                "INSERT INTO session_activity_intervals
                   (session_id, task_id, disposition, state, previous_state, enter_trigger, started_ms, started_at, recorded_at)
                 VALUES ('one', NULL, 'idle', 'idle', 'thinking', 'x', 6, 'a', 'b')",
                [],
            )
            .unwrap();
        case.assert_returns(
            &ActivityIntervalStore::new(&database)
                .for_session("one")
                .unwrap(),
        );
    }
}

#[test]
fn sweeps_a_project_once() {
    let database = project_database();
    let open = |session_id: &str| {
        let step = Step {
            method: "openInterval".to_owned(),
            values: vec![
                json!({
                    "sessionId": session_id, "taskId": null, "disposition": "idle", "state": "idle",
                    "previousState": "thinking", "enterTrigger": "x", "startedMs": 5,
                }),
                json!("2026-01-01T00:00:00.000Z"),
            ],
        };
        assert_eq!(run_store(&database, &step, &TimeZone::UTC), Value::Null);
    };
    let is_open = |session_id: &str| {
        let store = ActivityIntervalStore::new(&database);
        store.has_open_interval(session_id).unwrap()
    };
    let mut sweep = IntervalSweep::default();
    open("one");
    open("live");
    sweep.run(
        "project",
        &database,
        &HashSet::from(["live".to_owned()]),
        &TimeZone::UTC,
    );
    assert!(!is_open("one"));
    assert!(is_open("live"));

    open("two");
    sweep.run(
        "project",
        &database,
        &HashSet::<String>::new(),
        &TimeZone::UTC,
    );
    assert!(is_open("two"));
    sweep.run(
        "another project",
        &database,
        &HashSet::<String>::new(),
        &TimeZone::UTC,
    );
    assert!(!is_open("two"));
}

/// A project whose sweep failed is not swept again either.
#[test]
fn does_not_sweep_again_after_a_failure() {
    let broken = Connection::open_in_memory().unwrap();
    let database = project_database();
    let store = ActivityIntervalStore::new(&database);
    let mut sweep = IntervalSweep::default();
    sweep.run(
        "project",
        &broken,
        &HashSet::<String>::new(),
        &TimeZone::UTC,
    );
    let step = Step {
        method: "openInterval".to_owned(),
        values: vec![
            json!({
                "sessionId": "one", "taskId": null, "disposition": "idle", "state": "idle",
                "previousState": "thinking", "enterTrigger": "x", "startedMs": 5,
            }),
            json!("2026-01-01T00:00:00.000Z"),
        ],
    };
    run_store(&database, &step, &TimeZone::UTC);
    sweep.run(
        "project",
        &database,
        &HashSet::<String>::new(),
        &TimeZone::UTC,
    );
    assert!(store.has_open_interval("one").unwrap());
}

/// The end of a span and the start of the next are one write to the disk. A start that fails takes no end back.
#[test]
fn writes_a_change_in_one_go_and_keeps_the_end_when_the_start_fails() {
    let database = project_database();
    let store = ActivityIntervalStore::new(&database);
    let started_at = |started_ms: f64| OpenIntervalInput {
        session_id: "one".to_owned(),
        task_id: None,
        disposition: ActivityDisposition::Active,
        state: ActivityState::Thinking,
        previous_state: ActivityState::Idle,
        enter_trigger: "x".to_owned(),
        started_ms: started_ms.into(),
        reason_kind: None,
        agent: IntervalAgent::Task,
    };
    let now = "2026-01-01T00:00:00.000Z";
    store.open_interval(&started_at(5.0), now).unwrap();
    let change = |ended_ms: f64, next_ms: f64| {
        store.in_one_go(|| {
            store.close_open_interval("one", ended_ms, "y")?;
            assert!(!database.is_autocommit(), "each write by itself");
            // Work that is part of a larger one waits for its end.
            store.in_one_go(|| store.open_interval(&started_at(next_ms), now))
        })
    };
    change(7.0, 7.0).unwrap();
    assert!(database.is_autocommit());
    assert_eq!(store.for_session("one").unwrap().len(), 2);
    assert!(store.has_open_interval("one").unwrap());

    assert!(change(9.0, f64::NAN).is_err());
    assert!(database.is_autocommit());
    assert_eq!(store.for_session("one").unwrap().len(), 2);
    assert!(!store.has_open_interval("one").unwrap());
}

/// A session manager that knows only what the script told it.
struct FakeSessions {
    facts: RefCell<HashMap<String, Value>>,
    database: Connection,
}

impl FakeSessions {
    fn fact<T: DeserializeOwned>(&self, name: &str, session_id: &str) -> Option<T> {
        let facts = self.facts.borrow();
        let value = facts.get(&format!("{name}:{session_id}"))?;
        serde_json::from_value(value.clone()).unwrap()
    }
}

impl IntervalHost for FakeSessions {
    fn session(&self, session_id: &str) -> Option<Session> {
        self.fact("session", session_id)
    }

    fn session_project_id(&self, session_id: &str) -> Option<String> {
        self.fact("project", session_id)
    }

    fn session_task_id(&self, session_id: &str) -> Option<String> {
        self.fact("task", session_id)
    }

    fn last_transition(&self, session_id: &str) -> Option<ActivityStatsSnapshotRecentTransition> {
        let transitions: Option<Vec<_>> = self.fact("transitions", session_id);
        transitions?.pop()
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.fact("reason", session_id)
    }

    fn with_store(&self, project_id: &str, work: StoreWork<'_>) -> Result<(), IntervalError> {
        if project_id != "project" {
            return Err(rusqlite::Error::InvalidPath("cannot open".into()).into());
        }
        work(&ActivityIntervalStore::new(&self.database))
    }
}

/// A change that the database could not keep leaves the record as it was, in the table and in memory.
#[test]
fn goes_on_from_the_last_row_that_was_kept() {
    let sessions = Rc::new(FakeSessions {
        facts: RefCell::default(),
        database: project_database(),
    });
    let database = &sessions.database;
    database
        .execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE empty_one (id INTEGER PRIMARY KEY);
             CREATE TABLE refused (id INTEGER REFERENCES empty_one(id) DEFERRABLE INITIALLY DEFERRED);",
        )
        .unwrap();
    let (clock, _timers) = ManualClock::with_timers();
    let recorder = ActivityIntervalRecorder::new(sessions.clone(), clock);
    let change = |from: &str, to: &str, ts: i64| {
        let transition = json!({
            "from": from, "to": to, "ts": ts, "trigger": to, "reasonKind": "turn-active",
        });
        let mut facts = sessions.facts.borrow_mut();
        facts.insert("transitions:one".to_owned(), json!([transition]));
        drop(facts);
        recorder.on_activity("one", serde_json::from_value(json!(to)).unwrap());
    };
    let by_shell = || {
        let reason = serde_json::from_value(
            json!({ "kind": "background-shell", "count": 1, "ids": ["b1"] }),
        );
        recorder.on_reason("one", ActivityState::Thinking, &reason.unwrap());
    };
    let rows = || {
        let rows = ActivityIntervalStore::new(database)
            .for_session("one")
            .unwrap();
        let row = |row: SessionActivityInterval| (row.enter_trigger, row.exit_trigger);
        rows.into_iter().map(row).collect::<Vec<_>>()
    };
    let text = |text: &str| Some(text.to_owned());
    {
        let mut facts = sessions.facts.borrow_mut();
        let session = json!({
            "id": "one", "taskId": "task-a", "projectId": "project", "pid": 1, "status": "running", "shell": "bash",
            "cwd": "/home/dev", "startedAt": "2026-01-01T00:00:00.000Z", "exitCode": null, "resuming": false, "agentSessionId": null,
        });
        facts.insert("session:one".to_owned(), session);
        facts.insert("project:one".to_owned(), json!("project"));
    }
    // The disk refuses only as the whole is kept, as a full one does.
    let refuses = |refuses: bool| {
        let change = if refuses {
            "CREATE TRIGGER refuse AFTER INSERT ON session_activity_intervals
             BEGIN INSERT INTO refused VALUES (1); END;"
        } else {
            "DROP TRIGGER refuse;"
        };
        database.execute_batch(change).unwrap();
    };

    refuses(true);
    change("idle", "thinking", 5);
    assert!(database.is_autocommit());
    refuses(false);
    by_shell();
    assert_eq!(rows(), [], "there is no span to split");

    change("idle", "thinking", 6);
    refuses(true);
    change("thinking", "idle", 7);
    refuses(false);
    assert_eq!(rows(), [("thinking".to_owned(), None)], "it still runs");
    refuses(true);
    by_shell();
    refuses(false);
    assert_eq!(rows(), [("thinking".to_owned(), None)], "no split was kept");
    by_shell();
    assert_eq!(
        rows(),
        [
            ("reason:background-shell".to_owned(), None),
            ("thinking".to_owned(), text("reason:background-shell")),
        ]
    );
}

#[test]
fn records_when_each_session_worked() {
    for case in load("interval-recorder") {
        let sessions = Rc::new(FakeSessions {
            facts: RefCell::default(),
            database: project_database(),
        });
        let (clock, timers) = ManualClock::with_timers();
        let recorder = ActivityIntervalRecorder::new(sessions.clone(), clock.clone());
        for step in steps(&case) {
            match step.method.as_str() {
                "set" => {
                    let mut facts = sessions.facts.borrow_mut();
                    facts.insert(step.text(0), step.argument(1));
                }
                "advance" => clock.advance(&timers, step.argument(0)),
                "activity" => {
                    recorder.on_activity(&step.text(0), step.argument::<ActivityState>(1))
                }
                "reason" => {
                    let reason: ActivityReason = step.argument(2);
                    recorder.on_reason(&step.text(0), step.argument(1), &reason);
                }
                "exit" => recorder.on_exit(&step.text(0)),
                "removed" => recorder.on_removed(&step.text(0), &step.argument::<Session>(1)),
                other => panic!("{other}"),
            }
        }
        let store = ActivityIntervalStore::new(&sessions.database);
        let rows = ["one", "two", "three"].map(|session_id| store.for_session(session_id).unwrap());
        case.assert_returns(&rows);
    }
}
