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
use kangentic_ui_board_manager::automation::automation_drafts::make_new_automation;
use kangentic_ui_board_manager::column::column_drafts::plan_exit_choices;
use kangentic_ui_board_manager::manager_save::BoardSave;
use kangentic_ui_board_manager::manager_state::{ManagerState, MissingName};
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
    state.add_column(&board(), String::new(), String::new());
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

/// An agent changes a column while the user moves one. A column that comes late stands before Done.
#[test]
fn a_moved_column_stays_where_it_was_put_when_the_store_changes() {
    let mut state = ManagerState::new(Some("plan"), &board(), &[], &[]);
    state.reorder(["plan", "todo", "done"].map(str::to_owned).to_vec());
    state.follow_columns(&board());
    assert_eq!(state.lane_order, ["plan", "todo", "done"]);
    assert!(state.is_order_dirty());

    let mut grown = board();
    grown.push(Shared::new(column("made", "Review", None)));
    state.follow_columns(&grown);
    assert_eq!(state.lane_order, ["plan", "todo", "made", "done"]);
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
    save_on(board(), queue, app, start)
}

/// The same on a board with these columns.
fn save_on(
    columns: Vec<Shared<Swimlane>>,
    queue: &Queue,
    app: &FakeApp,
    start: &ManagerState,
) -> (bool, ManagerState) {
    app.app
        .board
        .set(|state| state.swimlanes = Shared::new(columns));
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
        start.add_column(&board(), String::new(), String::new());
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

/// A profile that gives each of these columns a model of its own.
fn profile(id: &str, columns: &[&str]) -> BoardProfile {
    let columns = columns.iter().map(|id| {
        let entry = json!({ "modelOverride": "opus" });
        ((*id).to_owned(), entry)
    });
    let columns: serde_json::Map<String, Value> = columns.collect();
    serde_json::from_value(json!({ "id": id, "name": id, "columns": columns })).unwrap()
}

/// The form has no control for where a plan goes, so an edit of another field leaves it in the entry.
#[test]
fn an_edit_under_a_profile_keeps_the_key_the_form_does_not_show() {
    let stored: BoardProfile = serde_json::from_value(json!({
        "id": "p1", "name": "Heavy", "columns": { "plan": { "planExitTarget": "Done" } },
    }))
    .unwrap();
    let mut state = ManagerState::new(Some("plan"), &board(), &[stored], &[]);
    state.active_profile_id = Some("p1".to_owned());
    state.update_active(|column| column.model_override = Some("big".to_owned()));

    let entry = &state.profile_drafts[0].columns["plan"];
    assert_eq!(entry.plan_exit_target.as_deref(), Some("Done"));
    assert_eq!(entry.model_override, Some(Some("big".to_owned())));
}

#[test]
fn a_change_of_the_profiles_alone_is_saved() {
    let queue = Queue::default();
    let app = queue.app();
    app.window
        .answer("boardConfig.setBoardProfiles", Value::Null);
    let mut start = ManagerState::new(None, &board(), &[], &[]);
    start.add_profile("p1".to_owned(), "Heavy".to_owned(), false);
    assert!(start.has_changes());

    let (is_saved, after) = save(&queue, &app, &start);
    assert!(is_saved);
    let sent = asked_of(&app, "boardConfig.setBoardProfiles");
    assert_eq!(
        sent,
        [json!([[{ "id": "p1", "name": "Heavy", "columns": {} }], "one"])]
    );
    assert!(!after.has_changes());
    assert_eq!(app.shown_toasts()[0][2], "Saved profiles.");
}

#[test]
fn profiles_that_cannot_be_written_stay_changed_and_are_not_called_saved() {
    let queue = Queue::default();
    let app = queue.app();
    app.window.fail(
        "boardConfig.setBoardProfiles",
        "The file cannot be written.",
    );
    let mut start = ManagerState::new(None, &board(), &[], &[]);
    start.add_profile("p1".to_owned(), "Heavy".to_owned(), false);

    let (is_saved, after) = save(&queue, &app, &start);
    assert!(!is_saved);
    assert!(after.are_profiles_dirty());
    let titles: Vec<Value> = app
        .shown_toasts()
        .iter()
        .map(|toast| toast[1].clone())
        .collect();
    assert!(titles.contains(&json!("Couldn't save")), "{titles:?}");
    assert!(!titles.contains(&json!("Board saved")), "{titles:?}");
}

/// The team's file would bring the column back into the profile, for a column that is not there.
#[test]
fn a_deleted_column_goes_out_of_the_profiles_that_are_saved_with_it() {
    let queue = Queue::default();
    let app = queue.app();
    app.window.answer("swimlanes.delete", Value::Null);
    app.window.answer("swimlanes.reorder", Value::Null);
    app.window
        .answer("boardConfig.setBoardProfiles", Value::Null);
    let profiles = [profile("fast", &["todo", "plan"])];
    let mut start = ManagerState::new(Some("plan"), &board(), &profiles, &[]);
    start.stage_removal();
    start.active_profile_id = Some("fast".to_owned());
    start.rename_active_profile("Faster");

    let (is_saved, after) = save(&queue, &app, &start);
    assert!(is_saved);
    let sent = asked_of(&app, "boardConfig.setBoardProfiles");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0][0][0]["name"], "Faster");
    let columns = sent[0][0][0]["columns"].as_object().unwrap();
    assert_eq!(columns.keys().collect::<Vec<_>>(), ["todo"]);
    assert!(!after.has_changes());
}

