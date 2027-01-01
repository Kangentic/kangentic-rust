//! Each component by the name `examples/original/draws.tsx` has for it, with the same props and stores. The markup
//! tests and the example pages both draw from here.
#![allow(
    dead_code,
    reason = "the tests and the example pages each use a part of it"
)]

use std::collections::HashMap;

use dioxus::prelude::*;
use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_i18n::Locale;
use kangentic_shared_content::artifacts::viewer_protocol::ViewerTool;
use kangentic_shared_types::ipc;
use kangentic_shared_types::{
    LocalArtifact, OnboardingStepKey, OrUnknown, PermissionMode, Swimlane, TaskArtifact,
    TaskArtifactChanges, ViewerFit, ViewerVersionRef,
};
use kangentic_ui_artifacts::app::use_artifacts_app;
use kangentic_ui_artifacts::artifacts::artifacts_chip::{ArtifactsCardChip, ArtifactsChip};
use kangentic_ui_artifacts::artifacts::artifacts_field::ArtifactsField;
use kangentic_ui_artifacts::artifacts::view::agent::agent_back_button::AgentBackButton;
use kangentic_ui_artifacts::artifacts::view::agent::artifact_no_agent_row::ArtifactNoAgentRow;
use kangentic_ui_artifacts::artifacts::view::artifact_toolbar::ArtifactToolbar;
use kangentic_ui_artifacts::artifacts::view::artifacts_view::{ArtifactsView, ArtifactsViewMotion};
use kangentic_ui_artifacts::artifacts::view::floating_pill::{ArtifactPill, FloatingRow};
use kangentic_ui_artifacts::artifacts::view::links::artifact_publish_button::{
    ArtifactPublishButton, use_publish_button_state,
};
use kangentic_ui_artifacts::artifacts::view::notes::mark_note_field::MarkNoteField;
use kangentic_ui_artifacts::artifacts::view::overview::artifact_card::{ArtifactCard, CardAccount};
use kangentic_ui_artifacts::artifacts::view::overview::artifacts_intro_card::ArtifactsIntroCard;
use kangentic_ui_artifacts::artifacts::view::overview::zoom_control::ZoomControl;
use kangentic_ui_artifacts::language::language_restart_dialog::LanguageRestartDialog;
use kangentic_ui_artifacts::language::language_suggestion::LanguageSuggestion;
use kangentic_ui_artifacts::onboarding::overseer_mascot::{OverseerMascot, OverseerSequence};
use kangentic_ui_artifacts::onboarding::walkthrough_layer::WalkthroughLayer;
use kangentic_ui_artifacts::onboarding::welcome_checklist_dialog::WelcomeChecklistDialog;
use kangentic_ui_common::outside::{KeybindingOptions, LinkOpener, Outside};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_hooks::input::use_keybinding::combo_of;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::local_artifacts::{
    ArtifactBuilding, ArtifactImport, ArtifactLinkCopyState, ArtifactStill, LocalArtifactsState,
    TaskLocalArtifacts,
};
use kangentic_ui_stores::{Shared, Store};
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::outside::Example;
use super::shared::drawn::guest_stage;
use super::shared::{FakeApp, task};

/// The time in both pages, and in the recording.
const NOW: &str = "2026-12-05T10:00:00Z";

/// The example of `ui-common`, with the keys the person set in the tips. It hands on what these components use.
pub struct WithSetKeys {
    pub example: Example,
    pub config: Store<ConfigState>,
}

impl Outside for WithSetKeys {
    fn effective_combo(&self, action_id: &str) -> String {
        combo_of(&self.config.get(), action_id)
    }

    fn overlay_gate(&self) -> OverlayGate {
        self.example.overlay_gate()
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        self.example.use_keybinding(action_id, options, handle);
    }

    fn use_spinner_wait(&self) -> bool {
        self.example.use_spinner_wait()
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        self.example.place_popover(trigger, popover, options)
    }

