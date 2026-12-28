//! What a spec can do with a store, without a page: read it, write fields, call an action, and hear changes.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_spec_page::store_view::{Answer, Arguments, FUNCTION, RigError, StoreView, View};
use kangentic_spec_page::{actions, fields};
use kangentic_ui_stores::Store;
use kangentic_ui_stores::backlog::{BacklogField, BacklogState};
use serde_json::{Map, Value, json};

/// The backlog as a store with one action, so that no window is needed.
fn backlog() -> (Store<BacklogState>, Box<dyn StoreView>) {
    let store = Store::<BacklogState>::default();
    let view = View {
        name: "backlog",
        store: store.clone(),
        handle: store.clone(),
        read: Box::new(|| Err("nobody reads it here".to_owned())),
        field_name: BacklogField::as_str,
        write: fields!(BacklogState {
            "backlogSearchQuery" => search_query,
            "showNewDialog" => show_new_dialog,
        }),
        actions: actions!(|store: Store<BacklogState>, rest| {
            "search"(query: String) => {
                store.set(|state| state.search_query = query);
                Answer::now(&rest.values.len())
            },
        }),
    };
    (store, Box::new(view))
}

fn part(value: &Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn arguments(values: &[Value]) -> Arguments {
    Arguments {
        values: values.iter().cloned().collect(),
        functions: Vec::new(),
    }
}

#[test]
fn a_write_changes_its_fields_at_once_and_names_them() {
    let (store, view) = backlog();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let hears = Rc::clone(&heard);
    let subscription = view.subscribe(Box::new(move |names| {
        hears.borrow_mut().push(names.to_vec())
    }));
    view.write(part(
        &json!({ "backlogSearchQuery": "one", "showNewDialog": true }),
    ))
    .unwrap();
    let state = store.get();
    assert_eq!(
        (state.search_query.as_str(), state.show_new_dialog),
        ("one", true)
    );
    assert_eq!(heard.borrow().len(), 1, "one change for both");
    let mut names = heard.borrow()[0].clone();
    names.sort_unstable();
    assert_eq!(names, ["backlogSearchQuery", "showNewDialog"]);
    drop(subscription);
    view.write(part(&json!({ "showNewDialog": false })))
        .unwrap();
    assert_eq!(heard.borrow().len(), 1, "nobody hears after the end");
}

#[test]
fn a_write_that_is_refused_changes_nothing_and_says_that_the_rig_refused_it() {
    let (store, view) = backlog();
    let refusals = [
        json!({ "backlogSearchQuery": "one", "noSuchField": 1 }),
        json!({ "backlogSearchQuery": "one", "showNewDialog": "yes" }),
        json!({ "backlogSearchQuery": "one", "search": { FUNCTION: 0 } }),
    ];
    let errors: Vec<RigError> = refusals
        .iter()
        .map(|wish| view.write(part(wish)).unwrap_err())
        .collect();
    assert!(matches!(&errors[0], RigError::NoMember { member, .. } if member == "noSuchField"));
    assert!(matches!(&errors[1], RigError::Refused { member, .. } if member == "showNewDialog"));
    assert!(matches!(&errors[2], RigError::ReplacesAction { member, .. } if member == "search"));
    assert!(
        errors
            .iter()
            .all(|error| error.to_string().starts_with("rig: "))
    );
    assert_eq!(store.get().search_query, "");
}

#[test]
fn an_action_takes_its_values_in_order_and_leaves_the_rest() {
    let (store, view) = backlog();
    assert_eq!(view.actions(), ["search"]);
    let answer = view
        .call("search", arguments(&[json!("two"), json!("more")]))
        .unwrap();
    assert!(matches!(answer, Answer::Now(left) if left == json!(1)));
    assert_eq!(store.get().search_query, "two");
    let missing = view.call("find", arguments(&[])).err();
    assert!(matches!(missing, Some(RigError::NoMember { .. })));
    // A missing value is `null`, and a text is never null.
    let refused = view.call("search", arguments(&[])).err();
    assert!(matches!(refused, Some(RigError::Refused { .. })));
}

#[test]
fn a_function_of_the_spec_is_found_by_its_place() {
    let given = Arguments {
        values: [json!({ FUNCTION: 0 })].into(),
        functions: vec![Rc::new(|given| json!({ "given": given }))],
    };
    let function = given.function(&given.values[0]).unwrap();
    assert_eq!(function(&[json!("one")]), json!({ "given": ["one"] }));
    assert!(given.function(&json!({ FUNCTION: 1 })).is_none());
    assert!(given.function(&json!("text")).is_none());
}
