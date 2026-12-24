use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use kangentic_db_repositories::AutomationRunRepository;
use kangentic_shared_content::automations::manifest::automation_move_target_name;
use kangentic_shared_domain::workflows::Route;
use kangentic_shared_types::{ColumnAutomation, HostMemorySample, Number, Swimlane, TextMatchSource};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{cases, timers};
use crate::app::{AutomationRules, HostMemory, MemoryHeadroom};
use crate::{
    AgentEfforts, GateHold, GateMemoryReading, HeldMove, HeldMoveKind, MAX_WORKFLOW_TASKS, PACE_MS,
    RecoveryEntry, RecoveryStates, StepExitConditionHold, StepExitRow, TURN_WAIT_MS,
    WORKFLOW_NEEDS_OWNER_LINE, WORKFLOW_NO_CHANGES_LINE, WORKING_WAIT_MS, WorkflowMemoryGate,
    column_exit_rows, describe_step_route, forward_move_row_names, is_send_back_only, needs_owner_question,
    no_changes_reason, step_exit_verdict, workflow_agent_session_record, workflow_blocker_conditions,
    workflow_step_condition,
};

/// The columns the recordings are about: the default board, with an id that reads as the name.
fn board() -> Vec<Swimlane> {
    cases("board")[0].argument(0)
}

fn column(board: &[Swimlane], id: &str) -> Swimlane {
    board.iter().find(|column| column.id == id).unwrap().clone()
}

#[derive(Deserialize)]
struct RouteFields {
    route_start_swimlane_id: Option<String>,
    route_last_swimlane_id: Option<String>,
    skipped_swimlane_ids: Vec<String>,
}

impl RouteFields {
    fn route(&self) -> Route<'_> {
        Route {
            start: self.route_start_swimlane_id.as_deref(),
            last: self.route_last_swimlane_id.as_deref(),
            skipped: &self.skipped_swimlane_ids,
        }
    }
}

#[test]
fn the_constants_are_the_originals() {
    for case in cases("constants") {
        case.assert_returns(&(
            MAX_WORKFLOW_TASKS,
            Number::from(PACE_MS),
            Number::from(TURN_WAIT_MS),
            Number::from(WORKING_WAIT_MS),
            WORKFLOW_NEEDS_OWNER_LINE,
            WORKFLOW_NO_CHANGES_LINE,
        ));
    }
}

#[test]
fn a_final_line_names_a_question_or_a_reason() {
    for case in cases("final-lines") {
        let reply: Option<String> = case.argument(0);
        case.assert_returns(&(
            needs_owner_question(reply.as_deref()),
            no_changes_reason(reply.as_deref()),
        ));
    }
}