    fn use_link_opener(&self, task_id: Option<&str>) -> LinkOpener {
        self.example.use_link_opener(task_id)
    }
}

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
    serde_json::from_value(value.clone())
        .unwrap_or_else(|error| panic!("{name} could not be read: {error}"))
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
        if has("permissionMode") {
            let mut config = (*configs.config).clone();
            config.agent.permission_mode =
                needed::<OrUnknown<PermissionMode>>(state, "permissionMode");
            configs.config = Shared::new(config);
        }
        if has("onboardingBaseline") {
            let mut config = (*configs.config).clone();
            config.onboarding_baseline = given(state, "onboardingBaseline");
            configs.config = Shared::new(config);
        }
        if has("hotkeyOverrides") {
            let mut config = (*configs.global_config).clone();
            config.hotkey_overrides = given(state, "hotkeyOverrides");
            configs.global_config = Shared::new(config);
        }
        if has("introSeen") {
            let mut config = (*configs.config).clone();
            config.artifacts_intro_seen = given(state, "introSeen");
            configs.config = Shared::new(config);
            configs.loading = false;
        }
        if has("walkthroughStep") {
            configs.walkthrough_step = given::<Option<OnboardingStepKey>>(state, "walkthroughStep");
        }
        if has("onboardingChecklistOpen") {
            configs.onboarding_checklist_open = given(state, "onboardingChecklistOpen");
        }
        if has("onboardingStepsCompleted") {
            configs.onboarding_steps_completed = given::<IndexMap<String, Vec<OnboardingStepKey>>>(
                state,
                "onboardingStepsCompleted",
            )
            .into();
        }
        if has("settingsOpen") {
            configs.settings_open = given(state, "settingsOpen");
        }
    });
    stores.board.set(|board| {
        if has("swimlanes") {
            let lanes: Vec<Swimlane> = given(state, "swimlanes");
            board.swimlanes = Shared::new(lanes.into_iter().map(Shared::new).collect());
        }
        if has("tasks") {
            let tasks: Vec<Value> = given(state, "tasks");
            board.tasks = Shared::new(tasks.iter().map(task).collect());
        }
        if has("boardManagerOpen") {
            board.board_manager_open = given(state, "boardManagerOpen");
        }
    });
    if has("removedNames") {
        stores.accounts.set(|accounts| {
            accounts.removed_names =
                given::<indexmap::IndexMap<String, String>>(state, "removedNames").into();
        });
    }
    stores.local_artifacts.store().set(|local| {
        for (key, data_url) in given::<indexmap::IndexMap<String, Option<String>>>(state, "stills")
        {
            let saved_at = String::new();
            kangentic_ui_stores::put(
                &mut local.stills,
                &key,
                ArtifactStill { saved_at, data_url },
            );
        }
        if has("publishing") {
            local.publishing = given::<indexmap::IndexMap<_, _>>(state, "publishing").into();
        }
        fill_local_artifacts(local, state);
    });
    stores.sessions.set(|sessions| {
        if has("sessions") {
            let rows: Vec<kangentic_shared_types::Session> = given(state, "sessions");
            sessions.sessions = Shared::new(rows.into_iter().map(Shared::new).collect());
        }
        if has("sessionActivity") {
            sessions.session_activity =
                given::<indexmap::IndexMap<_, _>>(state, "sessionActivity").into();
        }
        if has("sessionActivityReason") {
            let reasons: indexmap::IndexMap<String, kangentic_shared_types::ActivityReason> =
                given(state, "sessionActivityReason");
            let reasons = reasons
                .into_iter()
                .map(|(id, reason)| (id, Shared::new(reason)));
            sessions.session_activity_reason = reasons.collect::<indexmap::IndexMap<_, _>>().into();
        }
        fill_panels(sessions, state);
    });
    if has("projects") {
        app.window
            .projects
            .set(|projects| projects.projects = given(state, "projects"));
    }
    let paths: HashMap<String, String> = given(state, "paths");
    app.window.paths.borrow_mut().extend(paths);
    if let Some(guest) = state.get("liveLinkEscape") {
        app.window.push(ipc::ARTIFACTS_LIVE_LINK_ESCAPE, guest);
    }
    for (name, method) in [("guestAnswers", "answers"), ("guestSays", "says")] {
        if let Some(said) = state.get(name) {
            guest_stage(method, Some(said));
        }
    }
}

fn fill_local_artifacts(local: &mut LocalArtifactsState, state: &Value) {
    let has = |name: &str| state.get(name).is_some();
    if has("listed") {
        let listed = TaskLocalArtifacts {
            project_id: "p1".to_owned(),
            task_id: "t1".to_owned(),
            artifacts: given(state, "listed"),
            failed: given(state, "listFailed"),
        };
        local.by_key = IndexMap::from([("p1:t1".to_owned(), Shared::new(listed))]).into();
    }
    if has("building") {
        let building = given::<IndexMap<String, Value>>(state, "building").into_iter();
        let building = building.map(|(key, building)| {
            let building = ArtifactBuilding {
                session_id: given(&building, "sessionId"),
                artifact_id: given(&building, "artifactId"),
                latest_at_send: given(&building, "latestAtSend"),
                started_at: given(&building, "startedAt"),
            };
            (key, building)
        });
        local.building = building.collect::<IndexMap<_, _>>().into();
    }
    if has("imports") {
        let imports = given::<IndexMap<String, Value>>(state, "imports").into_iter();
        let imports = imports.map(|(key, import)| {
            let import = ArtifactImport {
                import_id: given(&import, "importId"),
                file_name: given(&import, "fileName"),
                sent_bytes: needed(&import, "sentBytes"),
                total_bytes: given(&import, "totalBytes"),
                canceled: given(&import, "canceled"),
            };
            (key, import)
        });
        local.imports = imports.collect::<IndexMap<_, _>>().into();
    }
    if has("linkCopies") {
        let copies = given::<IndexMap<String, Value>>(state, "linkCopies").into_iter();
        let copies = copies.map(|(key, copy)| {
            let shows_live = given(&copy, "showsLive");
            let copy = match given::<String>(&copy, "status").as_str() {
                "copying" => ArtifactLinkCopyState::Copying { shows_live },
                "unopened" => ArtifactLinkCopyState::Unopened { shows_live },
                "saved" => ArtifactLinkCopyState::Saved {
                    artifact_id: given(&copy, "artifactId"),
                },
                other => panic!("no walk has a copy that is {other}"),
            };
            (key, copy)
        });
        local.link_copies = copies.collect::<IndexMap<_, _>>().into();
    }
    if has("retaking") {
        local.retaking = given::<IndexMap<String, bool>>(state, "retaking").into();
    }
}

