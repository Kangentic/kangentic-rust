//! The components a walk can draw, and how a walk's state gets into their stores: `examples/original/draws.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::tab_focus::tab_focus;
use kangentic_ui_helpers_board::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text, drag_started_text,
    sortable_role_description,
};
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over};
use kangentic_ui_sidebar::sidebar::project_sidebar::ProjectSidebar;
use kangentic_ui_stores::Shared;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::FakeApp;

/// Writes down that a component called one of its callbacks, and with what.
pub type Tell = Callback<(&'static str, Value)>;

/// A property of the original, or its default when the walk leaves it out.
pub fn given<T: DeserializeOwned + Default>(props: &Value, name: &str) -> T {
    match props.get(name) {
        Some(value) => serde_json::from_value(value.clone()).unwrap(),
        None => T::default(),
    }
}

fn rows<Row: DeserializeOwned>(state: &Value, name: &str) -> Shared<Vec<Shared<Row>>> {
    let rows: Vec<Row> = given(state, name);
    Shared::new(rows.into_iter().map(Shared::new).collect())
}

/// Puts what a walk says the stores hold in them, and leaves the rest as it is.
pub fn fill(app: &FakeApp, state: &Value) {
    let has = |name: &str| state.get(name).is_some();
    let stores = &app.app;
    stores.projects.set(|projects| {
        if has("projects") {
            projects.projects = rows(state, "projects");
        }
        if has("groups") {
            projects.groups = rows(state, "groups");
        }
        if has("open") {
            let id: String = given(state, "open");
            projects.current_project = projects.project(&id).cloned();
        }
        if has("paused") {
            projects.apply_paused_tasks(given(state, "paused"));
        }
    });
    stores.sessions.set(|sessions| {
        if has("sessions") {
            sessions.sessions = rows(state, "sessions");
        }
        if has("activity") {
            sessions.session_activity = Shared::new(given(state, "activity"));
        }
    });
    stores.hosts.set(|ssh| {
        if has("hosts") {
            ssh.hosts = Shared::new(given(state, "hosts"));
        }
    });
}

/// What a drag says to a screen reader, as `crates/app` gives it.
pub struct Help;

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match &over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, _: &web_sys::Element) -> bool {
        tab_focus().focus_came_from_tab()
    }
}

/// Every walk's component. Its page has given it all it asks for.
#[component]
pub fn Draw(name: String, props: Rc<Value>, tell: Tell) -> Element {
    match name.as_str() {
        "sidebar" => rsx! {
            ProjectSidebar { ontogglesidebar: move |()| tell.call(("hide", Value::Null)) }
        },
        other => rsx! {
            "There is no {other}"
        },
    }
}