#[test]
fn a_step_is_asked_about_in_the_originals_words() {
    let board = board();
    for case in cases("step-route") {
        let fields: RouteFields = case.argument(0);
        case.assert_returns(&describe_step_route(
            &board,
            fields.route(),
            &case.argument::<String>(1),
        ));
    }
    for case in cases("step-condition") {
        let fields: RouteFields = case.argument(3);
        let route = describe_step_route(&board, fields.route(), &case.argument::<String>(2));
        let asked = Swimlane {
            name: case.argument(0),
            description: case.argument(1),
            ..board[0].clone()
        };
        case.assert_returns(&workflow_step_condition(&asked, &route, case.argument(4)));
    }
    for case in cases("blocker-conditions") {
        let (name, base): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&workflow_blocker_conditions(&name, &base));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedExit {
    final_line: String,
    source: TextMatchSource,
    target: Option<String>,
    condition_hold: Option<StepExitConditionHold>,
}

#[test]
fn the_last_line_decides_where_a_column_moves_its_tasks() {
    let board = board();
    let code_review = column(&board, "code-review");
    for case in cases("step-exit-verdict") {
        let rows: Vec<StepExitRow> = case
            .argument::<Vec<RecordedExit>>(0)
            .into_iter()
            .map(|row| StepExitRow {
                final_line: row.final_line,
                source: row.source,
                target: row.target.map(|id| column(&board, &id)),
                condition_hold: row.condition_hold,
            })
            .collect();
        let reply: Option<String> = case.argument(1);
        case.assert_returns(&(
            is_send_back_only(&code_review, &rows),
            step_exit_verdict(&code_review, &rows, reply.as_deref(), false),
            step_exit_verdict(&code_review, &rows, reply.as_deref(), true),
        ));
    }
}

/// Whether a row has a final line, the id of the column it moves to, and why there is none.
type RowAnswers = (bool, Option<String>, Option<String>);

/// Answers what the original's automations answered for each row.
struct RecordedRules {
    rows: Vec<(ColumnAutomation, RowAnswers)>,
}

/// Finds the target through the row's configuration, because `resolve_move_target` is not told the row.
impl AutomationRules for RecordedRules {
    fn has_condition(&self, _: &ColumnAutomation) -> bool {
        panic!("no exit row asks this")
    }

    fn is_frequency_spent(
        &self,
        _: &ColumnAutomation,
        _: &AutomationRunRepository<'_>,
        _: &str,
    ) -> crate::error::Result<bool> {
        panic!("no exit row asks this")
    }

    fn has_final_line(&self, row: &ColumnAutomation) -> bool {
        self.rows
            .iter()
            .find(|(known, _)| known.id == row.id)
            .unwrap()
            .1
            .0
    }

    fn resolve_move_target(
        &self,
        columns: &[Swimlane],
        _: &str,
        requested: Option<&str>,
        _: Option<Route<'_>>,
    ) -> Result<Swimlane, String> {
        let requested_by = |row: &ColumnAutomation| {
            let row_type = row.r#type.known().unwrap();
            automation_move_target_name(row_type, &row.config).map(str::to_owned)
        };
        let (_, (_, target, refusal)) = self
            .rows
            .iter()
            .find(|(row, _)| {
                row.r#type.as_str() == "move_to_column" && requested_by(row).as_deref() == requested
            })
            .unwrap();
        match target {
            Some(id) => Ok(column(columns, id)),
            None => Err(refusal.clone().unwrap()),
        }
    }
}

#[test]
fn a_columns_automations_become_the_exits_of_its_step() {
    let board = board();
    for case in cases("column-exit-rows") {
        let rows: Vec<ColumnAutomation> = case.argument(0);
        let from = column(&board, &case.argument::<String>(1));
        let fields: Option<RouteFields> = case.argument(2);
        let route = fields.as_ref().map(RouteFields::route);
        let answers: Vec<RowAnswers> = case.argument(3);
        let rules = RecordedRules {
            rows: rows.iter().cloned().zip(answers).collect(),
        };
        let hold = |row: &ColumnAutomation| {
            row.condition.as_ref()?;
            Some(StepExitConditionHold::Unasked {
                row_name: row.name.clone(),
            })
        };
        let exits: Vec<Value> = column_exit_rows(&rules, &rows, &board, &from, route, hold)
            .into_iter()
            .map(|row| {
                let held_by = row.condition_hold.map(|hold| match hold {
                    StepExitConditionHold::Unasked { row_name }
                    | StepExitConditionHold::NotMet { row_name, .. } => row_name,
                });
                json!([
                    row.final_line,
                    row.source,
                    row.target.map(|target| target.id),
                    held_by
                ])
            })
            .collect();
        let forward = forward_move_row_names(&rules, &rows, &board, &from, route);
        case.assert_returns(&(exits, forward));
    }
}

/// Answers what the original's host memory answered for the sample at hand.
#[derive(Default)]
struct RecordedMemory(RefCell<(Option<MemoryHeadroom>, bool)>);

impl HostMemory for RecordedMemory {
    fn headroom(&self, _: &HostMemorySample) -> Option<MemoryHeadroom> {
        self.0.borrow().0
    }

    fn is_low(&self, _: MemoryHeadroom, _: bool) -> bool {
        self.0.borrow().1
    }
}

fn reading_json(reading: GateMemoryReading) -> Value {
    json!({ "low": reading.low, "freeBytes": reading.free_bytes })
}

#[test]
fn the_memory_gate_lets_one_start_go_at_a_time() {
    for case in cases("memory-gate") {
        let mut now = 1_000_000.0;
        let memory = Rc::new(RecordedMemory::default());
        let mut gate = WorkflowMemoryGate::new(memory.clone());
        let mut answers = Vec::new();
        for event in case.argument::<Vec<Vec<Value>>>(0) {
            let first = event[1].as_str().unwrap_or_default();
            match event[0].as_str().unwrap() {
                "wait" => now += event[1].as_f64().unwrap(),
                "ask" => {
                    answers.push(match gate.try_acquire(first, event[2].as_str().unwrap(), now) {
                        Ok(()) => json!({ "go": true }),
                        Err(GateHold::MemoryLow) => json!({ "go": false, "why": "memory-low" }),
                        Err(GateHold::Queued) => json!({ "go": false, "why": "queued" }),
                    });
                    continue;
                }
                "thinking" => gate.note_thinking(first),
                "release" => gate.release(first),
                "drop" => gate.drop_key(first),
                "sample" => {
                    let headroom = match event[2]["kind"].as_str() {
                        Some("bytes") => Some(MemoryHeadroom::Bytes {
                            remaining_bytes: event[2]["remainingBytes"].as_f64().unwrap().into(),
                            limit_bytes: event[2]["limitBytes"].as_f64().unwrap().into(),
                        }),
                        Some(_) => Some(MemoryHeadroom::Level {
                            low: event[2]["low"].as_bool().unwrap(),
                        }),
                        None => None,
                    };
                    *memory.0.borrow_mut() = (headroom, event[3].as_bool().unwrap());
                    gate.on_sample(&serde_json::from_value(event[1].clone()).unwrap(), now);
                }
                other => panic!("no event {other}"),
            }
            answers.push(reading_json(gate.reading(now)));
        }
        case.assert_returns(&answers);
    }
}

#[test]
fn an_agents_effort_is_kept_while_its_session_runs() {
    for case in cases("agent-efforts") {
        let efforts = AgentEfforts::default();
        let mut answers = Vec::new();
        for event in case.argument::<Vec<Vec<Option<String>>>>(0) {
            let session_id = event[1].as_deref().unwrap();
            match event[0].as_deref().unwrap() {
                "record" => efforts.record(session_id, event[2].as_deref()),
                "forget" => efforts.forget(session_id),
                _ => {}
            }
            answers.push(efforts.get(session_id));
        }
        case.assert_returns(&answers);
    }
}

#[test]
fn a_workflow_agents_conversation_reads_as_a_session() {
    for case in cases("agent-record") {
        case.assert_returns(&workflow_agent_session_record(case.argument(0)));
    }
}

fn recovery_entry(task_id: &str, values: &Value) -> RecoveryEntry {
    let text = |key: &str, other: &str| values[key].as_str().unwrap_or(other).to_owned();
    RecoveryEntry {
        project_id: "home".to_owned(),
        task_id: task_id.to_owned(),
        workflow_id: text("workflowId", "one"),
        column_id: text("columnId", "executing"),
        session_id: text("sessionId", &format!("session-{task_id}")),
        attempt_index: 0,
        counted_nudges: 0,
        counted_since_notice: 0,
        notice_sent: false,
        started_at: 0.0,
        working_wait: false,
        hold_until: None,
        verdict: None,
        pending_nudge: None,
        last_turn_from_nudge: false,
        restarted_at: None,
        memory_hold_noted: false,
        siblings_told_through: None,
        timer: None,
        in_flight: values["inFlight"].as_bool().unwrap_or(false),
    }
}

#[test]
fn recovery_keeps_an_entry_for_each_task() {
    for case in cases("recovery-state") {
        let (timers, clock) = timers();
        let states = RecoveryStates::new(timers.clone());
        let seen: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut answers = Vec::new();
        for event in case.argument::<Vec<Vec<Value>>>(0) {
            seen.borrow_mut().clear();
            let id = event[1].as_str().unwrap_or_default().to_owned();
            match event[0].as_str().unwrap() {
                "listen" => {
                    let seen = seen.clone();
                    let listener: Rc<dyn Fn(&str)> =
                        Rc::new(move |task_id| seen.borrow_mut().push(json!(["forgot", task_id])));
                    states.set_forget_listener((!id.is_empty()).then_some(listener));
                }
                "entry" => {
                    let mut entry = recovery_entry(&id, &event[2]);
                    entry.timer = event.get(3).map(|after| {
                        let seen = seen.clone();
                        timers.after(Duration::from_millis(after.as_u64().unwrap()), move || {
                            seen.borrow_mut().push(json!(["fired", id]));
                        })
                    });
                    states.set_entry(Rc::new(RefCell::new(entry)));
                }
                "hold" => states.set_held_move(
                    &id,
                    HeldMove {
                        column_id: "executing".to_owned(),
                        session_id: "s".to_owned(),
                        kind: HeldMoveKind::Row,
                        row_id: Some("r".to_owned()),
                        target_name: Some("Testing".to_owned()),
                    },
                ),
                "unhold" => states.clear_held_move(&id),
                "forget" => states.forget(&id),
                "cancel" => states.cancel_workflow(&id),
                "tick" => {
                    clock.0.set(clock.0.get() + event[1].as_f64().unwrap());
                    timers.run_due();
                }
                other => panic!("no event {other}"),
            }
            let tasks: Vec<Value> = ["a", "b", "c"]
                .iter()
                .map(|task_id| {
                    json!([
                        states
                            .entry(task_id)
                            .map(|entry| entry.borrow().column_id.clone()),
                        states.is_under_recovery(task_id),
                        states.held_move(task_id).and_then(|held| held.target_name),
                    ])
                })
                .collect();
            let task_of = |session_id: &str| {
                states
                    .entry_for_session(session_id)
                    .map(|entry| entry.borrow().task_id.clone())
            };
            answers.push(json!([
                *seen.borrow(),
                tasks,
                task_of("session-a"),
                task_of("shared")
            ]));
        }
        case.assert_returns(&answers);
    }
}
