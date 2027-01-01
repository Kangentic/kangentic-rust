//! What the inspection server reads in a page, against what the originals answered.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_devtools::lag::journal::RendererLagRecords as JournalRecords;
use kangentic_devtools_screens::app::DevtoolsApp;
use kangentic_devtools_screens::renderer::install::{InspectedTerminals, note_toasts};
use kangentic_devtools_screens::renderer::lag_recorder::{
    Held, LagPage, LagRecorder, LongAnimationFrameTiming,
};
use kangentic_devtools_screens::renderer::state_mirror::{
    ActiveElement, PageScroll, PreviewStores,
};
use kangentic_devtools_screens::renderer::store_state::{
    ReadState, StateValue, get_by_path, parse_state_path, read_store_state_from,
    sanitize_for_serialization,
};
use kangentic_port_fixtures::{Case, load};
use kangentic_ui_stores::toasts::{NewToast, Toast};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::{
    RendererTraceEvent, TerminalGridReport, TerminalGridRows, TerminalRect,
};
use kangentic_ui_utils_text::terminal::scroll_latency_probe::{
    ArmedWindow, RendererRoundTripReading,
};
use kangentic_ui_utils_text::terminal::terminal_webgl::TerminalRendererStatus;
use serde::Deserialize;
use serde_json::{Value, json};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

