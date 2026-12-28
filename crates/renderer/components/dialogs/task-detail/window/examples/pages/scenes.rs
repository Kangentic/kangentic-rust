//! A recorded scene in a real page. `window.stage` lets `../original/compare.ts` play its steps.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_core_link::Failure;
use kangentic_ui_common::page;
use kangentic_ui_stores_board::screen::{SESSIONS, Screens, show_store};
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::common::Example;
use crate::outside::PageOutside;
use crate::stage::{Drawn, RootProps, SceneOutside, Shown, Stage, Subject, root};

/// Gives a stand-in a box, so the look of what is around it can be compared. `../original/index.html` has the same.
const STAND_INS: &str =
    "other-part { display: block; min-width: 40px; min-height: 20px; flex: 1 1 0; }";

/// What a person does. `compare.ts` does it to both pages.
const BY_HAND: [&str; 8] = [
    "click", "type", "ended", "press", "enter", "key", "drag", "wait",
];

type Steps = Vec<Vec<Value>>;

#[derive(Deserialize)]
struct Recording {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    input: (Steps,),
}

/// A recording, and the component it is of.
#[derive(Clone, Copy)]
pub struct Recorded {
    pub text: &'static str,
    pub shown: Shown,
}

/// A page shows one recording as long as it is there.
impl PartialEq for Recorded {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Plays a step of the scene that is shown.
type Play = Rc<dyn Fn(&[Value])>;

#[component]
pub fn Scenes(of: Recorded) -> Element {
    let play = use_hook(|| Rc::new(RefCell::new(None::<Play>)));
    // Which scene is shown, and how often one began.
    let mut begun = use_signal(|| (in_address::<usize>("case").unwrap_or_default(), 0_u32));
    let scenes = use_hook(|| {
        let recording: Recording = serde_json::from_str(of.text).unwrap();
        let scenes = recording.cases.into_iter().map(|case| {
            let steps = case.input.0.into_iter();
            steps
                .map(|step| step.into_iter().map(without_missing).collect())
                .collect()
        });
        Rc::new(scenes.collect::<Vec<Steps>>())
    });
    let shown = Rc::clone(&play);
    let all = Rc::clone(&scenes);
    use_hook(move || {
        let screens = Screens::here();
        let inside = screens.clone();
        let begin = Closure::<dyn FnMut(u32)>::new(move |case: u32| {
            let _screens = inside.enter();
            let turn = begun.peek().1 + 1;
            begun.set((case as usize, turn));
        });
        let act = Closure::<dyn Fn(String)>::new(move |step: String| {
            let _screens = screens.enter();
            let step: Vec<Value> = serde_json::from_str(&step).unwrap();
            let play = shown.borrow().clone();
            play.unwrap()(&step);
        });
        let cases =
            Closure::<dyn Fn() -> String>::new(move || serde_json::to_string(&*all).unwrap());
        let stage = js_sys::Object::new();
        let has = |name: &str, function: &wasm_bindgen::JsValue| {
            js_sys::Reflect::set(&stage, &name.into(), function).unwrap();
        };
        has("begin", begin.as_ref());
        has("act", act.as_ref());
        has("cases", cases.as_ref());
        js_sys::Reflect::set(&page::window().unwrap(), &"stage".into(), &stage).unwrap();
        // The page has them as long as it is there.
        begin.forget();
        act.forget();
        cases.forget();
    });
    let theme = in_address::<String>("theme").unwrap_or_else(|| "night".to_owned());
    use_hook(|| {
        let root = page::document().unwrap().document_element().unwrap();
        root.set_class_name(&format!("theme-{theme}"));
    });
    let (case, turn) = begun();
    let first = first_steps(&scenes, case, turn);
    // In a list, so another key draws a new one.
    let drawing = std::iter::once(rsx! {
        Drawing { key: "{turn}", of, first, play: Playing(play) }
    });
    rsx! {
        style { {STAND_INS} }
        main {
            "data-look": "0",
            class: "relative flex flex-col overflow-hidden bg-surface-raised",
            width: "900px",
            height: "640px",
            {drawing}
        }
    }
}

/// A recording says so where the original gave a member with no value.
fn without_missing(value: Value) -> Value {
    let missing = json!({ "$js": "undefined" });
    match value {
        // An answer of its own.
        value if value == missing => Value::Null,
        Value::Array(items) => items.into_iter().map(without_missing).collect(),
        Value::Object(members) => {
            let members = members.into_iter().filter(|(_, member)| *member != missing);
            Value::Object(
                members
                    .map(|(name, member)| (name, without_missing(member)))
                    .collect(),
            )
        }
        other => other,
    }
}

/// What the address asks to see. A scene that `compare.ts` begins starts empty.
fn first_steps(scenes: &[Steps], case: usize, turn: u32) -> Steps {
    let Some(steps) = scenes.get(case).filter(|_| turn == 0) else {
        return Vec::new();
    };
    let first = steps
        .iter()
        .position(|step| step[0] == "show")
        .unwrap_or_default();
    let last = in_address("step").unwrap_or(first);
    let steps = steps.iter().take(last + 1);
    let steps = steps.filter(|step| !BY_HAND.contains(&step[0].as_str().unwrap_or_default()));
    steps.cloned().collect()
}

fn in_address<T: std::str::FromStr>(name: &str) -> Option<T> {
    let search = page::window()?.location().search().ok()?;
    let mut parts = search.trim_start_matches('?').split('&');
    let value = parts.find_map(|part| part.strip_prefix(name)?.strip_prefix('='))?;
    value.parse().ok()
}

#[derive(Clone)]
struct Playing(Rc<RefCell<Option<Play>>>);

impl PartialEq for Playing {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Lets the clock of a scene run with the page's, until it is dropped.
struct Clock(
    i32,
    #[expect(dead_code, reason = "the page calls it")] Closure<dyn FnMut()>,
);

impl Clock {
    fn new(stage: &Stage) -> Self {
        let scene = Rc::clone(&stage.scene);
        let mut before = js_sys::Date::now();
        let tick = Closure::<dyn FnMut()>::new(move || {
            let now = js_sys::Date::now();
            let end = scene.now.get() + now - before;
            before = now;
            while let Some(timer) = scene.next_due(end) {
                scene.now.set(timer.at);
                (timer.run)();
                scene.work();
            }
            scene.now.set(end);
            scene.work();
        });
        let window = page::window().unwrap();
        let function = tick.as_ref().unchecked_ref();
        let interval = window.set_interval_with_callback_and_timeout_and_arguments_0(function, 4);
        Self(interval.unwrap(), tick)
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        page::window().unwrap().clear_interval_with_handle(self.0);
    }
}

#[component]
fn Drawing(of: Recorded, first: Steps, play: Playing) -> Element {
    let given = use_hook(|| {
        let stage = Stage::new();
        stage.listen();
        let scene = SceneOutside(stage.fake.toasts.clone(), Rc::clone(&stage.scene));
        let page = Example::default();
        RootProps {
            outside: Rc::new(PageOutside { scene, page }),
            subject: Subject::Component(of.shown),
            drawn: Drawn::default(),
            signals: Rc::new(Cell::new(None)),
            stage,
        }
    });
    use_hook(|| {
        Rc::new((
            Clock::new(&given.stage),
            show_store(given.stage.fake.app.replica.store(), &SESSIONS),
        ))
    });
    // What this scene was asked and what its stand-ins said since the last time.
    let scene = Rc::clone(&given.stage.scene);
    use_hook(move || {
        let heard =
            Closure::<dyn Fn() -> String>::new(move || Value::from(scene.take_lines()).to_string());
        let stage = js_sys::Reflect::get(&page::window().unwrap(), &"stage".into()).unwrap();
        js_sys::Reflect::set(&stage, &"heard".into(), heard.as_ref()).unwrap();
        // The next scene puts its own in place of it.
        heard.forget();
    });
    let (stage, signals) = (given.stage.clone(), Rc::clone(&given.signals));
    use_hook(|| {
        let plays: Play = Rc::new(move |played| act(&stage, &signals, of.shown.step, played));
        play.0.replace(Some(plays));
    });
    use_effect(move || {
        let (plays, first) = (play.0.borrow().clone().unwrap(), first.clone());
        spawn(async move {
            for step in &first {
                plays(step);
                // What it changed is drawn, and has asked, before the next one.
                a_moment().await;
            }
        });
    });
    root(given)
}

async fn a_moment() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let window = page::window().unwrap();
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 30)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// Plays a step that is not done by hand, as `play.rs` of the tests does.
fn act(
    stage: &Stage,
    signals: &Cell<Option<crate::stage::Signals>>,
    own: fn(&Stage, &str, &[Value]),
    step: &[Value],
) {
    let (name, values) = (step[0].as_str().unwrap(), &step[1..]);
    let mut props = signals.get().unwrap().props;
    match name {
        "show" => props.set(Some(values[0].clone())),
        "gone" => props.set(None),
        "answer" => {
            let answer = values.get(1).cloned().unwrap_or_default();
            stage.scene.settle_call(&values[0], Ok(answer));
        }
        "fail" => {
            let error = Failure::new("Error", values[1].as_str().unwrap());
            stage.scene.settle_call(&values[0], Err(error));
        }
        other => own(stage, other, values),
    }
    stage.scene.work();
}
