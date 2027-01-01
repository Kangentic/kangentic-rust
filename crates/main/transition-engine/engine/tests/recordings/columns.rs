use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use kangentic_db_repositories::{CappedColumnTask, RepositoryError};
use kangentic_shared_content::automations::filter::{has_task_filter, matches_task_filter};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    AutomationTrigger, BoardProfile, ColumnAutomation, Number, Swimlane, Task,
};
use kangentic_transition_engine::sessions::session_isolation::{
    resolve_force_fresh, resolve_isolated_swimlane_id, resolve_session_target,
};
use kangentic_transition_engine::spawn::column_capacity::{
    ColumnCapacityGate, ColumnCapacityReads, ColumnHolder, GatedStart, column_key, column_room,
    order_by_column_line,
};
use kangentic_transition_engine::spawn::column_strategy::{
    RowGuards, apply_profile_to_lane, find_task_profile, is_move_between_agent_columns,
    resolve_column_message, resolve_column_strategy, resolve_effective_auto_command,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::cases;
use super::harness::{Written, assert_written};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capped {
    task_id: String,
    swimlane_id: String,
    swimlane_name: String,
    max_agents: Number,
    position: Number,
}

impl From<Capped> for CappedColumnTask {
    fn from(row: Capped) -> Self {
        Self {
            task_id: row.task_id,
            swimlane_id: row.swimlane_id,
            swimlane_name: row.swimlane_name,
            max_agents: row.max_agents,
            position: row.position,
        }
    }
}

fn capped_rows(rows: Vec<Capped>) -> Vec<CappedColumnTask> {
    rows.into_iter().map(Into::into).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Holder {
    project_id: String,
    task_id: String,
    session_id: Option<String>,
}

/// A queued start, with the fields the session queue's `isColumnExempt` reads.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Queued {
    project_id: String,
    task_id: String,
    #[serde(default)]
    transient: bool,
    workflow_id: Option<String>,
    shell_for: Option<Value>,
}

impl Queued {
    fn start(&self) -> GatedStart<'_> {
        GatedStart {
            project_id: &self.project_id,
            task_id: &self.task_id,
            column_exempt: self.transient || self.workflow_id.is_some() || self.shell_for.is_some(),
        }
    }
}

struct Reads<'a> {
    tasks: HashMap<String, Option<Vec<Capped>>>,
    holders: Vec<Holder>,
    read: &'a RefCell<Vec<String>>,
}

impl ColumnCapacityReads for Reads<'_> {
    fn list_capped_tasks(
        &self,
        project_id: &str,
    ) -> Result<Option<Vec<CappedColumnTask>>, RepositoryError> {
        self.read.borrow_mut().push(project_id.to_owned());
        Ok(self
            .tasks
            .get(project_id)
            .cloned()
            .flatten()
            .map(capped_rows))
    }

    fn list_holders(&self) -> Vec<ColumnHolder> {
        self.read.borrow_mut().push("holders".to_owned());
        self.holders
            .iter()
            .map(|holder| ColumnHolder {
                project_id: holder.project_id.clone(),
                task_id: holder.task_id.clone(),
                session_id: holder.session_id.clone(),
            })
            .collect()
    }
}

#[test]
fn the_gate_answers_the_queue() {
    for case in cases("column-capacity-gate") {
        let read = RefCell::new(Vec::new());
        let gate = ColumnCapacityGate::new(Reads {
            tasks: case.argument(0),
            holders: case.argument(1),
            read: &read,
        });
        let start: Queued = case.argument(2);
        let waiting: Vec<Queued> = case.argument(3);
        let waiting: Vec<GatedStart<'_>> = waiting.iter().map(Queued::start).collect();
        let ask = |answer: Value| json!({ "answer": answer, "reads": read.take() });
        case.assert_returns(&json!({
            "mustWait": ask(json!(gate.must_wait(&start.start(), &waiting).unwrap())),
            // The original answers -1 when none can start.
            "pick": ask(gate.pick(&waiting).unwrap().map_or(json!(-1), |index| json!(index))),
            "countBlocked": ask(json!(gate.count_blocked(&waiting).unwrap())),
        }));
    }
}

/// The session queue catches the error and admits the start.
#[test]
fn a_limit_that_cannot_be_read_is_an_error() {
    struct Broken;
    impl ColumnCapacityReads for Broken {
        fn list_capped_tasks(
            &self,
            _: &str,
        ) -> Result<Option<Vec<CappedColumnTask>>, RepositoryError> {
            Err(RepositoryError::Failed("database is locked".to_owned()))
        }
        fn list_holders(&self) -> Vec<ColumnHolder> {
            Vec::new()
        }
    }
    let gate = ColumnCapacityGate::new(Broken);
    let start = GatedStart {
        project_id: "project",
        task_id: "task",
        column_exempt: false,
    };
    assert!(gate.must_wait(&start, &[]).is_err());
    assert!(gate.pick(&[start]).is_err());
    assert!(gate.count_blocked(&[start]).is_err());
}

/// The queue lets the tasks of a project in that it cannot ask, and somebody can read why the limit did not hold.
#[test]
fn says_in_the_log_that_a_project_which_is_not_open_is_not_held_back() {
    struct Closed;
    impl ColumnCapacityReads for Closed {
        fn list_capped_tasks(
            &self,
            _: &str,
        ) -> Result<Option<Vec<CappedColumnTask>>, RepositoryError> {
            Ok(None)
        }
        fn list_holders(&self) -> Vec<ColumnHolder> {
            Vec::new()
        }
    }
    let written = Written::listen();
    let gate = ColumnCapacityGate::new(Closed);
    let start = GatedStart {
        project_id: "project-closed",
        task_id: "task",
        column_exempt: false,
    };
    assert!(!gate.must_wait(&start, &[]).unwrap());
    assert_written(
        &written.take(),
        "WARN [ColumnCapacity] project project- is not open; admitting its tasks",
    );
}

