//! The two screens against what the originals drew, and against what their buttons did in the app.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use dioxus::core::{ElementId, Mutation, Mutations, NoOpMutations};
use dioxus::prelude::*;
use dioxus_html::{
    PlatformEventData, SerializedHtmlEventConverter, SerializedMouseData, set_event_converter,
};
use futures_util::FutureExt as _;
use kangentic_devtools_screens::actions::use_dev_actions_provider;
use kangentic_devtools_screens::renderer::dev_tools_sections::DevToolsSections;
use kangentic_devtools_screens::renderer::test_harness::TestHarness;
use kangentic_devtools_screens::renderer::test_harness::seeding::{Seed, SeedPage, Seeding};
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{AppConfig, AppConfigDeveloper};
use kangentic_ui_settings_panel::settings::setting_scope::{SettingUpdate, SettingsPanelProvider};
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Layer, SubscriberExt as _};

use super::fake_app::{FakeApp, Scenario, Talk, next_random};
use super::outputs;
use super::pieces::pieces;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

thread_local! {
    /// The app of the test on this thread, for what the page writes to its console.
    static TALK: RefCell<Rc<Talk>> = RefCell::default();
}

/// The console of a page. A line stands among what the app was made to do, at its place.
struct Console;

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl<S: tracing::Subscriber> Layer<S> for Console {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if !event
            .metadata()
            .target()
            .starts_with("kangentic_devtools_screens")
        {
            return;
        }
        let kind = match *event.metadata().level() {
            tracing::Level::INFO => "log",
            tracing::Level::WARN => "warn",
            _ => "error",
        };
        let mut message = Message(String::new());
        event.record(&mut message);
        TALK.with_borrow(|talk| talk.say(kind, [message.0.into()]));
    }
}

/// Does something with a console that writes into what the app was made to do.
fn with_console(talk: &Rc<Talk>, work: impl FnOnce()) {
    TALK.set(Rc::clone(talk));
    kangentic_port_fixtures::keep_every_line();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(Console), work);
}

struct FakePage {
    dice: Cell<u64>,
    drew: RefCell<Vec<String>>,
    can_draw: bool,
    /// Each change of a button, on and off.
    works: RefCell<Vec<Value>>,
}

impl SeedPage for FakePage {
    fn random(&self) -> f64 {
        next_random(&self.dice)
    }

    // What the page draws with these two is in `page.rs`, and the walks look at it.
    fn draw_card(&self, hue: &dyn Fn() -> u32, caption: &str) -> Option<String> {
        if !self.can_draw {
            return None;
        }
        self.drew.borrow_mut().extend([
            format!("hsl({}, 55%, 45%) | 0 | 0 | 240 | 140", hue()),
            format!("rgba(255, 255, 255, 0.94) | bold 20px sans-serif | {caption} | 16 | 78"),
        ]);
        Some("data:image/png;base64,cGljdHVyZQ==".to_owned())
    }

    fn show_work(&self, seed: Seed, works: bool) {
        let button = BUTTONS.iter().find(|(_, of)| *of == Some(seed)).unwrap().0;
        self.works.borrow_mut().push(json!([button, works]));
    }
}

const LOW_MEMORY: &str = "dev-simulate-low-memory";
const BUTTONS: [(&str, Option<Seed>); 8] = [
    ("dev-create-task", Some(Seed::Task)),
    ("dev-create-project", Some(Seed::Project)),
    ("dev-seed-changes", Some(Seed::Changes)),
    ("dev-seed-large-conversation", Some(Seed::LargeConversation)),
    ("dev-seed-usage-data", Some(Seed::UsageData)),
    ("dev-seed-artifacts", Some(Seed::Artifacts)),
    (LOW_MEMORY, None),
    ("dev-seed-knowledge-graph", Some(Seed::KnowledgeGraph)),
];