#[test]
fn the_last_profile_that_goes_leaves_an_empty_list() {
    let queue = Queue::default();
    let app = queue.app();
    app.window
        .answer("boardConfig.setBoardProfiles", Value::Null);
    let mut start = ManagerState::new(None, &board(), &[profile("fast", &["plan"])], &[]);
    start.active_profile_id = Some("fast".to_owned());
    start.delete_active_profile();
    assert_eq!(start.active_profile_id, None);

    let (is_saved, _) = save(&queue, &app, &start);
    assert!(is_saved);
    let sent = asked_of(&app, "boardConfig.setBoardProfiles");
    assert_eq!(sent, [json!([[], "one"])]);
}

/// Profiles that come late are taken in, and what the user changed since is not written over.
#[test]
fn profiles_that_come_after_the_dialog_opened_are_all_there_to_save() {
    let mut state = ManagerState::new(None, &board(), &[], &[]);
    state.follow_profiles(&[profile("fast", &["plan"])]);
    assert!(!state.are_profiles_dirty());
    state.add_profile("p1".to_owned(), "Heavy".to_owned(), false);
    state.follow_profiles(&[]);
    let names = state.profile_drafts.iter().map(|profile| &profile.name);
    assert_eq!(names.collect::<Vec<_>>(), ["fast", "Heavy"]);
}

#[test]
fn a_save_goes_on_in_its_project_when_another_one_opens() {
    let queue = Queue::default();
    let app = queue.app();
    app.window
        .answer("swimlanes.update", json!(column("plan", "Plans", None)));
    app.window
        .answer("swimlanes.create", json!(column("made", "Review", None)));
    for method in [
        "swimlanes.reorder",
        "swimlanes.delete",
        "automations.replaceForColumn",
        "boardConfig.setBoardProfiles",
    ] {
        app.window.answer(method, Value::Null);
    }
    let projects = app.app.projects.clone();
    let open = move |id: &str| {
        let project = crate::dialogs::project(id, id, &format!("/{id}"));
        projects.set(|state| state.current_project = Some(project));
    };
    open("one");
    // The other project opens before the first answer is here.
    let open_other = move || -> LocalBoxFuture<'static, ()> {
        open("two");
        Box::pin(ready(()))
    };
    app.window
        .waits
        .borrow_mut()
        .insert("swimlanes.delete".to_owned(), Rc::new(open_other));

    let mut columns = board();
    columns.insert(2, Shared::new(column("old", "Old", None)));
    let mut start = ManagerState::new(Some("old"), &columns, &[], &[]);
    start.stage_removal();
    start.update_column("plan", |column| "Plans".clone_into(&mut column.name));
    start.add_column(&columns, String::new(), String::new());
    start.update_active(|column| "Review".clone_into(&mut column.name));
    let row = make_new_automation(AutomationType::Notify, AutomationTrigger::Enter);
    start.update_rows("plan", |_| vec![row]);
    start.add_profile("p1".to_owned(), "Heavy".to_owned(), false);

    let (is_saved, _) = save(&queue, &app, &start);
    assert!(is_saved);
    assert_eq!(app.app.projects.get().current_id(), Some("two"));
    for method in [
        "swimlanes.delete",
        "swimlanes.update",
        "swimlanes.create",
        "swimlanes.reorder",
        "automations.replaceForColumn",
        "boardConfig.setBoardProfiles",
    ] {
        let sent = asked_of(&app, method);
        assert_eq!(sent.len(), 1, "{method}");
        let project = sent[0].as_array().unwrap().last();
        assert_eq!(project, Some(&json!("one")), "{method}");
    }
}

