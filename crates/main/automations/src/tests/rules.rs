//! Guards, move targets, templates, a column's message and the condition prompt.

use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_database::project_in_memory_of_0_74_0;
use kangentic_db_repositories::{
    AutomationRepository, AutomationRunRepository, StartRunInput, column_name_key,
};
use kangentic_shared_content::automations::manifest::automation_manifest;
use kangentic_shared_domain::workflows::{Route, RouteFields};
use kangentic_shared_types::{
    AutoCommandMode, AutomationConfig, AutomationType, AutomationWriteInput, ColumnAutomation,
    Number, Swimlane, Task,
};
use serde_json::{Value, json};

use super::{NoFailures, TestStamps, cases};
use crate::runner::interpolate::text_of;
use crate::runner::row_guards as guards;
use crate::{
    build_condition_prompt, interpolate_automation_config, interpolate_text_match,
    parse_condition_reply, resolve_move_target, route_of, set_column_message,
    set_column_message_mode, unique_name,
};

const NOW_MS: f64 = 1_798_016_887_654.0;

/// A task with this priority and these labels, and nothing else that a filter reads.
fn task_with(priority: Number, labels: Vec<String>) -> Task {
    let mut task: Task = cases("route-of")[0].argument(0);
    task.priority = priority;
    task.labels = labels;
    task
}

#[test]
fn rows_have_the_same_guards() {
    for case in cases("row-guards") {
        let row: ColumnAutomation = case.argument(0);
        let on: Value = case.argument(1);
        let task = task_with(
            Number::new(on["priority"].as_f64().unwrap()),
            serde_json::from_value(on["labels"].clone()).unwrap(),
        );
        case.assert_returns(&json!([
            guards::has_condition(&row),
            guards::has_final_line(&row),
            guards::has_frequency_limit(&row),
            guards::needs_agent_reply(&row),
            guards::text_match_source_of(&row),
            guards::has_user_text_match(&row),
            guards::held_for_owner(&row),
            guards::has_guard(&row),
            guards::has_guard_besides_task_lines(&row),
            guards::row_matches_task_filter(&row, &task),
        ]));
    }
}

const TASK: &str =
    "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at)
    VALUES ('task', 'T', 1, '00000000-0000-4000-8000-000000000001', 0, 't', 't')";

/// The recording says how often the row ran. Here it runs that often.
#[test]
fn a_row_stops_at_its_limit() {
    for case in cases("frequency-limit") {
        let stamps = TestStamps::default();
        let connection = project_in_memory_of_0_74_0(&stamps).unwrap();
        connection.execute_batch(TASK).unwrap();
        let runs = AutomationRunRepository::new(&connection, &stamps);
        let mut row: ColumnAutomation = cases("row-guards")[0].argument(0);
        row.max_runs = case.argument(0);
        for run in 0..case.argument::<u32>(1) {
            let id = format!("run-{run}");
            runs.start(&StartRunInput {
                id: &id,
                automation: (&row).into(),
                task_id: "task",
                condition: None,
                final_line: None,
                background_call_id: None,
            })
            .unwrap();
        }
        case.assert_returns(&guards::frequency_limit_reason(&row, &runs, "task").unwrap());
    }
}

#[test]
fn a_row_moves_a_task_to_the_same_column() {
    let recorded = ["move-target", "newer/move-target-on-boards"].map(cases);
    for case in recorded.into_iter().flatten() {
        let columns: Vec<Swimlane> = case.argument(0);
        let (from, requested): (String, Option<String>) = (case.argument(1), case.argument(2));
        let route: Option<RouteFields> = case.argument(3);
        let route = route.as_ref().map(Route::from);
        let target = resolve_move_target(&columns, &from, requested.as_deref(), route);
        case.assert_result(&target.map(|column| column.id));
    }
    for case in cases("column-name-key") {
        case.assert_returns(&column_name_key(&case.argument::<String>(0)));
    }
    for case in cases("route-of") {
        case.assert_returns(&route_of(&case.argument::<Task>(0)).is_some());
    }
}

// runs-here: it fills in texts. The Shell it names says how a shell quotes, and starts nothing.
#[test]
fn a_rows_fields_are_filled_in() {
    for case in cases("interpolate-config") {
        let (automation_type, config): (AutomationType, AutomationConfig) =
            (case.argument(0), case.argument(1));
        let variables: TemplateVars = case.argument(2);
        let fields = automation_manifest(automation_type).fields;
        case.assert_returns(&interpolate_automation_config(&config, fields, &variables));
    }
    for case in cases("interpolate-text-match") {
        let (patterns, variables): (String, TemplateVars) = (case.argument(0), case.argument(1));
        case.assert_returns(&interpolate_text_match(&patterns, &variables));
    }
}

/// A field that this crate does not know would keep its variables, and nothing would say so.
#[test]
fn every_field_that_takes_variables_is_known() {
    for case in cases("interpolate-config") {
        for field in automation_manifest(case.argument(0)).fields {
            let is_known = text_of(&mut AutomationConfig::default(), field.key).is_some();
            assert!(is_known || !field.template_variables, "{}", field.key);
        }
    }
}

#[test]
fn a_columns_message_is_written_to_the_same_row() {
    const COLUMN: &str = "00000000-0000-4000-8000-000000000001";
    for case in cases("column-message") {
        let stamps = TestStamps::default();
        let connection = project_in_memory_of_0_74_0(&stamps).unwrap();
        let automations = AutomationRepository::new(&connection, &stamps, &NoFailures);
        let before: Vec<AutomationWriteInput> = case.argument(0);
        automations.replace_for_column(COLUMN, &before).unwrap();
        let mode: Option<AutoCommandMode> = case.argument(3);
        let result = if case.argument::<String>(1) == "message" {
            let message: Option<String> = case.argument(2);
            set_column_message(&automations, COLUMN, message.as_deref(), mode, || NOW_MS)
        } else {
            set_column_message_mode(&automations, COLUMN, mode.unwrap())
        };
        case.assert_returns(&json!([
            result.unwrap(),
            automations.list_for_column(COLUMN).unwrap()
        ]));
    }
    for case in cases("unique-name") {
        let (base, taken): (String, Vec<String>) = (case.argument(0), case.argument(1));
        let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
        case.assert_returns(&unique_name(&base, &taken, || NOW_MS));
    }
}

#[test]
fn the_automation_agent_is_asked_the_same() {
    for case in cases("condition-prompt") {
        case.assert_returns(&build_condition_prompt(&case.argument(0), case.argument(1)));
    }
}

#[test]
fn a_reply_is_read_the_same() {
    for case in cases("condition-reply") {
        let answers = parse_condition_reply(&case.argument::<String>(0), case.argument(1));
        // A map with numbers for keys is recorded as pairs. One with nothing in it reads as an object.
        if answers.is_empty() {
            case.assert_returns(&json!({}));
        } else {
            case.assert_returns(&answers.iter().collect::<Vec<_>>());
        }
    }
}