#[test]
fn a_button_of_the_test_panel_does_what_the_original_does() {
    for case in cases("press-test-harness") {
        let (button, scenario): (String, Scenario) = (case.argument(0), case.argument(1));
        let talk = Rc::new(Talk::default());
        let page = Rc::new(FakePage {
            dice: Cell::new(scenario.seed.unwrap_or(1)),
            drew: RefCell::default(),
            can_draw: !scenario.no_canvas,
            works: RefCell::default(),
        });
        let seeding = Seeding {
            actions: Rc::new(FakeApp::new(&scenario, talk.clone())),
            page: page.clone(),
        };
        let (_, seed) = BUTTONS.iter().find(|(name, _)| *name == button).unwrap();
        with_console(&talk, || {
            // The fake app answers at once.
            match seed {
                Some(seed) => seeding.run(*seed).now_or_never().unwrap(),
                None => {
                    let next = !scenario.is_low_memory;
                    if seeding.simulate_low_memory(next).now_or_never().unwrap() {
                        page.works.borrow_mut().push(json!([LOW_MEMORY, next]));
                    }
                }
            }
        });
        case.assert_returns(
            &json!({ "said": talk.said.take(), "drew": page.drew.take(), "works": page.works.take() }),
        );
    }
}

#[derive(Clone, Default, Props)]
struct HarnessProps {
    scenario: Scenario,
    talk: Rc<Talk>,
}

impl PartialEq for HarnessProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.talk, &other.talk)
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Harness(props: HarnessProps) -> Element {
    use_dev_actions_provider(|| Rc::new(FakeApp::new(&props.scenario, props.talk)));
    rsx! {
        TestHarness {}
    }
}

/// A screen that is not on a page, with what it drew first.
struct Drawn {
    page: VirtualDom,
    first: Mutations,
}

impl Drawn {
    fn new(mut page: VirtualDom) -> Self {
        let mut first = Mutations::default();
        page.rebuild(&mut first);
        set_event_converter(Box::new(SerializedHtmlEventConverter));
        Self { page, first }
    }

    /// Clicks the element that was drawn with this attribute, and waits for what comes of it.
    fn click(&mut self, attribute: &str, value: &str) {
        let element = element(&self.first, attribute, value);
        let click = PlatformEventData::new(Box::new(SerializedMouseData::default()));
        // The row around a switch tells by the page whether it was the switch that was clicked.
        let click = Event::new(Rc::new(click) as Rc<dyn Any>, false);
        self.page.runtime().handle_event("click", click, element);
        let mut context = Context::from_waker(Waker::noop());
        while pin!(self.page.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            self.page.render_immediate(&mut NoOpMutations);
        }
    }
}

#[test]
fn the_test_panel_is_drawn_as_the_original_draws_it() {
    // A page remembers in its storage that it was folded. Without one, a click folds it.
    let mut harness = Drawn::new(VirtualDom::new_with_props(Harness, HarnessProps::default()));
    let [open, folded] = &cases("test-harness-markup")[..] else {
        unreachable!("an open one and a folded one")
    };
    open.assert_returns(&pieces(&dioxus_ssr::render(&harness.page)));
    harness.click("data-testid", "dev-test-harness-collapse");
    folded.assert_returns(&pieces(&dioxus_ssr::render(&harness.page)));
}

/// The buttons as they are in the panel. What needs a page's random numbers is in the test above.
#[test]
fn a_click_in_the_test_panel_does_what_the_original_does() {
    let recorded = cases("press-test-harness").into_iter();
    for (case, expected) in recorded.zip(outputs("press-test-harness")) {
        let (button, scenario): (String, Scenario) = (case.argument(0), case.argument(1));
        // A panel starts with the memory as it is, so only a press that worked gets it there.
        if scenario.seed.is_some() || (scenario.is_low_memory && !scenario.fails.is_empty()) {
            continue;
        }
        let talk = Rc::new(Talk::default());
        let props = HarnessProps {
            scenario: scenario.clone(),
            talk: Rc::clone(&talk),
        };
        with_console(&talk, || {
            let mut harness = Drawn::new(VirtualDom::new_with_props(Harness, props));
            let is_on =
                |harness: &Drawn| dioxus_ssr::render(&harness.page).contains("Stop Low Memory");
            if button != LOW_MEMORY {
                return harness.click("data-testid", &button);
            }
            if scenario.is_low_memory {
                harness.click("aria-pressed", "false");
                talk.said.take();
            }
            assert_eq!(is_on(&harness), scenario.is_low_memory);
            harness.click("aria-pressed", "false");
            // A press that failed changes nothing.
            assert_eq!(
                is_on(&harness) == scenario.is_low_memory,
                expected["works"] == json!([])
            );
        });
        assert_eq!(
            json!(talk.said.take()),
            expected["said"],
            "{button} {scenario:?}"
        );
    }
}

