//! The components a walk can draw, and how a walk's state gets into their stores: `examples/original/draws.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::automations::describe::{AutomationRowMark, AutomationRowMarkKind};
use kangentic_shared_types::Number;
use kangentic_ui_common::tab_focus::tab_focus;
use kangentic_ui_helpers_board::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text, drag_started_text,
    sortable_role_description,
};
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over};
use kangentic_ui_kit::icon::{BOT, ZAP};
use kangentic_ui_sidebar::board_manager::automation_icons::{AutomationIcon, AutomationMarks};
use kangentic_ui_sidebar::board_manager::form_layout::{
    DisabledSectionNotice, GroupHeading, SECTION_FULL_SPAN, SECTION_GRID_CLASS, SectionCard, SettingField,
};
use kangentic_ui_sidebar::board_manager::pattern_lines_field::PatternLinesField;
use kangentic_ui_sidebar::board_manager::profile_bar::ProfileBar;
use kangentic_ui_sidebar::board_manager::profile_name_dialog::{ProfileNameDialog, ProfileNameMode};
use kangentic_ui_sidebar::board_manager::text_match_patterns_tip::TextMatchPatternsTip;
use kangentic_ui_sidebar::sidebar::project_sidebar::ProjectSidebar;
use kangentic_ui_stores::Shared;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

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

fn marks(props: &Value) -> Vec<AutomationRowMark> {
    let marks: Vec<Value> = given(props, "marks");
    let marks = marks.iter().map(|mark| AutomationRowMark {
        kind: AutomationRowMarkKind::ALL
            .iter()
            .copied()
            .find(|kind| mark["kind"] == kind.as_str())
            .unwrap(),
        label: given(mark, "label"),
        phrase: String::new(),
        count: given::<Option<Number>>(mark, "count"),
    });
    marks.collect()
}

#[component]
fn Layout() -> Element {
    rsx! {
        SectionCard {
            id: "trigger",
            label: "Trigger",
            icon: ZAP,
            info: "Runs when a task enters.",
            actions: rsx! {
                button { r#type: "button", "Add" }
            },
            class: "mt-1",
            div { class: SECTION_GRID_CLASS,
                SettingField {
                    label: "Agent",
                    description: "Which agent runs",
                    hint: rsx! {
                        span { "Reset" }
                    },
                    input {}
                }
                SettingField { label: "Model", class: SECTION_FULL_SPAN, input {} }
            }
            DisabledSectionNotice { reason: "Not for this column." }
            GroupHeading { label: "On enter",
                AutomationIcon { name: "bell", size: 16.0, class: "text-fg-muted" }
            }
            GroupHeading { label: "On exit",
                AutomationIcon { name: "none", size: 16.0, stroke_width: 1.75 }
            }
            SectionCard { id: "plain", label: "Plain", icon: BOT, "Text" }
        }
    }
}

#[component]
fn Patterns(tell: Tell, props: Rc<Value>) -> Element {
    let mut value = use_signal(|| given::<String>(&props, "value"));
    let insert = use_hook(|| CopyValue::new(None::<Callback<String>>));
    let has_tip: bool = given(&props, "tip");
    rsx! {
        PatternLinesField {
            value: value(),
            onchange: move |next: String| {
                tell.call(("change", json!(next)));
                value.set(next);
            },
            placeholder: "Ready for review",
            disabled: given::<bool>(&props, "disabled"),
            test_id: "patterns",
            joined_right: has_tip,
            end_adornment: has_tip.then(|| rsx! {
                TextMatchPatternsTip {}
            }),
            insert,
            aria_label: given::<Option<String>>(&props, "name"),
        }
        button {
            r#type: "button",
            "data-testid": "insert",
            onclick: move |_| {
                let place = insert();
                if let Some(insert) = place {
                    insert.call("{{title}}".to_owned());
                }
            },
            "Insert"
        }
    }
}

#[component]
fn Profiles(tell: Tell, props: Rc<Value>) -> Element {
    let mut active = use_signal(|| given::<Option<String>>(&props, "activeProfileId"));
    let tells = move |name: &'static str| move |()| tell.call((name, Value::Null));
    rsx! {
        ProfileBar {
            profiles: given::<Vec<_>>(&props, "profiles"),
            active_profile_id: active(),
            disabled: given::<bool>(&props, "disabled"),
            onselect: move |id: Option<String>| {
                tell.call(("select", json!(id)));
                active.set(id);
            },
            onnew: tells("new"),
            onduplicate: tells("duplicate"),
            onrename: tells("rename"),
            ondelete: tells("delete"),
        }
    }
}

#[component]
fn ProfileName(tell: Tell, props: Rc<Value>) -> Element {
    let mut value = use_signal(|| given::<String>(&props, "value"));
    rsx! {
        ProfileNameDialog {
            mode: match given::<String>(&props, "mode").as_str() {
                "rename" => ProfileNameMode::Rename,
                "duplicate" => ProfileNameMode::Duplicate,
                _ => ProfileNameMode::New,
            },
            value: value(),
            existing_names: given::<Vec<String>>(&props, "existingNames"),
            source_name: given::<String>(&props, "sourceName"),
            onchange: move |next| value.set(next),
            onconfirm: move |name: String| tell.call(("confirm", json!(name))),
            oncancel: move |()| tell.call(("cancel", Value::Null)),
        }
    }
}

/// Every walk's component. Its page has given it all it asks for.
#[component]
pub fn Draw(name: String, props: Rc<Value>, tell: Tell) -> Element {
    match name.as_str() {
        "layout" => rsx! {
            Layout {}
        },
        "marks" => rsx! {
            div { class: "flex gap-2",
                AutomationMarks { marks: marks(&props) }
            }
        },
        "patterns" => rsx! {
            Patterns { props, tell }
        },
        "profileBar" => rsx! {
            Profiles { props, tell }
        },
        "profileName" => rsx! {
            ProfileName { props, tell }
        },
        "sidebar" => rsx! {
            ProjectSidebar { ontogglesidebar: move |()| tell.call(("hide", Value::Null)) }
        },
        other => rsx! {
            "There is no {other}"
        },
    }
}
