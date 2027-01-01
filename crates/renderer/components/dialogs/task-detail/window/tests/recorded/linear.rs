//! Connecting Linear, and picking one of its teams. The components here are those of `fixtures/record/linear.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::ImportSource;
use kangentic_ui_backlog::import::import_providers::PROVIDERS;
use kangentic_ui_common::asking::{Host, use_lasting_callback};
use kangentic_ui_stores_board::screen::Life;
use kangentic_ui_task_detail::linear::{LinearSetupDialog, LinearTeamPicker};
use serde_json::{Value, json};

use super::stage::{Scene, Shown, Stage, read};

/// The scene, which writes down what is reported in it.
fn use_scene() -> Rc<Scene> {
    let scene = use_context::<Rc<Scene>>();
    let listens = Rc::clone(&scene);
    use_hook(move || listens.listen_to_reports());
    scene
}

#[component]
fn Setup(with: Value) -> Element {
    let scene = use_scene();
    let hears = Rc::clone(&scene);
    // The screen that opened the dialog stays, and hears of a key that is saved after the dialog went.
    use_context_provider(|| Host(Life::default()));
    let onsaved = use_lasting_callback(move |()| scene.note(json!(["saved"])));
    let initial_error: Option<String> = read(&with["initialError"]);
    rsx! {
        LinearSetupDialog {
            onclose: move |()| hears.note(json!(["closed"])),
            onsaved,
            initial_error,
            prefill: None,
            notice: None,
        }
    }
}

#[component]
fn Picker(with: Value) -> Element {
    let scene = use_scene();
    let says = |name: &'static str| {
        let scene = Rc::clone(&scene);
        move |value: String| scene.note(json!([name, value]))
    };
    let opens = says("opens");
    let goes_back = Rc::clone(&scene);
    let existing_sources: Vec<ImportSource> =
        with.get("existingSources").map(read).unwrap_or_default();
    let provider = PROVIDERS
        .iter()
        .find(|provider| provider.id == "linear")
        .unwrap();
    rsx! {
        LinearTeamPicker {
            provider,
            existing_sources,
            onpick: says("picks"),
            onopenexisting: move |source: ImportSource| opens(source.id),
            onback: move |()| goes_back.note(json!(["back"])),
            onauthfailed: says("sign-in failed"),
            busy: with["busy"] == true,
            error: read::<Option<String>>(&with["error"]),
        }
    }
}

fn step(_: &Stage, name: &str, _: &[Value]) {
    unreachable!("{name}")
}

pub const SETUP: Shown = Shown {
    view: |with| {
        rsx! {
            Setup { with: with.clone() }
        }
    },
    step,
};

pub const PICKER: Shown = Shown {
    view: |with| {
        rsx! {
            Picker { with: with.clone() }
        }
    },
    step,
};

#[test]
fn linear_is_connected_as_in_the_original() {
    super::play::check_drawn("linear-setup-dialog", SETUP);
}

#[test]
fn a_team_of_linear_is_picked_as_in_the_original() {
    super::play::check_drawn("linear-team-picker", PICKER);
}
