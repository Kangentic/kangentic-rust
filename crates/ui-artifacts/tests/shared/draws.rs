//! Each component by the name `examples/original/draws.tsx` has for it, with the same props and stores. The markup
//! tests and the example pages both draw from here.
#![allow(dead_code, reason = "the tests and the example pages each use a part of it")]

use dioxus::prelude::*;
use jiff::Timestamp;
use kangentic_shared_content::artifacts::viewer_protocol::ViewerTool;
use kangentic_shared_types::{LocalArtifact, TaskArtifact, TaskArtifactChanges, ViewerFit, ViewerVersionRef};
use kangentic_ui_artifacts::artifacts::artifacts_chip::{ArtifactsCardChip, ArtifactsChip};
use kangentic_ui_artifacts::artifacts::artifacts_field::ArtifactsField;
use kangentic_ui_artifacts::artifacts::view::agent_back_button::AgentBackButton;
use kangentic_ui_artifacts::artifacts::view::artifact_card::{ArtifactCard, CardAccount};
use kangentic_ui_artifacts::artifacts::view::artifact_no_agent_row::ArtifactNoAgentRow;
use kangentic_ui_artifacts::artifacts::view::artifact_publish_button::{
    ArtifactPublishButton, use_publish_button_state,
};
use kangentic_ui_artifacts::artifacts::view::artifact_toolbar::ArtifactToolbar;
use kangentic_ui_artifacts::artifacts::view::artifacts_intro_card::ArtifactsIntroCard;
use kangentic_ui_artifacts::artifacts::view::floating_pill::{ArtifactPill, FloatingRow};
use kangentic_ui_artifacts::artifacts::view::mark_note_field::MarkNoteField;
use kangentic_ui_artifacts::artifacts::view::zoom_control::ZoomControl;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::local_artifacts::ArtifactStill;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::shared::{FakeApp, task};

/// The time in both pages, and in the recording.
const NOW: &str = "2026-12-05T10:00:00Z";

/// What a walk draws.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Drawing {
    pub draw: String,
    #[serde(default)]
    pub props: Value,
    #[serde(default)]
    pub state: Value,
}

/// A property of the original, or its default when the walk leaves it out.
pub fn given<T: DeserializeOwned + Default>(props: &Value, name: &str) -> T {
    let Some(value) = props.get(name) else {
        return T::default();
    };
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{name} could not be read: {error}"))
}

/// One that is always there.
fn needed<T: DeserializeOwned>(props: &Value, name: &str) -> T {
    given::<Option<T>>(props, name).unwrap_or_else(|| panic!("{name} is missing"))
}

/// Puts what a walk says the stores hold in them, and leaves the rest as it is.
pub fn fill(app: &FakeApp, state: &Value) {
    app.window
        .now
        .set(NOW.parse::<Timestamp>().unwrap().as_millisecond());
    let has = |name: &str| state.get(name).is_some();
    let stores = &app.app;
    if has("project") {
        stores.projects.set(|projects| {
            projects.current_project = given::<Option<_>>(state, "project").map(Shared::new);
        });
    }
    stores.configs.set(|configs| {
        if has("agentList") {
            configs.agent_list = Shared::new(given(state, "agentList"));
        }
        if has("artifacts") {
            let mut config = (*configs.config).clone();
            config.artifacts = given(state, "artifacts");
            configs.config = Shared::new(config);
            configs.global_config = configs.config.clone();
        }
    });
    if has("removedNames") {
        stores.accounts.set(|accounts| {
            accounts.removed_names =
                given::<indexmap::IndexMap<String, String>>(state, "removedNames").into();
        });
    }
    stores.local_artifacts.store().set(|local| {
        for (key, data_url) in given::<indexmap::IndexMap<String, Option<String>>>(state, "stills") {
            let saved_at = String::new();
            kangentic_ui_stores::put(&mut local.stills, &key, ArtifactStill { saved_at, data_url });
        }
        if has("publishing") {
            local.publishing = given::<indexmap::IndexMap<_, _>>(state, "publishing").into();
        }
    });
    stores.sessions.set(|sessions| {
        if has("sessions") {
            let rows: Vec<kangentic_shared_types::Session> = given(state, "sessions");
            sessions.sessions = Shared::new(rows.into_iter().map(Shared::new).collect());
        }
        if has("sessionActivity") {
            sessions.session_activity = given::<indexmap::IndexMap<_, _>>(state, "sessionActivity").into();
        }
        if has("sessionActivityReason") {
            let reasons: indexmap::IndexMap<String, kangentic_shared_types::ActivityReason> =
                given(state, "sessionActivityReason");
            let reasons = reasons.into_iter().map(|(id, reason)| (id, Shared::new(reason)));
            sessions.session_activity_reason = reasons.collect::<indexmap::IndexMap<_, _>>().into();
        }
    });
}

