//! What the board manager holds while the store changes behind it. The walks of `boardManager` compare all that shows.

use std::cell::RefCell;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use kangentic_shared_types::Swimlane;
use kangentic_ui_sidebar::board_manager::manager_save::BoardSave;
use kangentic_ui_sidebar::board_manager::manager_state::ManagerState;
use kangentic_ui_stores::Shared;
use serde_json::{Value, json};

use crate::load;
use crate::shared::dialogs::Queue;

/// A row of the original with these values in it.
fn column(id: &str, name: &str, role: Option<&str>) -> Swimlane {
    let mut row: Value = load("column-dirty")[0].argument(0);
    row["id"] = json!(id);
    row["name"] = json!(name);
    row["role"] = json!(role);
    serde_json::from_value(row).unwrap()
}

fn board() -> Vec<Shared<Swimlane>> {
    let columns = [
        column("todo", "To Do", Some("todo")),
        column("plan", "Planning", None),
        column("done", "Done", Some("done")),
    ];
    columns.into_iter().map(Shared::new).collect()
}

fn with_new_column() -> (ManagerState, String) {
    let mut state = ManagerState::new(Some("plan"), &board(), &[], &[]);
    state.add_column(&board(), String::new());
    state.update_active(|column| "Review".clone_into(&mut column.name));
    let id = state.active_id.clone();
    (state, id)
}

/// The store has the new column before its answer is here, or after.
#[test]
fn a_new_column_is_there_once_whoever_brings_it_first() {
    let made = column("made", "Review", None);
    let mut saved = board();
    saved.push(Shared::new(made.clone()));
    for is_store_first in [true, false] {
        let (mut state, draft_id) = with_new_column();
        if is_store_first {
            state.follow_columns(&saved);
        }
        state.settle_created(&draft_id, &made);
        if !is_store_first {
            state.follow_columns(&saved);
        }
        assert_eq!(state.lane_order.iter().filter(|id| *id == "made").count(), 1);
        assert_eq!(state.lane_order.len(), 4);
        assert_eq!(state.drafts.len(), 4);
        assert_eq!(state.active_id, "made");
        assert!(state.dirty_ids().is_empty());
    }
}

#[test]
fn a_staged_removal_does_not_come_back() {
    let mut state = ManagerState::new(Some("plan"), &board(), &[], &[]);
    state.stage_removal();
    let mut saved = board();
    saved.push(Shared::new(column("late", "Late", None)));
    state.follow_columns(&saved);
    assert!(!state.lane_order.iter().any(|id| id == "plan"));
    assert!(!state.drafts.contains_key("plan"));
    assert!(state.lane_order.iter().any(|id| id == "late"));
    assert!(state.has_changes());
}

/// Runs a save to its end, with the work it starts in the stores.
fn run(queue: &Queue, save: impl Future<Output = bool>) -> bool {
    let mut save = pin!(save);
    let mut answers = (0..1000).map(|_| {
        queue.run();
        save.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    });
    let saved = answers.find_map(|answer| match answer {
        Poll::Ready(is_saved) => Some(is_saved),
        Poll::Pending => None,
    });
    saved.expect("the save waits for good")
}

#[test]
fn a_save_that_stops_leaves_the_rest_to_the_next() {
    let queue = Queue::default();
    let app = queue.app();
    let board_store = app.app.board.clone();
    board_store.set(|state| state.swimlanes = Shared::new(board()));
    let (mut state, _) = with_new_column();
    state.update_column("plan", |column| "Plans".clone_into(&mut column.name));
    let state = Rc::new(RefCell::new(state));
    let followed = state.clone();
    let _following = board_store.store().subscribe(move |board, _| {
        followed.borrow_mut().follow_columns(&board.swimlanes);
    });
    let save = BoardSave {
        board: board_store,
        toasts: app.toasts.clone(),
        project_id: Some("one".to_owned()),
    };
    let take = |change: Box<dyn FnOnce(&mut ManagerState)>| change(&mut state.borrow_mut());
    let window = &app.window;
    window.answer("swimlanes.reorder", Value::Null);
    window.answer("swimlanes.create", json!(column("made", "Review", None)));
    window.fail("swimlanes.update", "The name is taken.");

    let start = state.borrow().clone();
    assert!(!run(&queue, save.run(&start, &take)));
    assert_eq!(state.borrow().dirty_ids(), ["plan"]);
    assert_eq!(state.borrow().lane_order, ["todo", "plan", "made", "done"]);

    window.asked.borrow_mut().clear();
    window.answer("swimlanes.update", json!(column("plan", "Plans", None)));
    let start = state.borrow().clone();
    assert!(run(&queue, save.run(&start, &take)));
    let asked: Vec<&str> = window.asked.borrow().iter().map(|(name, _)| *name).collect();
    assert!(asked.contains(&"swimlanes.update"));
    assert!(!asked.contains(&"swimlanes.create"));
    assert!(state.borrow().dirty_ids().is_empty());
}
