//! Plays the recorded steps of a hook or of a component. `fixtures/record/scene.ts` and `draw.tsx` say what each
//! one does.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use dioxus::prelude::*;
use kangentic_core_link::Failure;
use kangentic_port_fixtures::load;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores_board::screen::{SESSIONS, show_store};
use serde_json::{Value, json};
use tracing::{Level, Metadata, Subscriber, span};

use super::drawn::{self, Page};
use super::stage::{
    Drawn, Played, RootProps, SceneOutside, Shown, Signals, Stage, Subject, change_host, root,
};

/// Writes down that something was logged, without its words: `["warning"]` or `["error"]`.
struct Log(Arc<Mutex<Vec<Value>>>);

impl Subscriber for Log {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= Level::WARN && metadata.target().starts_with("kangentic")
    }

    fn event(&self, event: &tracing::Event<'_>) {
        let is_error = *event.metadata().level() == Level::ERROR;
        let line = json!([if is_error { "error" } else { "warning" }]);
        self.0.lock().unwrap().push(line);
    }

    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

struct Stand {
    dom: VirtualDom,
    stage: Stage,
    drawn: Drawn,
    signals: Signals,
    subject: Subject,
    _shown: Subscription,
}

impl Stand {
    fn new(subject: Subject) -> Self {
        let stage = Stage::new();
        let (drawn, signals) = (Drawn::default(), Rc::new(Cell::new(None)));
        let mut dom = VirtualDom::new_with_props(
            root,
            RootProps {
                stage: stage.clone(),
                outside: Rc::new(SceneOutside(
                    stage.fake.toasts.clone(),
                    Rc::clone(&stage.scene),
                )),
                subject,
                drawn: drawn.clone(),
                signals: signals.clone(),
            },
        );
        let shown = dom.in_scope(ScopeId::ROOT, || {
            show_store(stage.fake.app.replica.store(), &SESSIONS)
        });
        dom.rebuild_in_place();
        let signals = signals.get().unwrap();
        Self {
            dom,
            stage,
            drawn,
            signals,
            subject,
            _shown: shown,
        }
    }

    /// Lets everything go on that can.
    fn settle(&mut self) {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        for _ in 0..8 {
            self.stage.scene.work();
            while std::pin::pin!(self.dom.wait_for_work())
                .poll(&mut context)
                .is_ready()
            {
                self.dom.render_immediate(&mut dioxus::core::NoOpMutations);
            }
        }
    }

    fn wait(&mut self, milliseconds: f64) {
        let scene = Rc::clone(&self.stage.scene);
        let end = scene.now.get() + milliseconds;
        while let Some(timer) = scene.next_due(end) {
            scene.now.set(timer.at);
            // Outside of every component, as the browser's.
            (timer.run)();
            self.settle();
        }
        scene.now.set(end);
    }

    fn step(&mut self, step: &[Value]) {
        let scene = Rc::clone(&self.stage.scene);
        let (name, values) = (step[0].as_str().unwrap(), &step[1..]);
        let Signals {
            mut props,
            mut host,
        } = self.signals;
        match name {
            "wait" => self.wait(values[0].as_f64().unwrap()),
            "answer" => {
                scene.settle_call(&values[0], Ok(values.get(1).cloned().unwrap_or_default()))
            }
            "fail" => scene.settle_call(
                &values[0],
                // A rejection with no words has none here either.
                Err(Failure::new(
                    "Error",
                    values[1].as_str().unwrap_or_default(),
                )),
            ),
            "draw" | "show" => self
                .dom
                .in_scope(ScopeId::ROOT, || props.set(Some(values[0].clone()))),
            "gone" => self.dom.in_scope(ScopeId::ROOT, || props.set(None)),
            "host" => self.dom.in_scope(ScopeId::ROOT, || {
                change_host(&scene, &mut host.write(), &values[0])
            }),
            "read" => {
                let (view, _) = self.drawn.borrow().clone().unwrap();
                let view = self.dom.in_scope(ScopeId::ROOT, || view());
                scene.note(json!([view]));
            }
            "do" => {
                let (_, act) = self.drawn.borrow().clone().unwrap();
                self.dom.in_scope(ScopeId::ROOT, || {
                    act(values[0].as_str().unwrap(), &values[1..])
                });
            }
            "click" => drawn::click(&self.dom, values[0].as_str().unwrap(), values.get(1)),
            "type" => {
                let (name, text) = (values[0].as_str().unwrap(), values[1].as_str().unwrap());
                drawn::type_text(&self.dom, name, text);
            }
            "press" => drawn::press(&self.dom, values[0].as_str().unwrap()),
            "enter" => {
                let at = values.get(1).and_then(Value::as_u64).unwrap_or_default();
                drawn::enter(&self.dom, values[0].as_str().unwrap(), at);
            }
            "key" => {
                let (name, key) = (values[0].as_str().unwrap(), values[1].as_str().unwrap());
                let did = drawn::press_key(&self.dom, name, key);
                // The originals say so to the event before they do anything else.
                let then = scene.take_lines();
                for line in did.into_iter().map(|did| json!([did])).chain(then) {
                    scene.note(line);
                }
            }
            "drag" => drawn::drag(
                &self.dom,
                values[0].as_str().unwrap(),
                values[1].as_str().unwrap(),
            ),
            "ended" => drawn::end_animation(&self.dom, values[0].as_str().unwrap()),
            other => match self.subject {
                Subject::Hook(played) => (played.step)(&self.stage, other, values),
                Subject::Component(shown) => self
                    .dom
                    .in_scope(ScopeId::ROOT, || (shown.step)(&self.stage, other, values)),
            },
        }
        self.settle();
    }
}

