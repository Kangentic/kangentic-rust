//! What `scripts/port-walk.ts` plays on, made of the port's components: the stage of `../original/main.tsx`.

use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use js_sys::{Object, Promise, Reflect};
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::page;
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_stores_board::screen::Screens;
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;

use crate::outside::{self, Example};
use draws::{Drawing, Drawn, Told, WithSetKeys, fill};
use shared::FakeApp;

#[expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "the drawings of the tests, where data that does not read stops the page"
)]
#[path = "../../tests/shared/draws.rs"]
mod draws;
#[expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "the app of the tests, where data that does not read stops the page"
)]
#[path = "../../tests/shared/mod.rs"]
mod shared;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Given {
    /// Comes this many milliseconds after it was asked for.
    after: Option<i32>,
    #[serde(flatten)]
    says: Says,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum Says {
    Ok { ok: Value },
    Error { error: String },
}

type Answers = HashMap<String, Given>;

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Walk {
    #[serde(flatten)]
    drawing: Drawing,
    width: Option<f64>,
    #[serde(default)]
    answers: Answers,
}

#[derive(Clone)]
struct Shown {
    walk: Walk,
    app: FakeApp,
    turn: usize,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn
    }
}

static SHOWN: GlobalSignal<Option<Shown>> = Signal::global(|| None);
static TURN: GlobalSignal<usize> = Signal::global(|| 0);

/// By the page's own timer, which the walk runs.
async fn after(milliseconds: i32) {
    let waited = Promise::new(&mut |resolve, _| {
        if let Some(window) = page::window() {
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, milliseconds);
        }
    });
    let _ = JsFuture::from(waited).await;
}

fn answer(app: &FakeApp, answers: Answers) {
    for (name, given) in answers {
        app.window.waits.borrow_mut().remove(&name);
        if let Some(milliseconds) = given.after {
            let wait: shared::Wait = Rc::new(move || Box::pin(after(milliseconds)));
            app.window.waits.borrow_mut().insert(name.clone(), wait);
        }
        match given.says {
            Says::Ok { ok } => app.window.answer(name, ok),
            Says::Error { error } => app.window.fail(name, &error),
        }
    }
}

fn show(walk: Option<Walk>) {
    let Some(walk) = walk else {
        SHOWN.write().take();
        return;
    };
    shared::drawn::guest_stage("startOver", None);
    let screens = Screens::here();
    let app = FakeApp::new(Box::new(move |work| screens.spawn(work)));
    app.window.zone.replace(TimeZone::system());
    answer(&app, walk.answers.clone());
    fill(&app, &walk.drawing.state);
    let turn = *TURN.peek() + 1;
    *TURN.write() = turn;
    *SHOWN.write() = Some(Shown { walk, app, turn });
}

/// The app of the walk that shows.
fn shown_app() -> Option<FakeApp> {
    SHOWN.peek().as_ref().map(|shown| shown.app.clone())
}

fn heard() -> String {
    let Some(app) = shown_app() else {
        return json!({ "asked": [], "toasts": [], "settings": [false, null], "opened": [[], [], null, null] }).to_string();
    };
    let configs = app.app.configs.get();
    let sessions = app.app.sessions.get();
    let request = sessions.artifacts_view_request.as_ref();
    let opened = json!([
        sessions.artifacts_open_tasks.iter().collect::<Vec<_>>(),
        sessions.artifacts_selected.iter().collect::<Vec<_>>(),
        sessions.detail_task_id,
        request.map(|request| &request.task_id),
    ]);
    let board = app.app.board.get();
    let first_steps = json!([
        configs.walkthrough_step,
        configs.onboarding_checklist_open,
        *configs.onboarding_steps_completed,
        configs.config.onboarded_project_ids,
        configs.project_settings_path,
        configs.project_settings_initial_tab,
        board.board_manager_open,
        board.board_manager_initial_id,
        board.new_task_request_nonce,
        board.new_task_dismiss_nonce,
    ]);
    let guest = shared::drawn::guest_stage("heard", None)
        .and_then(|heard| serde_json::from_str(&heard).ok());
    // The terminal is another crate's, and so is what is asked of a session. The original's stage leaves it out too.
    let mut asked = app.asked();
    asked.retain(|question| {
        let name = question.get(0).and_then(Value::as_str);
        !name.is_some_and(|name| name.starts_with("sessions."))
    });
    json!({
        "asked": asked,
        "guest": guest.unwrap_or_else(|| json!([])),
        "toasts": app.shown_toasts(),
        "settings": [configs.settings_open, configs.last_settings_tab],
        "opened": opened,
        "firstSteps": first_steps,
    })
    .to_string()
}

/// Puts the stage where the walk finds it: `window.stage`.
fn offer() {
    let object = Object::new();
    let screens = Screens::here();
    let offer = |name: &str, does: Box<dyn Fn(&str)>| {
        let screens = screens.clone();
        let does = move |text: String| {
            let _screens = screens.enter();
            does(&text);
        };
        let does = Closure::<dyn FnMut(String)>::new(does).into_js_value();
        // Fails only for an object that takes no more properties.
        let _ = Reflect::set(&object, &name.into(), &does);
    };
    offer(
        "show",
        Box::new(|text| match serde_json::from_str(text) {
            Ok(walk) => show(walk),
            Err(error) => tracing::error!(%error, "a walk could not be read"),
        }),
    );
    offer(
        "set",
        Box::new(|text| {
            if let (Some(app), Ok(state)) = (shown_app(), serde_json::from_str(text)) {
                fill(&app, &state);
            }
        }),
    );
    offer(
        "answers",
        Box::new(|text| {
            if let (Some(app), Ok(answers)) = (shown_app(), serde_json::from_str(text)) {
                answer(&app, answers);
            }
        }),
    );
    let hear = move || {
        let _screens = screens.enter();
        heard()
    };
    let hear: JsValue = Closure::<dyn FnMut() -> String>::new(hear).into_js_value();
    let _ = Reflect::set(&object, &"heard".into(), &hear);
    if let Some(window) = page::window() {
        let _ = Reflect::set(&window, &"stage".into(), &object);
    }
}

#[component]
pub fn Walks() -> Element {
    use_hook(offer);
    let shown = SHOWN();
    rsx! {
        main { "data-walk": "true",
            for shown in shown {
                div {
                    key: "{shown.turn}",
                    width: "{shown.walk.width.unwrap_or(400.0)}px",
                    margin: "24px",
                    OneWalk { shown: shown.clone() }
                }
            }
        }
    }
}

#[component]
fn OneWalk(shown: Shown) -> Element {
    let Shown { walk, app, .. } = shown;
    use_outside_provider(|| {
        let example = Example::default();
        app.window.overlays.replace(example.gate.clone());
        Rc::new(WithSetKeys {
            example,
            config: app.app.configs.store().clone(),
        })
    });
    use_core_provider(|| app.app.core.clone());
    app.provide();
    let window = app.window.clone();
    let told = use_callback(move |(name, value): (&'static str, Value)| {
        window
            .asked
            .borrow_mut()
            .push(("told", json!([name, value])));
    });
    use_context_provider(|| Told(told));
    let Drawing { draw, props, .. } = walk.drawing;
    rsx! {
        Drawn { draw, props }
    }
}
