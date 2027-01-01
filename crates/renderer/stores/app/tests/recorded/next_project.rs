//! Which project opens when the open one goes.

use kangentic_port_fixtures::load;
use kangentic_shared_types::Project;
use kangentic_ui_stores::next_project::next_project_to_open;
use serde_json::{Value, json};

/// A whole project from the few fields a recording gives.
fn project(fields: &Value) -> Project {
    let mut whole = json!({
        "id": "p", "name": "", "path": "", "default_agent": "", "position": 0, "last_opened": "",
        "created_at": "", "github_url": null, "default_model": null, "default_effort": null,
        "group_id": null,
    });
    for (name, value) in fields.as_object().unwrap() {
        whole[name] = value.clone();
    }
    serde_json::from_value(whole).unwrap()
}

#[test]
fn picks_the_next_project() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "next-project") {
        let projects: Vec<Value> = case.argument(0);
        let projects: Vec<Project> = projects.iter().map(project).collect();
        let gone: Option<String> = case.argument(1);
        let next = next_project_to_open(&projects, gone.as_deref());
        case.assert_returns(&next.map(|project| &project.id));
    }
}