/// The core renames the stored rows with each column, so a swap moves those twice. The rows of the dialog go last
/// and put them right.
#[test]
fn rows_that_name_two_columns_follow_when_these_swap_their_names() {
    let queue = Queue::default();
    let app = queue.app();
    let mut columns = board();
    columns.insert(2, Shared::new(column("build", "Building", None)));
    let moves_to = |id: &str, name: &str| {
        let mut row = json!(automation(id, "todo", "move_to_column"));
        row["config"] = json!({ "targetColumn": name });
        serde_json::from_value::<ColumnAutomation>(row).unwrap()
    };
    let automations = [moves_to("a", "Planning"), moves_to("b", "building")];
    let mut start = ManagerState::new(None, &columns, &[], &automations);
    start.update_column("plan", |column| "Building".clone_into(&mut column.name));
    start.update_column("build", |column| "Planning".clone_into(&mut column.name));
    app.window
        .answer("swimlanes.update", json!(column("plan", "Building", None)));
    // Set after the first question, for the second.
    let window = Rc::downgrade(&app.window);
    let answer_the_second = move || -> LocalBoxFuture<'static, ()> {
        let build = json!(column("build", "Planning", None));
        window.upgrade().unwrap().answer("swimlanes.update", build);
        Box::pin(ready(()))
    };
    app.window
        .waits
        .borrow_mut()
        .insert("swimlanes.update".to_owned(), Rc::new(answer_the_second));
    app.window
        .answer("automations.replaceForColumn", Value::Null);

    let (is_saved, _) = save_on(columns, &queue, &app, &start);
    assert!(is_saved);
    let asked = app.window.asked.borrow();
    let writes = ["swimlanes.update", "automations.replaceForColumn"];
    let asked = asked.iter().map(|(name, _)| *name);
    let asked: Vec<&str> = asked.filter(|name| writes.contains(name)).collect();
    assert_eq!(
        asked,
        [
            "swimlanes.update",
            "swimlanes.update",
            "automations.replaceForColumn"
        ]
    );
    let sent = asked_of(&app, "automations.replaceForColumn");
    let rows = sent[0][1].as_array().unwrap().iter();
    let targets: Vec<&Value> = rows.map(|row| &row["config"]["targetColumn"]).collect();
    assert_eq!(targets, ["Building", "Planning"]);
}

/// Only the copy of a copy gets this far, and its editor was never open.
#[test]
fn an_automation_with_no_name_is_found_in_a_column_that_does_not_show() {
    let automations = [
        automation("named", "plan", "webhook"),
        automation("copy", "plan", "webhook"),
    ];
    let mut state = ManagerState::new(Some("todo"), &board(), &[], &automations);
    assert_eq!(state.missing_name(), None);
    state.update_rows("plan", |rows| {
        let mut rows = rows.to_vec();
        " \t\u{a0}".clone_into(&mut rows[1].name);
        rows
    });
    let missing = MissingName::Automation {
        column_id: "plan".to_owned(),
        row_id: "copy".to_owned(),
    };
    assert_eq!(state.missing_name(), Some(missing));
}

#[test]
fn a_column_with_no_name_is_found_also_when_another_one_shows() {
    let mut state = ManagerState::new(Some("todo"), &board(), &[], &[]);
    assert_eq!(state.missing_name(), None);
    state.update_column("plan", |column| " \t\u{a0}".clone_into(&mut column.name));
    let missing = || {
        Some(MissingName::Column {
            column_id: "plan".to_owned(),
        })
    };
    assert_eq!(state.missing_name(), missing());
    // Both have none, and the first one comes first.
    state.update_column("done", |column| column.name.clear());
    assert_eq!(state.missing_name(), missing());
    state.update_column("plan", |column| " Plans ".clone_into(&mut column.name));
    assert_eq!(
        state.missing_name(),
        Some(MissingName::Column {
            column_id: "done".to_owned()
        })
    );
}

/// The list leaves out Done and To Do, and still has the one that is saved.
#[test]
fn a_target_that_the_list_would_leave_out_stays_in_it() {
    let mut state = ManagerState::new(Some("plan"), &board(), &[], &[]);
    let offered = |state: &ManagerState| -> Vec<String> {
        let column = state.drafts["plan"].clone();
        let choices = plan_exit_choices(
            &state.lane_order,
            &state.drafts,
            &column,
            &state.new_draft_ids,
        );
        choices.into_iter().map(|choice| choice.value).collect()
    };
    assert_eq!(offered(&state), ["plan"]);
    state.update_column("plan", |column| {
        column.plan_exit_target_id = Some("done".to_owned());
    });
    assert_eq!(offered(&state), ["plan", "done"]);
}
