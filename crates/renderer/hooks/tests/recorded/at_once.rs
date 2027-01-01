//! What is asked or loaded at once here and after a wait in 0.74.0: a search while somebody types, and the board
//! after an agent changed it. No recording can show it. What stays the same is in the recordings `mentions` here
//! and `agent-pushes` of `ui-app`, which are played while something earlier still runs.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_hooks::search_as_typed::SearchAsTyped;
use serde_json::{Value, json};

use crate::play::{FakeWindow, maybe_text, play};

type Searches = SearchAsTyped<String, Result<Value, CaughtError>>;

fn searches(window: &Rc<FakeWindow>) -> Searches {
    let (asks, hears) = (Rc::clone(window), Rc::clone(window));
    SearchAsTyped::new(
        200.0,
        Rc::clone(window) as _,
        Rc::clone(window) as _,
        Box::new(move |text: &String| asks.call(text, &[])),
        Box::new(move |text, answer: Result<Value, CaughtError>| {
            let answer = answer.unwrap_or_else(|error| json!({ "failed": error.message }));
            hears.note(json!(["heard", text, answer]));
        }),
    )
}

/// Plays the steps on one field. An answer names the text it belongs to.
fn plays(steps: &Value) -> Vec<Value> {
    let window = Rc::new(FakeWindow::default());
    let field = RefCell::new(Some(searches(&window)));
    let steps: Vec<Vec<Value>> = serde_json::from_value(steps.clone()).unwrap();
    let lines = play(&window, &steps, |name, values| match name {
        "type" => field
            .borrow()
            .as_ref()
            .unwrap()
            .want(maybe_text(&values[0])),
        "gone" => drop(field.take()),
        other => unreachable!("no step {other}"),
    });
    lines.into_iter().map(Value::from).collect()
}

#[test]
fn the_first_key_asks_at_once_and_then_only_the_newest_text() {
    let lines = plays(&json!([
        ["type", "a"],
        ["type", "au"],
        ["type", "aut"],
        ["type", "auth"],
        ["answer", "a", 1],
        ["answer", "auth", 4],
        ["wait", 1000],
    ]));
    let expected = [
        json!([["call", "a"]]),
        json!([]),
        json!([]),
        json!([]),
        // Overtaken, so nobody hears it. What was typed in between is never asked.
        json!([["call", "auth"]]),
        json!([["heard", "auth", 4]]),
        json!([]),
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_question_without_an_answer_holds_the_next_no_longer_than_the_original_waits() {
    let lines = plays(&json!([
        ["type", "a"],
        ["wait", 50],
        ["type", "ab"],
        ["wait", 199],
        ["wait", 1],
        ["answer", "a", 1],
        ["answer", "ab", 2],
    ]));
    let expected = [
        json!([["call", "a"]]),
        json!([]),
        json!([]),
        json!([]),
        json!([["call", "ab"]]),
        json!([]),
        json!([["heard", "ab", 2]]),
    ];
    assert_eq!(lines, expected);
}

#[test]
fn an_answer_is_heard_once_and_only_for_what_is_typed() {
    // Back at the first text while its question runs: the first answer counts, and a second one is no news.
    let lines = plays(&json!([
        ["type", "a"],
        ["type", "ab"],
        ["type", "a"],
        ["wait", 200],
        ["answer", "a", 1],
        ["answer", "a", 1],
        ["type", null],
        ["type", "a"],
        ["fail", "a", "locked"],
    ]));
    let expected = [
        json!([["call", "a"]]),
        json!([]),
        json!([]),
        json!([["call", "a"]]),
        json!([["heard", "a", 1]]),
        json!([]),
        json!([]),
        json!([["call", "a"]]),
        json!([["heard", "a", { "failed": "locked" }]]),
    ];
    assert_eq!(lines, expected);
}

#[test]
fn an_empty_or_a_closed_field_hears_nothing_and_asks_no_more() {
    let emptied = plays(&json!([
        ["type", "a"],
        ["type", "ab"],
        ["type", null],
        ["answer", "a", 1],
        ["wait", 500],
    ]));
    assert_eq!(emptied[1..], vec![json!([]); 4]);

    let closed = plays(&json!([
        ["type", "a"],
        ["type", "ab"],
        ["gone"],
        ["answer", "a", 1],
        ["wait", 500],
    ]));
    assert_eq!(closed[1..], vec![json!([]); 4]);
}
