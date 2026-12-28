//! What the board manager holds while the store changes behind it. The walks of `boardManager` compare all that shows.

use std::cell::RefCell;
use std::future::{Future, ready};
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{
    AutomationTrigger, AutomationType, BoardProfile, ColumnAutomation, Swimlane,
};
use kangentic_ui_board_manager::automation_drafts::make_new_automation;
use kangentic_ui_board_manager::manager_save::BoardSave;
use kangentic_ui_board_manager::manager_state::ManagerState;
use kangentic_ui_stores::Shared;
use serde_json::{Value, json};

use crate::dialogs::{FakeApp, Queue};
use crate::load;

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

#[test]
fn an_automation_of_an_unknown_type_ends_the_dialog() {
    for case in load("automation-unknown-type") {
        let automations: Vec<ColumnAutomation> = case.argument(0);
        let state = ManagerState::new(None, &board(), &[], &automations);
        case.assert_result(&state.check_types().map(|()| state.dirty_ids()));
    }
}

/// `JSON.stringify(profileDrafts) !== JSON.stringify(profileOriginals)`, where the order of the keys counts.
#[test]
fn a_profile_changed_and_changed_back_is_dirty_when_its_keys_were_in_another_order() {
    for case in load("profile-edited") {
        let (lane, stored): (Swimlane, String) = (case.argument(0), case.argument(1));
        let lane_id = lane.id.clone();
        let entry: Value = serde_json::from_str(&stored).unwrap();
        let profile = json!({ "id": "p", "name": "P", "columns": { lane_id.as_str(): entry } });
        let profile: BoardProfile = serde_json::from_value(profile).unwrap();
        let mut state = ManagerState::new(Some(&lane_id), &[Shared::new(lane)], &[profile], &[]);
        state.active_profile_id = Some("p".to_owned());
        assert!(!state.are_profiles_dirty());
        state.update_active(|_| {});
        let kept = state.active_profile().unwrap().columns.get(&lane_id);
        let kept = kept.map_or_else(
            || "{}".to_owned(),
            |entry| serde_json::to_string(entry).unwrap(),
        );
        case.assert_returns(&kept);
        // An entry with nothing in it is taken out.
        assert_eq!(
            state.are_profiles_dirty(),
            kept != stored || kept == "{}",
            "{stored}"
        );
    }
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
        assert_eq!(
            state.lane_order.iter().filter(|id| *id == "made").count(),
            1
        );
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

fn save_of(app: &FakeApp) -> BoardSave {
    BoardSave {
        board: app.app.board.clone(),
        toasts: app.toasts.clone(),
        project_id: Some("one".to_owned()),
    }
}

/// Runs one save with these answers, and gives whether all is saved and what the dialog holds then.
fn save(queue: &Queue, app: &FakeApp, start: &ManagerState) -> (bool, ManagerState) {
    app.app
        .board
        .set(|state| state.swimlanes = Shared::new(board()));
    let state = RefCell::new(start.clone());
    let take = |change: Box<dyn FnOnce(&mut ManagerState)>| change(&mut state.borrow_mut());
    let is_saved = run(queue, save_of(app).run(start, &take));
    (is_saved, state.into_inner())
}

/// What was asked of a method, in order.
fn asked_of(app: &FakeApp, method: &str) -> Vec<Value> {
    let asked = app.window.asked.borrow();
    let given = asked.iter().filter(|(name, _)| *name == method);
    given.map(|(_, given)| given.clone()).collect()
}

/// The first question gets the answer that is there, and each after it is refused.
fn refuse_after_first(app: &FakeApp, method: &'static str, message: &'static str) {
    let window = Rc::downgrade(&app.window);
    let refuse = move || -> LocalBoxFuture<'static, ()> {
        window.upgrade().unwrap().fail(method, message);
        Box::pin(ready(()))
    };
    app.window
        .waits
        .borrow_mut()
        .insert(method.to_owned(), Rc::new(refuse));
}

fn automation(id: &str, column_id: &str, automation_type: &str) -> ColumnAutomation {
    let mut row = load("drafts-by-column")[0]
        .argument::<Vec<Value>>(0)
        .remove(0);
    row["id"] = json!(id);
    row["name"] = json!(id);
    row["swimlane_id"] = json!(column_id);
    row["type"] = json!(automation_type);
    serde_json::from_value(row).unwrap()
}

/// The original's dialog cannot even open then. The whole list of a column is replaced, so without this the save
/// would delete the row.
#[test]
fn an_automation_of_a_newer_version_is_never_saved_away() {
    let automations = [
        automation("old", "plan", "webhook"),
        automation("newer", "plan", "from_a_newer_version"),
        automation("other", "todo", "webhook"),
    ];
    for is_followed in [true, false] {
        let queue = Queue::default();
        let app = queue.app();
        app.window
            .answer("automations.replaceForColumn", Value::Null);
        let known = if is_followed {
            &[][..]
        } else {
            &automations[..]
        };
        let mut start = ManagerState::new(None, &board(), &[], known);
        if is_followed {
            start.follow_automations(&automations);
        }
        start.update_rows("plan", |_| Vec::new());
        start.update_rows("todo", |_| Vec::new());

        let (is_saved, after) = save(&queue, &app, &start);
        assert!(!is_saved);
        let sent = asked_of(&app, "automations.replaceForColumn");
        assert_eq!(sent, [json!(["todo", [], "one"])]);
        assert!(after.are_automations_dirty());
        let toasts = app.shown_toasts();
        let message = toasts[0][2].as_str().unwrap();
        assert!(
            message.starts_with("Couldn't save automations on \"Planning\"."),
            "{message}"
        );
    }
}

