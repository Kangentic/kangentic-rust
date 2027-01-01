//! A column's automations, told again on the port. What runs the rows is made up here: it does with a group what
//! the original's `runAutomations` did in `fixtures/recordings/automations.ts`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    AutomationRepository, AutomationRunRepository, SwimlaneRepository, TaskRepository,
};
use kangentic_port_fixtures::Case;
use kangentic_shared_content::automations::final_line_match::match_final_line;
use kangentic_shared_types::{
    AutomationRunStatus, AutomationTrigger, ColumnAutomation, Swimlane, Task,
};
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::transition_engine::{
    AutomationGroup, AutomationRunner, ColumnAutomations, ConditionCall, ConditionGap,
    ConditionGapCause, ConditionInput, GroupColumns, GroupOptions, HeldRow,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::cases;
use super::cleanup_world::NoFailures;
use super::engine::{AgentFacts, Notes, OutsideFacts, World, sorted};
use super::harness::{TestRows, select, stated, wait_for};

const TASK: &str = "task-1234567890";
/// The card of every story. Its agent runs.
const CARD: [&str; 3] = [
    "INSERT INTO tasks (id, title, description, swimlane_id, position, created_at, updated_at, display_id,
        worktree_path, branch_name)
     VALUES ('task-1234567890', 'Fix the login', 'It loses the text.', '00000000-0000-4000-8000-000000000003',
        0, 't', 't', 12, '/repo/.kangentic/worktrees/12', 'fix-login')",
    "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at)
     VALUES ('session-1', 'task-1234567890', 'claude_agent', 'claude', '/repo', '2026-12-01T00:00:00.000Z')",
    "UPDATE tasks SET session_id = 'session-1', labels = '[\"ui\"]', pr_url = 'http://pr/7', pr_state = 'open'
     WHERE id = 'task-1234567890'",
];

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    met: bool,
    reason: Option<String>,
    call_id: Option<String>,
}

