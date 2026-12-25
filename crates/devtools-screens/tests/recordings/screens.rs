//! The two screens against what the originals drew, and against what their buttons did in the app.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::pin::pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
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
use kangentic_ui_stats_accounts::settings::setting_scope::{SettingUpdate, SettingsPanelProvider};
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Layer, SubscriberExt as _};

use super::fake_app::{FakeApp, Scenario, Talk, next_random};
use super::pieces::pieces;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

/// What a page writes to its console.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<Value>>>);

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl<S: tracing::Subscriber> Layer<S> for Lines {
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
        self.0.lock().unwrap().push(json!([kind, message.0]));
    }
}

/// Puts the lines of the console into what the app was made to do, at their place.
fn with_lines(said: Vec<Value>, lines: &Lines) -> Vec<Value> {
    let mut said = said;
    // One press writes one line, right after the call it is about.
    for line in lines.0.lock().unwrap().iter() {
        said.insert(1, line.clone());
    }
    said
}

struct FakePage {
    dice: Cell<u64>,
    drew: RefCell<Vec<String>>,
    /// Each change of a button, on and off.
    works: RefCell<Vec<(Seed, bool)>>,
}

impl SeedPage for FakePage {
    fn random(&self) -> f64 {
        next_random(&self.dice)
    }

    fn draw_card(&self, hue: u32, caption: &str) -> Option<String> {
        self.drew.borrow_mut().extend([
            format!("hsl({hue}, 55%, 45%) | 0 | 0 | 240 | 140"),
            format!("rgba(255, 255, 255, 0.94) | bold 20px sans-serif | {caption} | 16 | 78"),
        ]);
        Some("data:image/png;base64,cGljdHVyZQ==".to_owned())
    }

    fn show_work(&self, seed: Seed, works: bool) {
        self.works.borrow_mut().push((seed, works));
    }
}

#[test]
fn a_button_of_the_test_panel_does_what_the_original_does() {
    for case in cases("press-test-harness") {
        let (button, scenario): (String, Scenario) = (case.argument(0), case.argument(1));
        let (talk, lines) = (Rc::new(Talk::default()), Lines::default());
        let page = Rc::new(FakePage {
            dice: Cell::new(scenario.seed.unwrap_or(1)),
            drew: RefCell::default(),
            works: RefCell::default(),
        });
        let seeding = Seeding {
            actions: Rc::new(FakeApp::new(&scenario, talk.clone())),
            page: page.clone(),
        };
        let seed = match button.as_str() {
            "dev-create-task" => Some(Seed::Task),
            "dev-create-project" => Some(Seed::Project),
            "dev-seed-changes" => Some(Seed::Changes),
            "dev-seed-large-conversation" => Some(Seed::LargeConversation),
            "dev-seed-usage-data" => Some(Seed::UsageData),
            "dev-seed-artifacts" => Some(Seed::Artifacts),
            "dev-seed-knowledge-graph" => Some(Seed::KnowledgeGraph),
            _ => None,
        };
        let console = tracing_subscriber::registry().with(lines.clone());
        tracing::subscriber::with_default(console, || {
            // The fake app answers at once.
            match seed {
                Some(seed) => seeding.run(seed).now_or_never().unwrap(),
                None => {
                    let is_on = seeding.simulate_low_memory(true).now_or_never().unwrap();
                    assert_eq!(is_on, !scenario.fails.contains_key("simulateLowMemory"));
                }
            }
        });
        // A button that was off is on again, however its work ended.
        let works = page.works.take();
        assert!(works.is_empty() || works == [(seed.unwrap(), true), (seed.unwrap(), false)]);
        let said = with_lines(talk.said.take(), &lines);
        case.assert_returns(&json!({ "said": said, "drew": page.drew.take() }));
    }
}

#[component]
fn Harness() -> Element {
    use_dev_actions_provider(|| Rc::new(FakeApp::new(&Scenario::default(), Rc::default())));
    rsx! {
        TestHarness {}
    }
}

#[test]
fn the_test_panel_is_drawn_as_the_original_draws_it() {
    // One that was folded before is folded by the storage of a page, which a walk looks at.
    let case = &cases("test-harness-markup")[0];
    case.assert_returns(&pieces(&dioxus_ssr::render_element(rsx! { Harness {} })));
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
        talk.say("setting", [json!(update.patch), update.scope.as_str().into()]);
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

/// The element with this test id, among what was drawn.
fn element(drawn: &Mutations, test_id: &str) -> ElementId {
    let found = drawn.edits.iter().find_map(|edit| match edit {
        Mutation::SetAttribute {
            name: "data-testid",
            value: dioxus::core::AttributeValue::Text(value),
            id,
            ..
        } if value == test_id => Some(*id),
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
        let developer = value.map(|value| serde_json::from_value(json!({ setting: !value })).unwrap());
        let test_id = value.map_or(name, |_| format!("setting-row-developer.{setting}"));

        let (talk, lines) = (Rc::new(Talk::default()), Lines::default());
        let console = tracing_subscriber::registry().with(lines.clone());
        tracing::subscriber::with_default(console, || {
            let props = SectionsProps {
                config: config(developer),
                scenario: case.argument(2),
                talk: talk.clone(),
            };
            let mut page = VirtualDom::new_with_props(Sections, props);
            let mut drawn = Mutations::default();
            page.rebuild(&mut drawn);
            set_event_converter(Box::new(SerializedHtmlEventConverter));
            let click = PlatformEventData::new(Box::new(SerializedMouseData::default()));
            // The row around a switch tells by the page whether it was the switch that was clicked.
            let click = Event::new(Rc::new(click) as Rc<dyn Any>, false);
            page.runtime()
                .handle_event("click", click, element(&drawn, &test_id));
            let mut context = Context::from_waker(Waker::noop());
            while pin!(page.wait_for_work()).poll(&mut context).is_ready() {
                page.render_immediate(&mut NoOpMutations);
            }
        });
        let mut said = with_lines(talk.said.take(), &lines);
        // As the recording has them.
        for status in said.iter_mut().filter(|said| said[0] == "updateStatus") {
            status[1].as_object_mut().unwrap().sort_keys();
        }
        case.assert_returns(&said);
    }
}