fn config(developer: Option<AppConfigDeveloper>) -> AppConfig {
    AppConfig {
        developer,
        ..AppConfig::default()
    }
}

#[derive(Clone, Props)]
struct SectionsProps {
    config: AppConfig,
    scenario: Scenario,
    talk: Rc<Talk>,
}

impl PartialEq for SectionsProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.talk, &other.talk)
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Sections(props: SectionsProps) -> Element {
    let SectionsProps {
        config,
        scenario,
        talk,
    } = props;
    let app = talk.clone();
    use_dev_actions_provider(|| Rc::new(FakeApp::new(&scenario, app)));
    let update_setting = move |update: SettingUpdate| {
        talk.say(
            "setting",
            [json!(update.patch), update.scope.as_str().into()],
        );
    };
    rsx! {
        SettingsPanelProvider { update_setting,
            DevToolsSections { global_config: config }
        }
    }
}

#[test]
fn the_cards_are_drawn_as_the_original_draws_them() {
    for case in cases("dev-sections-markup") {
        let scenario = Scenario {
            project: (!case.argument::<bool>(1)).then_some(None),
            ..Scenario::default()
        };
        let config = config(case.argument(0));
        let drawn = rsx! {
            Sections { config, scenario, talk: Rc::default() }
        };
        case.assert_returns(&pieces(&dioxus_ssr::render_element(drawn)));
    }
}

/// Every switch is on until somebody turns it off. The recording comes from a build without developer tools, where
/// the original has them off, so this compares with the one whose settings say on.
#[test]
fn a_switch_nobody_touched_is_on() {
    let drawn = rsx! {
        Sections { config: config(None), scenario: Scenario::default(), talk: Rc::default() }
    };
    cases("dev-sections-markup")[0].assert_returns(&pieces(&dioxus_ssr::render_element(drawn)));
}

/// The element with this value of an attribute, among what was drawn.
fn element(drawn: &Mutations, attribute: &str, wanted: &str) -> ElementId {
    let found = drawn.edits.iter().find_map(|edit| match edit {
        Mutation::SetAttribute {
            name,
            value: dioxus::core::AttributeValue::Text(value),
            id,
            ..
        } if *name == attribute && value == wanted => Some(*id),
        _ => None,
    });
    found.unwrap()
}

#[test]
fn a_button_of_the_cards_does_what_the_original_does() {
    for case in cases("press-dev-sections") {
        let (name, value): (String, Option<bool>) = (case.argument(0), case.argument(1));
        // A switch that is to say this has said the opposite until now.
        let setting = match name.as_str() {
            "Inspection bridge" => "previewInspectionServer",
            "Allow unsafe operations" => "previewEvalEnabled",
            _ => "stallProfiler",
        };
        let developer =
            value.map(|value| serde_json::from_value(json!({ setting: !value })).unwrap());
        let test_id = value.map_or(name, |_| format!("setting-row-developer.{setting}"));

        let talk = Rc::new(Talk::default());
        with_console(&talk, || {
            let props = SectionsProps {
                config: config(developer),
                scenario: case.argument(2),
                talk: talk.clone(),
            };
            Drawn::new(VirtualDom::new_with_props(Sections, props)).click("data-testid", &test_id);
        });
        let mut said = talk.said.take();
        // As the recording has them.
        for status in said.iter_mut().filter(|said| said[0] == "updateStatus") {
            status[1].as_object_mut().unwrap().sort_keys();
        }
        case.assert_returns(&said);
    }
}