type Answers = IndexMap<String, Answer>;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Conditions {
    Answers(Answers),
    #[serde(rename_all = "camelCase")]
    Gap {
        reason: String,
        cause: String,
        call_id: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Run {
    column: String,
    trigger: AutomationTrigger,
    from: Option<String>,
    to: Option<String>,
    only_ids: Option<HashSet<String>>,
    #[serde(default)]
    only_rows_needing_agent: bool,
    #[serde(default)]
    delivered: HashMap<String, String>,
    answers: Option<Answers>,
    #[serde(default, deserialize_with = "stated")]
    reply: Option<Option<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Again {
    row: String,
    #[serde(default, deserialize_with = "stated")]
    reply: Option<Option<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    column: String,
    trigger: AutomationTrigger,
    rows: Vec<String>,
    from: Option<String>,
    to: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Failed {
    run: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Run(Run),
    Again(Again),
    First(String),
    Check(Check),
    Failed(Failed),
    Sql(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Story {
    #[serde(default)]
    sql: Vec<String>,
    #[serde(default)]
    config: Map<String, Value>,
    #[serde(default)]
    on_host: bool,
    dev_port: Option<u16>,
    conditions: Option<Conditions>,
    steps: Vec<Step>,
}

fn outcome(
    run_id: &str,
    row: &ColumnAutomation,
    column: &str,
    status: AutomationRunStatus,
    detail: &str,
) -> Value {
    json!({
        "runId": run_id, "automationId": row.id, "name": row.name, "type": row.r#type, "columnName": column,
        "status": status, "detail": detail,
    })
}

fn summary(outcomes: Vec<Value>) -> Value {
    json!({ "outcomes": outcomes, "failures": [], "startedAgent": false })
}

struct FakeRunner {
    rows: Rc<TestRows>,
    notes: Notes,
    conditions: Option<Conditions>,
    /// How runs ended whose rows are not written yet.
    parked: RefCell<HashMap<String, String>>,
}

impl FakeRunner {
    /// Writes one run, as `run` finds it.
    fn write(
        &self,
        run_id: &str,
        row: &ColumnAutomation,
        status: AutomationRunStatus,
        detail: &str,
        more: &Written,
    ) {
        let answer = more.answer.as_ref();
        let met = |met: bool| i64::from(met);
        let word = |value: Value| value.as_str().unwrap().to_owned();
        let kind = word(json!(row.r#type));
        let trigger = word(json!(row.trigger));
        let values = rusqlite::params![
            run_id,
            row.id,
            row.name,
            kind,
            TASK,
            row.swimlane_id,
            trigger,
            status.as_str(),
            detail,
            answer.map(|answer| met(answer.met)),
            answer.and_then(|answer| answer.reason.as_deref()),
            more.final_line_met.map(met),
            more.call_id,
        ];
        let sql =
            "INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id,
            trigger, status, detail, condition_met, condition_reason, final_line_met, background_call_id,
            started_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 't')";
        let rows: &dyn ProjectRows = &*self.rows;
        rows.read(|connection, _| {
            connection.execute(sql, values).unwrap();
            Ok(())
        })
        .unwrap();
    }
}

/// What a run's row says of its guards.
#[derive(Default)]
struct Written {
    answer: Option<Answer>,
    final_line_met: Option<bool>,
    call_id: Option<String>,
}

impl AutomationRunner for FakeRunner {
    type Options = ();
    type Limits = u32;
    type Answers = Answers;
    type Summary = Value;

    const SENT_WITH_THE_MOVE: &'static str = "Sent with the move.";

    fn run(&self, group: AutomationGroup<Self>) -> LocalBoxFuture<'_, Result<Value, Caught>> {
        Box::pin(async move {
            let mut answers = group.condition_answers.clone().unwrap_or_default();
            let mut unchecked = ("The condition was not checked.".to_owned(), None);
            let mut asked = group.automations.clone();
            asked.retain(|row| row.condition.is_some() && !answers.contains_key(&row.id));
            if let Some(check) = group
                .check_conditions
                .as_ref()
                .filter(|_| !asked.is_empty())
            {
                match check(asked, 60_000).await {
                    Ok(checked) => answers.extend(checked),
                    Err(gap) => unchecked = (gap.reason, gap.call_id),
                }
            }
            let mut outcomes = Vec::new();
            for row in &group.automations {
                if let Some(run_id) = group.already_delivered.get(&row.id) {
                    let (status, detail) =
                        (AutomationRunStatus::Succeeded, Self::SENT_WITH_THE_MOVE);
                    self.write(run_id, row, status, detail, &Written::default());
                    self.apply_parked_revision(run_id);
                    outcomes.push(outcome(run_id, row, &group.column.name, status, detail));
                    continue;
                }
                let run_id = self.rows.stamps.new_id();
                let mut written = Written::default();
                let mut skipped = None;
                if let Some(pattern) = &row.final_line {
                    let read = group.agent_reply.as_ref();
                    let read = read.map(|reply| match_final_line(pattern, reply.as_deref()));
                    written.final_line_met = read.as_ref().map(|read| read.met);
                    skipped = match read {
                        None => {
                            Some("A text match is checked only at an agent turn end.".to_owned())
                        }
                        Some(read) if !read.met => {
                            Some(format!("Text match not met: {}", read.reason))
                        }
                        Some(_) => None,
                    };
                }
                if row.condition.is_some() {
                    written.answer = answers.get(&row.id).cloned();
                    let answer = written.answer.as_ref();
                    written.call_id =
                        answer.map_or(unchecked.1.clone(), |answer| answer.call_id.clone());
                    skipped = match answer {
                        None => Some(unchecked.0.clone()),
                        Some(Answer {
                            met: false, reason, ..
                        }) => Some(format!("Condition not met: {}", reason.as_deref().unwrap())),
                        Some(_) => None,
                    };
                }
                let (status, detail) = match &skipped {
                    Some(reason) => (AutomationRunStatus::Skipped, reason.as_str()),
                    None => (AutomationRunStatus::Succeeded, "Ran"),
                };
                self.write(&run_id, row, status, detail, &written);
                outcomes.push(outcome(&run_id, row, &group.column.name, status, detail));
                if skipped.is_none() {
                    let name = |column: &Option<Swimlane>| {
                        column.as_ref().map(|column| column.name.clone())
                    };
                    let seen = json!({
                        "task": { "id": group.task.id, "worktreePath": group.task.worktree_path },
                        "column": group.column.name,
                        "fromColumn": name(&group.from_column),
                        "toColumn": name(&group.to_column),
                        "trigger": group.trigger,
                        "cwd": group.cwd,
                        "onHost": group.run_on_host.is_some(),
                        "projectId": group.project_id,
                        "projectPath": group.project_path,
                        "projectName": group.project_name,
                        "templateVars": *group.template_vars,
                        "runId": run_id,
                    });
                    self.notes.note(json!(["ran", row.r#type, sorted(seen)]));
                }
            }
            Ok(summary(outcomes))
        })
    }

    fn held(&self, rows: Vec<HeldRow>) -> Value {
        let row = |row: &HeldRow| {
            outcome(
                &row.run_id,
                &row.automation,
                &row.column_name,
                row.status,
                &row.detail,
            )
        };
        summary(rows.iter().map(row).collect())
    }

    fn apply_parked_revision(&self, run_id: &str) {
        let Some(reason) = self.parked.borrow_mut().remove(run_id) else {
            return;
        };
        let rows: &dyn ProjectRows = &*self.rows;
        let revised = rows.read(|connection, stamps| {
            let runs = AutomationRunRepository::new(connection, stamps);
            runs.revise_outcome(run_id, AutomationRunStatus::Failed, &reason)
        });
        revised.unwrap();
    }

    fn check_conditions(
        &self,
        input: ConditionInput,
        limits: u32,
        call: ConditionCall,
    ) -> LocalBoxFuture<'static, Result<Answers, ConditionGap>> {
        let mut call = json!(call);
        call["job"] = json!("condition_check");
        self.notes.note(json!(["asked", input, limits, call]));
        let answer = match self.conditions.clone().unwrap() {
            Conditions::Answers(answers) => Ok(answers),
            Conditions::Gap {
                reason,
                cause,
                call_id,
            } => Err(ConditionGap {
                reason,
                call_id,
                cause: match cause.as_str() {
                    "unavailable" => ConditionGapCause::Unavailable,
                    "failed" => ConditionGapCause::Failed,
                    other => panic!("no story has {other}"),
                },
            }),
        };
        Box::pin(async { answer })
    }
}

async fn tell(case: &Case) -> Value {
    tell_story(case, case.argument(0)).await
}

async fn tell_story(case: &Case, story: Story) -> Value {
    let rows = TestRows::with_rows(&CARD.map(str::to_owned));
    for statement in &story.sql {
        rows.execute(statement);
    }
    let outside = OutsideFacts::for_automations(story.dev_port, story.on_host);
    let world = World::new(
        case,
        &rows,
        story.config,
        AgentFacts::default(),
        outside,
        Platform::Linux,
        None,
    );
    let runner = Rc::new(FakeRunner {
        rows: rows.clone(),
        notes: world.notes.clone(),
        conditions: story.conditions,
        parked: RefCell::default(),
    });
    let engine = ColumnAutomations::new(
        world.engine.clone(),
        Rc::clone(&runner),
        Rc::new(NoFailures),
    );

    let read: &dyn ProjectRows = &*rows;
    let card =
        read.read(|connection, stamps| TaskRepository::new(connection, stamps).get_by_id(TASK));
    let card: Task = card.unwrap().unwrap();
    let columns: Vec<Swimlane> = read
        .read(|connection, stamps| SwimlaneRepository::new(connection, stamps).list_home())
        .unwrap();
    let column = |id: &str| columns.iter().find(|column| column.id == id).unwrap();
    let sides = |from: &Option<String>, to: &Option<String>| GroupColumns {
        from: from.as_deref().map(column),
        to: to.as_deref().map(column),
    };
    let row = |id: &str| -> ColumnAutomation {
        let row = read.read(|connection, stamps| {
            AutomationRepository::new(connection, stamps, &NoFailures).get_by_id(id)
        });
        row.unwrap().unwrap()
    };

    let mut answers = Vec::new();
    for step in story.steps {
        answers.push(match step {
            Step::Sql(statement) => {
                rows.execute(&statement);
                Value::Null
            }
            Step::First(id) => json!(engine.agent_starts_first_on_enter(&id).unwrap()),
            Step::Failed(failed) => {
                runner.parked.borrow_mut().insert(failed.run, failed.reason);
                Value::Null
            }
            Step::Again(again) => {
                let row = row(&again.row);
                let (column, trigger) = (column(&row.swimlane_id), row.trigger.known().unwrap());
                let ran = engine.run_one(&card, column, row, trigger, again.reply, ());
                ran.await.unwrap()
            }
            Step::Check(check) => {
                let asked: Vec<_> = check.rows.iter().map(|id| row(id)).collect();
                let columns = sides(&check.from, &check.to);
                let checked = engine.check_rows(
                    &card,
                    column(&check.column),
                    check.trigger,
                    &asked,
                    columns,
                    5_000,
                );
                match checked.await.unwrap() {
                    Ok(answers) => json!({ "ok": true, "answers": answers }),
                    Err(gap) => json!({ "ok": false, "reason": gap.reason, "callId": gap.call_id }),
                }
            }
            Step::Run(run) => {
                let options = GroupOptions {
                    only_ids: run.only_ids.as_ref(),
                    only_rows_needing_agent: run.only_rows_needing_agent,
                    columns: sides(&run.from, &run.to),
                    agent_reply: run.reply,
                    already_delivered: run.delivered,
                    condition_answers: run.answers,
                    rest: (),
                };
                let ran = engine.run(&card, column(&run.column), run.trigger, options);
                ran.await
                    .unwrap_or_else(|error| json!({ "error": error.to_string() }))
            }
        });
    }
    let written =
        "SELECT id, automation_id, trigger, status, detail, condition_met, condition_reason,
        final_line_met, background_call_id FROM automation_runs ORDER BY rowid";
    json!({ "answers": answers, "log": world.notes.entries(), "runs": select(&rows, written) })
}

fn tell_again(fixture: &str) {
    for case in cases(fixture) {
        case.assert_returns(&wait_for(tell(&case)));
    }
}

#[test]
fn runs_the_rows_of_a_column() {
    tell_again("automation-groups");
}

#[test]
fn holds_the_rows_of_a_task_whose_automations_are_off() {
    tell_again("automations-that-are-off");
}

#[test]
fn asks_the_conditions_of_the_rows() {
    tell_again("automation-conditions");
}

#[test]
fn knows_whether_the_agent_comes_first() {
    tell_again("agent-starts-first");
}

/// A row that is held back and cannot be written down fails the move, and is never a row that went unsaid.
#[test]
fn says_that_a_held_row_could_not_be_written_down() {
    let case = &cases("automations-that-are-off")[0];
    let mut story: Value = case.argument(0);
    let full = "CREATE TRIGGER full BEFORE INSERT ON automation_runs
        BEGIN SELECT RAISE(FAIL, 'the disk is full'); END";
    story["sql"].as_array_mut().unwrap().push(json!(full));
    let story: Story = serde_json::from_value(story).unwrap();
    let told = wait_for(tell_story(case, story));
    let error = told["answers"][1]["error"].as_str().unwrap();
    assert!(error.contains("the disk is full"), "{error}");
    assert_eq!(told["runs"], json!([]));
}