/// A recorded value with its `Map`s and `Set`s.
fn state_value(recorded: &Value) -> StateValue {
    match recorded {
        Value::Array(items) => StateValue::List(items.iter().map(state_value).collect()),
        Value::Object(members) => match members.get("$js").and_then(Value::as_str) {
            Some("Set") => StateValue::Set(
                members["value"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(state_value)
                    .collect(),
            ),
            Some("Map") => {
                let member =
                    |pair: &Value| (pair[0].as_str().unwrap().to_owned(), state_value(&pair[1]));
                StateValue::Map(
                    members["value"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(member)
                        .collect(),
                )
            }
            Some(other) => unreachable!("a recorded {other}"),
            None => {
                let member = |(name, value): (&String, &Value)| (name.clone(), state_value(value));
                StateValue::Object(members.iter().map(member).collect())
            }
        },
        plain => StateValue::Plain(plain.clone()),
    }
}

#[test]
fn a_path_has_the_parts_of_the_original() {
    for case in cases("state-path-parts") {
        case.assert_returns(&parse_state_path(&case.argument::<String>(0)));
    }
}

#[test]
fn a_path_finds_what_the_original_finds() {
    for case in cases("state-by-path") {
        let value = state_value(case.raw_argument(0).unwrap());
        let found = get_by_path(&value, &case.argument::<String>(1));
        case.assert_returns(
            &found.map(|found| json!({ "value": sanitize_for_serialization(&found) })),
        );
    }
}

#[test]
fn a_deep_or_long_state_is_cut_as_in_the_original() {
    for case in cases("state-as-json") {
        let value = state_value(case.raw_argument(0).unwrap());
        case.assert_returns(&sanitize_for_serialization(&value));
    }
}

#[test]
fn a_store_answers_as_in_the_original() {
    let board = cases("state-by-path")[0].raw_argument(0).unwrap().clone();
    let registry: [(&str, ReadState<'_>); 3] = [
        (
            "session",
            Box::new(|| Ok(StateValue::from(json!({ "ids": ["one"] })))),
        ),
        ("board", Box::new(|| Ok(state_value(&board)))),
        ("bad", Box::new(|| Err("boom".to_owned()))),
    ];
    for case in cases("state-of-a-store") {
        let path = case.argument::<Option<String>>(1);
        let result = read_store_state_from(&registry, &case.argument::<String>(0), path.as_deref());
        case.assert_returns(&result);
    }
}

#[test]
fn every_store_of_the_original_can_be_read() {
    let stores = PreviewStores::default();
    for case in cases("store-names") {
        case.assert_returns(&stores.read("none", None).available);
    }
}

/// How a field is kept decides what a path finds in it, and where a long one is cut.
#[test]
fn a_new_store_has_the_fields_of_the_original() {
    let stores = PreviewStores::default();
    for case in cases("store-fields") {
        let name = case.argument::<String>(0);
        let Some(Ok(StateValue::Object(fields))) = stores.state(&name) else {
            panic!("{name} is no store");
        };
        let field = |(name, value): (String, StateValue)| {
            let kind = match value {
                StateValue::Plain(_) => "plain",
                StateValue::List(_) => "list",
                StateValue::Set(_) => "set",
                StateValue::Object(_) => "object",
                StateValue::Map(_) => "map",
            };
            (
                name,
                json!({ "kind": kind, "value": sanitize_for_serialization(&value) }),
            )
        };
        let mut fields: IndexMap<_, _> = fields.into_iter().map(field).collect();
        // Their order is that of the state in `kangentic-ui-stores`, which is not the original's everywhere.
        fields.sort_unstable_keys();
        case.assert_returns(&fields);
    }
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Step {
    Start,
    Stop,
    Hide,
    Show,
    Report,
    Take,
    Supported,
    Tick {
        late: f64,
        times: Option<u32>,
    },
    Frames {
        entries: Vec<LongAnimationFrameTiming>,
    },
}

type Tick = Rc<RefCell<Box<dyn FnMut()>>>;
type Tell = Rc<RefCell<Box<dyn FnMut(Vec<LongAnimationFrameTiming>)>>>;

#[derive(Default)]
struct FakePage {
    elapsed: Cell<f64>,
    now: Cell<f64>,
    is_hidden: Cell<bool>,
    is_supported: Cell<bool>,
    tick: Rc<RefCell<Option<Tick>>>,
    tell: Rc<RefCell<Option<Tell>>>,
    said: Rc<RefCell<Vec<Value>>>,
    /// A page that gives out no timer.
    has_no_timers: Cell<bool>,
}

/// Runs its function when it is dropped.
struct Ends<Run: FnMut()>(Run);

impl<Run: FnMut()> Drop for Ends<Run> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl LagPage for FakePage {
    fn elapsed(&self) -> f64 {
        self.elapsed.get()
    }

    fn time_origin(&self) -> f64 {
        1_767_322_800_000.5
    }

    fn now(&self) -> f64 {
        self.now.get()
    }

    fn is_hidden(&self) -> bool {
        self.is_hidden.get()
    }

    fn every(&self, milliseconds: i32, call: Box<dyn FnMut()>) -> Option<Held> {
        if self.has_no_timers.get() {
            return None;
        }
        self.said
            .borrow_mut()
            .push(json!({ "every": milliseconds }));
        self.tick.replace(Some(Rc::new(RefCell::new(call))));
        let (tick, said) = (Rc::clone(&self.tick), Rc::clone(&self.said));
        Some(Box::new(Ends(move || {
            tick.take();
            said.borrow_mut().push("clear".into());
        })))
    }

    fn observe_long_frames(
        &self,
        buffered: bool,
        seen: Box<dyn FnMut(Vec<LongAnimationFrameTiming>)>,
    ) -> Option<Held> {
        if !self.is_supported.get() {
            return None;
        }
        let options = json!({ "type": "long-animation-frame", "buffered": buffered });
        self.said.borrow_mut().push(json!({ "observe": options }));
        self.tell.replace(Some(Rc::new(RefCell::new(seen))));
        let (tell, said) = (Rc::clone(&self.tell), Rc::clone(&self.said));
        Some(Box::new(Ends(move || {
            tell.take();
            said.borrow_mut().push("disconnect".into());
        })))
    }
}

fn play(steps: Vec<Step>) -> Vec<Value> {
    let page = Rc::new(FakePage::default());
    page.elapsed.set(1000.25);
    page.now.set(1_767_323_045_678.0);
    let recorder = LagRecorder::new(page.clone());
    let say = |value: Value| page.said.borrow_mut().push(value);
    for step in steps {
        match step {
            Step::Start => recorder.start(),
            Step::Stop => recorder.stop(),
            Step::Hide => page.is_hidden.set(true),
            Step::Show => page.is_hidden.set(false),
            Step::Supported => page.is_supported.set(true),
            Step::Report => say(serde_json::to_value(recorder.report()).unwrap()),
            Step::Take => {
                let records = serde_json::to_value(recorder.take_records()).unwrap();
                // The journal of the app's own program reads the same thing.
                let read: JournalRecords = serde_json::from_value(records.clone()).unwrap();
                assert_eq!(serde_json::to_value(read).unwrap(), records);
                say(records);
            }
            Step::Frames { entries } => {
                let tell = page.tell.borrow().clone();
                if let Some(tell) = tell {
                    (tell.borrow_mut())(entries);
                }
            }
            Step::Tick { late, times } => {
                for index in 0..times.unwrap_or(1) {
                    let passed = 100.0 + late + f64::from(index);
                    page.elapsed.set(page.elapsed.get() + passed);
                    page.now.set(page.now.get() + passed);
                    let tick = page.tick.borrow().clone();
                    if let Some(tick) = tick {
                        (tick.borrow_mut())();
                    }
                }
            }
        }
    }
    page.said.take()
}

#[test]
fn the_lag_recorder_reports_as_the_original() {
    for case in cases("lag-recorder") {
        case.assert_returns(&play(case.argument(0)));
    }
}

#[test]
fn the_active_element_gets_the_selector_of_the_original() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Focused {
        tag: String,
        id: String,
        test_id: Option<String>,
        #[serde(default)]
        is_body: bool,
    }
    for case in cases("active-element") {
        let focused = case.argument::<Focused>(0);
        let element = ActiveElement::describe(
            focused.tag.clone(),
            &focused.id,
            focused.test_id.as_deref(),
            focused.is_body,
        );
        case.assert_returns(&element.selector);
        assert_eq!(element.tag, Some(focused.tag));
    }
}

struct NoTerminals;

impl InspectedTerminals for NoTerminals {
    fn grids(&self) -> Vec<TerminalGridReport> {
        Vec::new()
    }

    fn grid_rows(&self, _: &str) -> Vec<TerminalGridRows> {
        Vec::new()
    }

    fn trace(&self) -> Vec<RendererTraceEvent> {
        Vec::new()
    }

    fn rect(&self, _: &str) -> Option<TerminalRect> {
        None
    }

    fn focus(&self, _: &str) -> bool {
        false
    }

    fn renderers(&self) -> IndexMap<String, TerminalRendererStatus> {
        IndexMap::new()
    }

    fn arm_latency_probe(&self, _: f64) -> ArmedWindow {
        ArmedWindow::default()
    }

    fn read_latency_probe(&self, _: f64) -> RendererRoundTripReading {
        unreachable!("nobody asks")
    }
}

fn new_page() -> DevtoolsApp {
    let page = Rc::new(FakePage::default());
    DevtoolsApp::new(PreviewStores::default(), Rc::new(NoTerminals), page)
}

#[test]
fn the_first_snapshot_of_a_page_is_the_original_s() {
    for case in cases("first-snapshot") {
        let scroll = PageScroll {
            active_scroll_y: case.argument(0),
            page_height: case.argument(1),
        };
        let focus = ActiveElement {
            selector: None,
            tag: case.argument(2),
        };
        let ts = "2026-01-02T03:04:05.678Z".to_owned();
        let snapshot = new_page().mirror.build_preview_snapshot(ts, scroll, focus);
        let mut snapshot = serde_json::to_value(snapshot.unwrap()).unwrap();
        let members = snapshot.as_object_mut().unwrap();
        // The recording has the order of all of it, and only the kind of these three.
        let order: Vec<String> = members.keys().cloned().collect();
        let whole = ["project", "config", "toast"].map(|name| {
            let is_object = members.shift_remove(name).unwrap().is_object();
            if is_object {
                "object"
            } else {
                "something else"
            }
        });
        members.insert("order".to_owned(), json!(order));
        members.insert("whole".to_owned(), json!(whole));
        case.assert_returns(&snapshot);
    }
}

/// A toast is gone from its store after some seconds, and the snapshot still has it.
#[test]
fn the_snapshot_keeps_the_toasts_the_original_keeps() {
    #[derive(Deserialize)]
    struct Step {
        add: Option<String>,
        dismiss: Option<String>,
        #[serde(default)]
        end: bool,
    }
    for case in cases("recent-toasts") {
        let app = new_page();
        let store = &app.mirror.stores.toast;
        let add = |id: String| {
            let toast = NewToast::timed(
                ToastVariant::Info,
                "Title".to_owned(),
                format!("Message {id}"),
            );
            let toast = Toast::resolve(toast, id, 4000.into(), 0.into());
            store.set(|state| state.add(toast, 5.into()));
        };
        // One that is there already is not new.
        add("before".to_owned());
        let mut noted = Some(note_toasts(&app.mirror, || 1_767_323_045_678.0));
        for step in case.argument::<Vec<Step>>(0) {
            step.add.into_iter().for_each(add);
            if let Some(id) = step.dismiss {
                store.set(|state| state.dismiss_toast(&id));
            }
            if step.end {
                noted.take();
            }
        }
        let (scroll, focus) = (PageScroll::default(), ActiveElement::default());
        let snapshot = app
            .mirror
            .build_preview_snapshot(String::new(), scroll, focus);
        case.assert_returns(&serde_json::to_value(snapshot.unwrap()).unwrap()["recentToasts"]);
    }
}

/// A second observer would put every long frame into the report twice.
#[test]
fn a_recorder_that_got_no_timer_watches_the_long_frames_once() {
    let page = Rc::new(FakePage::default());
    page.is_supported.set(true);
    page.has_no_timers.set(true);
    let recorder = LagRecorder::new(page.clone());
    recorder.start();
    recorder.start();
    assert_eq!(page.said.borrow().len(), 1, "{:?}", page.said.borrow());
}

#[test]
fn an_app_of_the_tools_is_the_same_only_as_itself() {
    let app = new_page();
    assert!(app == app.clone());
    assert!(app != new_page());
}