/// By a task's id.
fn by_task<T: DeserializeOwned>(state: &Value, name: &str) -> IndexMap<String, Shared<T>> {
    let held = given::<IndexMap<String, T>>(state, name).into_iter();
    held.map(|(id, value)| (id, Shared::new(value))).collect()
}

fn fill_panels(sessions: &mut SessionState, state: &Value) {
    let has = |name: &str| state.get(name).is_some();
    if has("sessionUsage") {
        sessions.session_usage = by_task(state, "sessionUsage").into();
    }
    if has("spawnProgress") {
        sessions.spawn_progress = given::<IndexMap<String, String>>(state, "spawnProgress").into();
    }
    if has("sessionsHydrated") {
        sessions.sessions_hydrated = given(state, "sessionsHydrated");
    }
    if has("artifactsSelected") {
        sessions.artifacts_selected =
            given::<IndexMap<String, String>>(state, "artifactsSelected").into();
    }
    if has("artifactsLink") {
        sessions.artifacts_link = given::<IndexMap<String, String>>(state, "artifactsLink").into();
    }
    if has("artifactsPlace") {
        sessions.artifacts_place = by_task(state, "artifactsPlace").into();
    }
    if has("artifactsShowVersion") {
        sessions.artifacts_show_version = by_task(state, "artifactsShowVersion").into();
    }
    if has("artifactsNotes") {
        let notes = given::<IndexMap<String, Value>>(state, "artifactsNotes").into_iter();
        let notes = notes.map(|(task_id, notes)| {
            let notes = json!({ "of": notes });
            (task_id, by_task(&notes, "of").into())
        });
        sessions.artifacts_notes = notes.collect::<IndexMap<_, _>>().into();
    }
    if has("artifactsTyped") {
        let typed = given::<IndexMap<String, Value>>(state, "artifactsTyped").into_iter();
        let typed = typed.map(|(task_id, typed)| {
            let typed = json!({ "of": typed });
            (task_id, by_task(&typed, "of").into())
        });
        sessions.artifacts_typed = typed.collect::<IndexMap<_, _>>().into();
    }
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
        "view" => rsx! {
            ShownView { walked: props }
        },
        "mascot" => rsx! {
            ShownMascot { walked: props }
        },
        "language-restart" => rsx! {
            ShownLanguageRestart { walked: props }
        },
        "language-suggestion" => rsx! {
            ShownLanguageSuggestion {}
        },
        "welcome" => rsx! {
            ShownWelcome {}
        },
        "walkthrough" => rsx! {
            ShownWalkthrough {}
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

/// All the big views are in this one: the overview, the open artifact with its canvas, a link that opens, and the agent.
#[component]
fn ShownView(walked: Value) -> Element {
    let height = given::<Option<f64>>(&walked, "height").unwrap_or(600.0);
    let or_yes = |name: &str| given::<Option<bool>>(&walked, name).unwrap_or(true);
    let motion = match given::<Option<String>>(&walked, "motion").as_deref() {
        None => None,
        Some("enter") => Some(ArtifactsViewMotion::Enter),
        Some("exit") => Some(ArtifactsViewMotion::Exit),
        Some(other) => panic!("the view has no {other}"),
    };
    rsx! {
        div { position: "relative", height: "{height}px",
            ArtifactsView {
                task: (*task(&walked["task"])).clone(),
                project_id: "p1",
                showing: or_yes("showing"),
                owns_keys: or_yes("ownsKeys"),
                onshowagent: use_told("agent"),
                motion,
                onmotionend: use_told("motion-end"),
            }
        }
    }
}

#[component]
fn ShownMascot(walked: Value) -> Element {
    let sequence = |name: &str| match given::<Option<String>>(&walked, name)?.as_str() {
        "none" => Some(OverseerSequence::None),
        "wave-once" => Some(OverseerSequence::WaveOnce),
        "blink-loop" => Some(OverseerSequence::BlinkLoop),
        other => panic!("the mascot has no {other}"),
    };
    rsx! {
        OverseerMascot {
            scale: needed::<u32>(&walked, "scale"),
            sequence: sequence("sequence").unwrap_or_default(),
            intro: sequence("intro"),
            class: given::<String>(&walked, "className"),
        }
    }
}

#[component]
fn ShownLanguageRestart(walked: Value) -> Element {
    let locale = |name: &str| Locale::from_code(&needed::<String>(&walked, name)).unwrap();
    rsx! {
        LanguageRestartDialog {
            locale: locale("locale"),
            words_in: locale("wordsIn"),
            onconfirm: use_told("confirm"),
            oncancel: use_told("cancel"),
        }
    }
}

/// The toasts of the app, as far as their buttons go. The real ones are another crate's.
#[component]
fn ShownLanguageSuggestion() -> Element {
    let toasts = use_artifacts_app().toasts.clone();
    let mut is_there = use_signal(|| true);
    let shown = use_store(toasts.store(), |toasts| {
        let shown = toasts.toasts.iter().map(|toast| {
            let label = toast.action.as_ref().map(|action| action.label.clone());
            (toast.id.clone(), label)
        });
        shown.collect::<Vec<_>>()
    });
    rsx! {
        button {
            r#type: "button",
            "data-testid": "leave",
            onclick: move |_| is_there.toggle(),
            "Leave"
        }
        if is_there() {
            LanguageSuggestion {}
        }
        for (id , label) in shown {
            p { key: "{id}",
                button {
                    r#type: "button",
                    "data-testid": "toast-action",
                    onclick: {
                        let (toasts, id) = (toasts.clone(), id.clone());
                        move |_| {
                            let toast = toasts.get().toasts.iter().find(|toast| toast.id == id).cloned();
                            if let Some(action) = toast.and_then(|toast| toast.action.clone()) {
                                action.on_click.run();
                            }
                        }
                    },
                    {label.unwrap_or_else(|| "No button".to_owned())}
                }
                button {
                    r#type: "button",
                    "data-testid": "toast-close",
                    onclick: {
                        let (toasts, id) = (toasts.clone(), id.clone());
                        move |_| {
                            let toast = toasts.get().toasts.iter().find(|toast| toast.id == id).cloned();
                            if let Some(dismissed) = toast.and_then(|toast| toast.on_dismiss.clone()) {
                                dismissed.run();
                            }
                            toasts.store().set(|state| state.dismiss_toast(&id));
                        }
                    },
                    "Close"
                }
            }
        }
    }
}

/// Shown while the store says it is open, as the app does it.
#[component]
fn ShownWelcome() -> Element {
    let app = use_artifacts_app();
    let is_open = use_store(app.configs.store(), |configs| {
        configs.onboarding_checklist_open
    });
    rsx! {
        if is_open {
            WelcomeChecklistDialog {}
        }
    }
}

/// The hint over a made-up board, with a box in place of each screen a step opens.
#[component]
fn ShownWalkthrough() -> Element {
    let app = use_artifacts_app();
    let mut is_dragging = use_signal(|| false);
    let is_settings_open = use_store(app.configs.store(), |configs| configs.settings_open);
    let (swimlanes, tasks, has_dialog) = use_store(&app.board, |board| {
        let asks_for_task = board.new_task_request_nonce > board.new_task_dismiss_nonce;
        (
            board.swimlanes.clone(),
            board.tasks.clone(),
            board.board_manager_open || asks_for_task,
        )
    });
    rsx! {
        div { style: "display:flex;gap:20px",
            for lane in swimlanes.iter() {
                div { key: "{lane.id}", "data-swimlane-id": "{lane.id}", style: "width:140px;height:220px",
                    "{lane.name}"
                    for task in tasks.iter().filter(|task| task.swimlane_id == lane.id) {
                        div { key: "{task.id}", "data-task-id": "{task.id}", style: "height:40px", "{task.title}" }
                    }
                }
            }
        }
        button { r#type: "button", "data-testid": "swimlane-add-task", "Add task" }
        button {
            r#type: "button",
            "data-testid": "drag",
            onclick: move |_| is_dragging.toggle(),
            "Drag"
        }
        if is_dragging() {
            div { class: "drag-overlay", "A card" }
        }
        if is_settings_open {
            div {
                "data-testid": "settings-panel",
                style: "position:fixed;left:64px;top:40px;width:500px;height:500px",
            }
        }
        if has_dialog {
            div { "data-dismissable-layer": "true",
                div { style: "position:fixed;left:340px;top:100px;width:320px;height:300px" }
            }
        }
        WalkthroughLayer {}
    }
}