/// Tells the walk of a call to the screen around the component.
#[derive(Clone, Copy, PartialEq)]
pub struct Told(pub Callback<(&'static str, Value)>);

/// A handler of an event with nothing in it.
fn use_told(name: &'static str) -> Callback<()> {
    let told = use_context::<Told>().0;
    use_callback(move |()| told.call((name, Value::Null)))
}

#[component]
pub fn Drawn(draw: String, props: Value) -> Element {
    match draw.as_str() {
        "chip" => rsx! {
            ArtifactsChip { task: task(&props["task"]), test_id: "chip" }
        },
        "card-chip" => rsx! {
            ArtifactsCardChip { task: task(&props["task"]), test_id: "chip" }
        },
        "field" => rsx! {
            ShownField { walked: props }
        },
        "card" => rsx! {
            ShownCard { walked: props }
        },
        "floating" => rsx! {
            ShownFloating { walked: props }
        },
        "zoom" => rsx! {
            ShownZoom { walked: props }
        },
        "toolbar" => rsx! {
            ShownToolbar { walked: props }
        },
        "agent-back" => rsx! {
            ShownAgentBack {}
        },
        "no-agent" => rsx! {
            ArtifactNoAgentRow {}
        },
        "intro" => rsx! {
            ShownIntro {}
        },
        "publish" => rsx! {
            ShownPublish { walked: props }
        },
        "mark-note" => rsx! {
            ShownMarkNote { walked: props }
        },
        other => panic!("{other} is drawn nowhere"),
    }
}

#[component]
fn ShownField(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let mut changes = use_signal(|| given::<TaskArtifactChanges>(&walked, "changes"));
    rsx! {
        ArtifactsField {
            task_id: "t1",
            artifacts: given::<Vec<TaskArtifact>>(&walked, "artifacts"),
            changes: changes(),
            onchange: move |next: TaskArtifactChanges| {
                told.call(("change", json!(next)));
                changes.set(next);
            },
        }
    }
}

#[component]
fn ShownCard(walked: Value) -> Element {
    let press = use_told("press");
    let account = walked.get("account").map(|account| CardAccount {
        name: given(account, "name"),
        time: given(account, "time"),
    });
    rsx! {
        ArtifactCard {
            project_id: "p1",
            task_id: "t1",
            artifact: given::<Option<LocalArtifact>>(&walked, "artifact"),
            name: given::<String>(&walked, "name"),
            url: given::<Option<String>>(&walked, "url"),
            platform_id: given::<Option<String>>(&walked, "platformId"),
            age: given::<Option<String>>(&walked, "age"),
            account,
            busy: given::<bool>(&walked, "busy"),
            busy_test_id: "card-busy",
            onclick: move |_| press.call(()),
            "data-testid": "card",
        }
    }
}

#[component]
fn ShownFloating(walked: Value) -> Element {
    let back = use_told("back");
    rsx! {
        div { position: "relative", height: "80px",
            FloatingRow {
                left: rsx! {
                    ArtifactPill { onback: back, "Pricing page" }
                },
                right: given::<bool>(&walked, "hasRight").then(|| rsx! {
                    "Corner"
                }),
            }
        }
    }
}

#[component]
fn ShownZoom(walked: Value) -> Element {
    let (reset, width, view) = (use_told("reset"), use_told("width"), use_told("view"));
    rsx! {
        ZoomControl {
            zoom: given::<Option<f64>>(&walked, "zoom"),
            fit: given::<Option<ViewerFit>>(&walked, "fit"),
            onreset: reset,
            onfitwidth: given::<bool>(&walked, "hasWidth").then_some(width),
            onfitview: view,
        }
    }
}

#[component]
fn ShownToolbar(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let mut tool = use_signal(|| needed::<ViewerTool>(&walked, "tool"));
    rsx! {
        ArtifactToolbar {
            tool: tool(),
            ontool: move |next: ViewerTool| {
                told.call(("tool", json!(next)));
                tool.set(next);
            },
        }
    }
}

#[component]
fn ShownAgentBack() -> Element {
    rsx! {
        AgentBackButton { task_id: "t1", onshowagent: use_told("agent") }
    }
}

#[component]
fn ShownIntro() -> Element {
    let dismiss = use_told("dismiss");
    rsx! {
        div { position: "relative", height: "560px",
            ArtifactsIntroCard { ondismiss: dismiss }
        }
    }
}

#[component]
fn ShownPublish(walked: Value) -> Element {
    let artifact: LocalArtifact = needed(&walked, "artifact");
    let shown: Option<ViewerVersionRef> = given(&walked, "shown");
    let state = use_publish_button_state("p1", "t1", &artifact, shown.as_ref());
    rsx! {
        if let Some(state) = state {
            ArtifactPublishButton { project_id: "p1", task_id: "t1", artifact, shown, state }
        }
    }
}

#[component]
fn ShownMarkNote(walked: Value) -> Element {
    let told = use_context::<Told>().0;
    let mut text = use_signal(String::new);
    rsx! {
        div { position: "relative", width: "600px", height: "400px",
            MarkNoteField {
                number: needed(&walked, "number"),
                pending: given::<bool>(&walked, "pending"),
                places: needed(&walked, "places"),
                text: text(),
                ontext: move |next: String| {
                    told.call(("text", json!(next)));
                    text.set(next);
                },
                moving: given::<bool>(&walked, "moving"),
                clear: needed(&walked, "clear"),
                focus_key: given::<u32>(&walked, "focusKey"),
                onsubmit: use_told("submit"),
                onsendall: use_told("send-all"),
                oncancel: use_told("cancel"),
            }
        }
    }
}