#[test]
fn a_column_goes_with_an_automation_of_a_newer_version() {
    let queue = Queue::default();
    let app = queue.app();
    app.window.answer("swimlanes.delete", Value::Null);
    app.window.answer("swimlanes.reorder", Value::Null);
    app.window
        .answer("automations.replaceForColumn", Value::Null);
    let automations = [
        automation("old", "plan", "webhook"),
        automation("newer", "plan", "from_a_newer_version"),
    ];
    let mut start = ManagerState::new(Some("plan"), &board(), &[], &automations);
    start.stage_removal();
    let (is_saved, after) = save(&queue, &app, &start);
    assert!(is_saved);
    assert!(after.pending_delete_ids.is_empty());
}

#[test]
fn the_automations_of_a_new_column_go_under_the_id_it_got() {
    let queue = Queue::default();
    let app = queue.app();
    app.window.answer("swimlanes.reorder", Value::Null);
    app.window
        .answer("swimlanes.create", json!(column("made", "Review", None)));
    app.window
        .answer("automations.replaceForColumn", Value::Null);
    let (mut start, draft_id) = with_new_column();
    let row = make_new_automation(AutomationType::Notify, AutomationTrigger::Enter);
    start.update_rows(&draft_id, |_| vec![row]);

    let (is_saved, after) = save(&queue, &app, &start);
    assert!(is_saved);
    let sent = asked_of(&app, "automations.replaceForColumn");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0][0], "made");
    assert_eq!(sent[0][1][0]["type"], "notify");
    assert_eq!(after.active_id, "made");
    assert!(after.automation_originals.contains_key("made"));
}

#[test]
fn a_new_column_that_is_refused_keeps_the_one_before_it() {
    let queue = Queue::default();
    let app = queue.app();
    app.window.answer("swimlanes.reorder", Value::Null);
    app.window
        .answer("swimlanes.create", json!(column("made", "Review", None)));
    refuse_after_first(&app, "swimlanes.create", "The board is full.");
    let (mut start, _) = with_new_column();
    let mut draft_ids = Vec::new();
    for name in ["Ship", "Watch"] {
        start.add_column(&board(), String::new());
        start.update_active(|column| name.clone_into(&mut column.name));
        draft_ids.push(start.active_id.clone());
    }

    let (is_saved, after) = save(&queue, &app, &start);
    assert!(!is_saved);
    // The third is not asked for.
    assert_eq!(asked_of(&app, "swimlanes.create").len(), 2);
    let order = ["todo", "plan", "made", &draft_ids[0], &draft_ids[1], "done"];
    assert_eq!(after.lane_order, order);
    assert_eq!(
        after.new_draft_ids.iter().collect::<Vec<_>>(),
        [&draft_ids[0], &draft_ids[1]]
    );
    // Those of the drafts are left out.
    let sent = asked_of(&app, "swimlanes.reorder");
    assert_eq!(sent, [json!([["todo", "plan", "made", "done"], "one"])]);
}

#[test]
fn a_refused_column_holds_back_the_automations_and_the_profiles() {
    let queue = Queue::default();
    let app = queue.app();
    app.window.answer(
        "swimlanes.update",
        json!(column("todo", "Inbox", Some("todo"))),
    );
    refuse_after_first(&app, "swimlanes.update", "The name is taken.");
    let mut start = ManagerState::new(None, &board(), &[], &[]);
    start.update_column("todo", |column| "Inbox".clone_into(&mut column.name));
    start.update_column("plan", |column| "Plans".clone_into(&mut column.name));
    let row = make_new_automation(AutomationType::Notify, AutomationTrigger::Enter);
    start.update_rows("plan", |_| vec![row]);
    start.add_profile("p1".to_owned(), "Heavy".to_owned(), false);

    let (is_saved, after) = save(&queue, &app, &start);
    assert!(!is_saved);
    assert_eq!(asked_of(&app, "swimlanes.update").len(), 2);
    assert_eq!(after.dirty_ids(), ["plan"]);
    assert_eq!(after.originals["todo"].name, "Inbox");
    assert!(asked_of(&app, "automations.replaceForColumn").is_empty());
    assert!(asked_of(&app, "boardConfig.setBoardProfiles").is_empty());
    assert!(after.are_automations_dirty() && after.are_profiles_dirty());
    assert_eq!(app.shown_toasts()[0][1], "Save stopped partway");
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
    let save = save_of(&app);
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
    let asked: Vec<&str> = window
        .asked
        .borrow()
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert!(asked.contains(&"swimlanes.update"));
    assert!(!asked.contains(&"swimlanes.create"));
    assert!(state.borrow().dirty_ids().is_empty());
}