/// A profile that a teammate renamed changes nothing without a word.
#[test]
fn says_in_the_log_that_a_task_names_a_profile_nobody_has() {
    let written = Written::listen();
    let found = find_task_profile(&[], Some("gone-profile-of-a-teammate"), Some("lost-task-1"));
    assert!(found.is_none());
    assert_written(
        &written.take(),
        "WARN [column-strategy] Task lost-tas references unknown profile gone-pro - falling back to the columns' \
         own settings. The profile was likely renamed away or deleted by a teammate.",
    );
}

#[test]
fn starts_go_in_the_order_of_their_column() {
    for case in cases("order-by-column-line") {
        let inputs: Vec<Value> = case.argument(0);
        let ordered = order_by_column_line(
            inputs,
            &capped_rows(case.argument(1)),
            |input| input["task"]["id"].as_str().unwrap(),
            |input| input["waiting"] == true,
        );
        let ids: Vec<&Value> = ordered.iter().map(|input| &input["task"]["id"]).collect();
        case.assert_returns(&ids);
    }
}

#[test]
fn a_column_has_room_for_so_many() {
    #[derive(Deserialize)]
    struct Column {
        id: String,
        max_agents: Option<Number>,
    }
    for case in cases("column-room") {
        let column: Column = case.argument(0);
        let claimed: HashSet<String> = case.argument(2);
        let room = column_room(
            &column.id,
            column.max_agents,
            &capped_rows(case.argument(1)),
            &claimed,
        );
        assert_eq!(room.is_infinite(), column.max_agents.is_none());
        // Infinity is `null` in a recording, and in `serde_json`.
        case.assert_returns(&room);
    }
    for case in cases("column-key") {
        let [project_id, swimlane_id]: [String; 2] = [case.argument(0), case.argument(1)];
        case.assert_returns(&column_key(&project_id, &swimlane_id));
    }
}

#[test]
fn finds_the_profile_of_a_task() {
    for case in cases("find-task-profile") {
        let profiles: Option<Vec<BoardProfile>> = case.argument(0);
        let [profile_id, task_id]: [Option<String>; 2] = [case.argument(1), case.argument(2)];
        case.assert_returns(&find_task_profile(
            &profiles.unwrap_or_default(),
            profile_id.as_deref(),
            task_id.as_deref(),
        ));
    }
}

#[test]
fn lays_a_profile_over_a_column() {
    for case in cases("resolve-column-strategy") {
        let lane: Option<Swimlane> = case.argument(0);
        let profile: Option<BoardProfile> = case.argument(1);
        let columns: Option<Vec<Swimlane>> = case.argument(2);
        case.assert_returns(&resolve_column_strategy(
            lane.as_ref(),
            profile.as_ref(),
            columns.as_deref(),
        ));
    }
    for case in cases("apply-profile-to-lane") {
        let lane: Option<Swimlane> = case.argument(0);
        let profile: Option<BoardProfile> = case.argument(1);
        let columns: Option<Vec<Swimlane>> = case.argument(2);
        case.assert_returns(&apply_profile_to_lane(
            lane.as_ref(),
            profile.as_ref(),
            columns.as_deref(),
        ));
    }
}

#[test]
fn tells_a_move_between_agent_columns() {
    for case in cases("is-move-between-agent-columns") {
        let [from_lane, to_lane]: [Option<Swimlane>; 2] = [case.argument(0), case.argument(1)];
        let profile: Option<BoardProfile> = case.argument(2);
        case.assert_returns(&is_move_between_agent_columns(
            from_lane.as_ref(),
            to_lane.as_ref(),
            profile.as_ref(),
        ));
    }
}

/// Stands in for `src/main/automations/row-guards.ts`, which `automations` ports.
struct Guards;

impl RowGuards for Guards {
    fn has_guard(&self, row: &ColumnAutomation) -> bool {
        has_task_filter(row.filter.as_ref()) || self.has_guard_besides_task_lines(row)
    }

    fn has_guard_besides_task_lines(&self, row: &ColumnAutomation) -> bool {
        let is_set =
            |text: &Option<String>| text.as_deref().is_some_and(|text| !trim(text).is_empty());
        is_set(&row.condition)
            || (row.trigger == AutomationTrigger::TurnEnd && is_set(&row.final_line))
            || row.max_runs.is_some()
    }

    fn row_matches_task_filter(&self, row: &ColumnAutomation, task: &Task) -> bool {
        matches_task_filter(row.filter.as_ref(), task.priority, &task.labels)
    }
}

#[test]
fn picks_the_message_of_a_column() {
    for case in cases("resolve-column-message") {
        let automations: Vec<ColumnAutomation> = case.argument(0);
        let task: Option<Task> = case.argument(1);
        case.assert_returns(&resolve_column_message(
            &automations,
            task.as_ref(),
            &Guards,
        ));
    }
    for case in cases("resolve-effective-auto-command") {
        let [task, column]: [Option<String>; 2] = [case.argument(0), case.argument(1)];
        case.assert_returns(&resolve_effective_auto_command(
            task.as_deref(),
            column.as_deref(),
        ));
    }
}

#[test]
fn tells_which_session_a_column_runs() {
    for case in cases("session-isolation") {
        let lane: Option<Swimlane> = case.argument(0);
        case.assert_returns(&json!({
            "target": resolve_session_target(lane.as_ref()),
            "isolatedSwimlaneId": resolve_isolated_swimlane_id(lane.as_ref()),
            "forceFresh": resolve_force_fresh(lane.as_ref()),
        }));
    }
}
