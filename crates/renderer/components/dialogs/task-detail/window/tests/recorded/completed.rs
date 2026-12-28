//! A finished task's window.

use dioxus::prelude::*;
use kangentic_shared_types::Task;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::sessions::CompletedViewRequest;
use kangentic_ui_task_detail::completed::completed_task_view::CompletedTaskView;
use serde_json::{Value, json};

use super::stage::{Shown, Stage, read};

fn view(props: &Value) -> Element {
    let task: Shared<Task> = Shared::new(read(&props["task"]));
    let description = props["description"].as_str().map(|text| {
        rsx! {
            p { {text} }
        }
    });
    rsx! {
        CompletedTaskView {
            task,
            project_id: "p1",
            description,
            is_focused: props["isFocused"] == true,
        }
    }
}

fn step(stage: &Stage, name: &str, values: &[Value]) {
    let app = &stage.fake.app;
    match name {
        "config" => drop(app.configs.store().set(|state| {
            let mut config = serde_json::to_value(&*state.config).unwrap();
            let settings = config.as_object_mut().unwrap();
            settings.shift_remove("knowledgeGraph");
            if let Some(given) = values[0].get("knowledgeGraph") {
                settings.insert("knowledgeGraph".to_owned(), given.clone());
            }
            state.config = Shared::new(read(&config));
            let agents = values[0].get("agentList");
            state.agent_list = Shared::new(agents.map(read).unwrap_or_default());
        })),
        "request" => {
            let request: CompletedViewRequest = read(&values[0]);
            app.replica
                .set(|state| state.completed_view_request = Some(Shared::new(request)));
        }
        "picked" => {
            let state = app.replica.get();
            stage.scene.note(json!(["picked", {
                "request": state.completed_view_request,
                "commit": state.changes_selected_commit,
                "file": state.changes_selected_file,
            }]));
        }
        "popOuts" => drop(app.pages.pop_outs.set(|state| {
            let keys: Vec<String> = read(&values[0]);
            state.set_open(keys);
        })),
        other => unreachable!("{other}"),
    }
}

pub const COMPLETED: Shown = Shown { view, step };

#[test]
fn a_finished_task_shows_what_the_original_shows() {
    super::play::check_drawn("completed-task-view", COMPLETED);
}
