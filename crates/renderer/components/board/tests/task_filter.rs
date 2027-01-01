//! Which cards show for a search, priorities and labels, beside what the original answers.

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::Number;
use kangentic_ui_board::lanes::board_task_filter::*;
use serde::Serialize;
use serde_json::{Value, json};

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}

#[test]
fn search_and_filter() {
    check("board-task-filter", |case| {
        let record: Value = case.argument(0);
        let labels: Vec<String> = serde_json::from_value(record["labels"].clone()).unwrap();
        let task = FilterableTask {
            priority: Number::new(record["priority"].as_f64().unwrap()),
            labels: &labels,
            title: record["title"].as_str().unwrap(),
            description: record["description"].as_str().unwrap(),
            display_id: record["display_id"].as_f64().map(Number::new),
        };
        let filter = board_task_filter(
            &case.argument::<String>(1),
            case.argument(2),
            case.argument::<Vec<String>>(3).into_iter().collect(),
        );
        json!({
            "search": filter.normalized_search,
            "digits": filter.ticket_digits,
            "open": is_open_filter(&filter),
            "matches": matches_board_task_filter(&task, &filter),
        })
    });
}
