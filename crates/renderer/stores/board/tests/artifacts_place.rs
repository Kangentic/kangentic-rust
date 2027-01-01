//! Where a canvas of the Artifacts view was left, for the parts of it that name a board: the one whose own Fit is on
//! (`fitBoard`), and the one fitted last (`restBoard`). Without these the canvas reopens in the fit before, or is pulled
//! back from a place past its edge. The cases are those of the original's
//! `tests/unit/session-store-artifacts-place-hydration.test.ts`.

use std::rc::Rc;

use kangentic_shared_types::{ArtifactsPlace, Task};
use kangentic_ui_stores_board::sessions::SessionState;
use kangentic_ui_stores_board::{Sessions, Store, rows};
use serde_json::{Value, json};

use crate::recorded::fake_window::FakeWindow;
use crate::recorded::rows::grow;

const FIELDS: [&str; 2] = ["fitBoard", "restBoard"];

fn sessions() -> Sessions {
    let store = Store::new(SessionState::default());
    let window = Rc::new(FakeWindow::new(store.clone(), &json!({})));
    Sessions::new(store, window)
}

fn place_with(field: &str, value: &Value) -> Value {
    let mut place = json!({ "artifactId": "art-1", "x": 12, "y": -340, "zoom": 0.7 });
    place[field] = value.clone();
    place
}

fn task_with_place(id: &str, place: &Value) -> Task {
    let saved = json!({ "artifactsPlace": place }).to_string();
    let task = grow(json!({ "$row": "task", "id": id, "detail_view_state": saved }));
    serde_json::from_value(task).unwrap()
}

fn kept(sessions: &Sessions, task: &str) -> Value {
    json!(sessions.get().artifacts_place.get(task))
}

#[test]
fn a_saved_place_keeps_the_board_of_a_fit() {
    for field in FIELDS {
        let sessions = sessions();
        let good = place_with(field, &json!("boards/cart.html"));
        sessions.hydrate_detail_view_state_for_tasks(&rows(vec![task_with_place("good", &good)]));
        assert_eq!(kept(&sessions, "good"), good, "{field}");
    }
}

/// The whole place goes, not the field alone.
#[test]
fn a_saved_place_whose_board_is_not_a_file_name_is_dropped() {
    for field in FIELDS {
        let sessions = sessions();
        let bad = place_with(field, &json!(3));
        sessions.hydrate_detail_view_state_for_tasks(&rows(vec![task_with_place("bad", &bad)]));
        assert_eq!(kept(&sessions, "bad"), Value::Null, "{field}");
    }
}

/// A Fit of a board that turns on or off can leave the view exactly where it was.
#[test]
fn a_place_that_differs_only_in_the_board_of_a_fit_is_stored() {
    for field in FIELDS {
        let sessions = sessions();
        let first = json!({ "artifactId": "art-1", "x": 12, "y": -340, "zoom": 0.7 });
        let fitted = place_with(field, &json!("boards/cart.html"));
        for place in [&first, &fitted] {
            let place: ArtifactsPlace = serde_json::from_value(place.clone()).unwrap();
            sessions.set_artifacts_place("task-1", place);
        }
        assert_eq!(kept(&sessions, "task-1"), fitted, "{field}");
        // And back again, as when the Fit goes off.
        let place: ArtifactsPlace = serde_json::from_value(first.clone()).unwrap();
        sessions.set_artifacts_place("task-1", place);
        assert_eq!(kept(&sessions, "task-1"), first, "{field}");
    }
}
