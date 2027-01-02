//! What opening another project does to the stores and the windows.

use std::cell::RefCell;

use dioxus::prelude::*;
use kangentic_ui_app::MainWindow;
use kangentic_ui_app::hooks::use_project_switch_effect::use_project_switch_effect;
use serde_json::{Value, json};

use crate::app_stores::{Scene, compare};
use crate::hooks::on_page;

#[component]
fn Root() -> Element {
    use_project_switch_effect(&use_context::<MainWindow>());
    rsx! {}
}

#[test]
fn a_switch_does_what_the_original_did() {
    let mounted = RefCell::new(Vec::new());
    let act = |scene: &Scene, step: &str, _: &[Value]| {
        match step {
            "mount" => {
                let dom = VirtualDom::new(Root).with_root_context(scene.app.clone());
                mounted.borrow_mut().push(on_page(&scene.window, dom));
            }
            "cancelSync" => scene.app.stores.replica.cancel_sync(),
            "retained" => {
                let retained = &scene.app.windows.layers.retained_tasks;
                let kept = ["a1", "a2", "a3"]
                    .into_iter()
                    .filter(|id| retained.get(id).is_some());
                let line = json!(["retained", kept.collect::<Vec<_>>()]);
                scene.window.note(line);
            }
            _ => return false,
        }
        true
    };
    compare("project-switch", act);
    compare("newer/project-switch", act);
}
