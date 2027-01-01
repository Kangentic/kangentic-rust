//! Dragging the backlog's rows.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_port_fixtures::{Case, load};
use kangentic_ui_backlog::view::use_backlog_drag_drop::{BacklogDrag, compute_slot_reorder};
use kangentic_ui_kit::drag::{DragEvent, Held, Over, Point, Rect};
use kangentic_ui_stores::Shared;
use serde::Serialize;
use serde_json::{Value, json};

use crate::play::{FakeWindow, play, read};
use crate::samples::backlog_task;

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}

/// `look` follows each step, as in the recorder.
fn with_looks(steps: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    let looked = |step| [step, vec![json!("look")]];
    steps.into_iter().flat_map(looked).collect()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn texts(ids: &[String]) -> Vec<&str> {
    ids.iter().map(String::as_str).collect()
}

#[test]
fn hidden_rows_keep_their_places() {
    check("slot-reorder", |case| {
        let (order, all): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        compute_slot_reorder(&texts(&order), &texts(&all))
    });
}

fn event_of(active: &str, over: Option<&str>) -> DragEvent {
    DragEvent {
        active: Held {
            id: active.into(),
            kind: None,
            picked_up: Rect::default(),
            now: Rect::default(),
        },
        over: over.map(|id| Over {
            id: id.into(),
            kind: None,
            rect: Rect::default(),
            place: None,
        }),
        collisions: Vec::new(),
        by: Point::default(),
    }
}

#[test]
fn a_backlog_row_goes_where_it_is_dropped() {
    check("backlog-drag", |case| {
        let window = Rc::new(FakeWindow::default());
        let notes = Rc::clone(&window);
        let drag = BacklogDrag::new(Rc::new(move |ids, moved| {
            notes.note(json!(["order", ids, moved]))
        }));
        let backlog = |ids: &Value| {
            let ids: Vec<String> = read(ids);
            ids.iter()
                .map(|id| Shared::new(backlog_task(&json!({ "id": id }))))
                .collect::<Vec<_>>()
        };
        let start: Value = case.argument(0);
        let shown = RefCell::new((backlog(&start["display"]), backlog(&start["all"])));
        let steps = with_looks(case.argument(1));
        play(&window, &steps, |name, values| match name {
            "start" => drag.start(&event_of(text(&values[0]), None)),
            "end" => {
                let (display, all) = &*shown.borrow();
                drag.end(
                    &event_of(text(&values[0]), values[1].as_str()),
                    display,
                    all,
                );
            }
            "cancel" => drag.cancel(),
            "rows" => drop(shown.replace((backlog(&values[0]), backlog(&values[1])))),
            "look" => {
                let item = drag.active_item(&shown.borrow().0);
                window.note(json!([
                    "drags",
                    drag.active_id(),
                    item.map(|item| item.id.clone())
                ]));
            }
            other => panic!("no step {other}"),
        })
    });
}