/// Plays every scene of a recording, and compares what was written down in each step.
pub fn check(fixture: &str, played: Played) {
    for (index, case) in load(env!("CARGO_MANIFEST_DIR"), fixture).iter().enumerate() {
        let steps: Vec<Vec<Value>> = case.argument(0);
        println!("{fixture} case {index}");
        let mut stand = Stand::new(Subject::Hook(played));
        let log = Log(Arc::clone(&stand.stage.scene.lines));
        kangentic_port_fixtures::keep_every_line();
        let answers: Vec<Value> = tracing::subscriber::with_default(log, || {
            let mut is_gone = false;
            let answers = steps.iter().map(|step| {
                stand.step(step);
                let mut lines = stand.stage.scene.take_lines();
                // The recorder hears no `console.error` from there on.
                is_gone |= step[0] == "gone";
                lines.retain(|line| !is_gone || *line != json!(["error"]));
                lines.into()
            });
            answers.collect()
        });
        case.assert_returns(&answers);
    }
}

#[derive(serde::Deserialize)]
struct Recording {
    cases: Vec<Recorded>,
}

#[derive(serde::Deserialize)]
struct Recorded {
    /// The lines of each step. The first word of a line says what it is.
    output: Vec<Vec<Vec<Value>>>,
}

/// A call without the arguments at its end that have no value.
fn without_missing(mut line: Vec<Value>) -> Vec<Value> {
    let missing = json!({ "$js": "undefined" });
    while line
        .last()
        .is_some_and(|value| value.is_null() || *value == missing)
    {
        line.pop();
    }
    line
}

/// Plays every scene of a component, and compares what it asked and what it shows after each step.
pub fn check_drawn(fixture: &str, shown: Shown) {
    let file = format!("{}/fixtures/{fixture}.json", env!("CARGO_MANIFEST_DIR"));
    let recording: Recording =
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let cases = load(env!("CARGO_MANIFEST_DIR"), fixture);
    let mut differences = Vec::new();
    for (index, (case, recorded)) in cases.iter().zip(recording.cases).enumerate() {
        let steps: Vec<Vec<Value>> = case.argument(0);
        let mut stand = Stand::new(Subject::Component(shown));
        let scene = Rc::clone(&stand.stage.scene);
        stand.stage.listen();
        let log = Log(Arc::clone(&scene.lines));
        let mut original = Vec::new();
        kangentic_port_fixtures::keep_every_line();
        tracing::subscriber::with_default(log, || {
            for (number, (step, answer)) in steps.iter().zip(recorded.output).enumerate() {
                let name = step
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ");
                let at = format!("{fixture} case {index}, step {number} ({name})");
                stand.step(step);
                let mut called = Vec::new();
                for line in answer {
                    match line[0].as_str() {
                        Some("html") => drawn::changed(&mut original, &line),
                        // React says so itself, beside what the app does with an error.
                        Some("error") => {}
                        Some("call") => called.push(without_missing(line).into()),
                        _ => called.push(Value::Array(line)),
                    }
                }
                let asked = scene.take_lines();
                if asked != called {
                    differences.push(format!(
                        "{at}: the original did {called:?}, the port did {asked:?}"
                    ));
                    break;
                }
                if let Some(difference) = drawn::difference(&Page::of(&stand.dom).lines, &original)
                {
                    differences.push(format!("{at}: {difference}"));
                    break;
                }
            }
        });
    }
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
