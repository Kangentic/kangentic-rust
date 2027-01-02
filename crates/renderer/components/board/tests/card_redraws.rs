//! When a card is drawn again. A board has hundreds, so one that is drawn for nothing costs as much as a new board.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{AgentDetectionInfo, AgentLiveTelemetryUnsupported};
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_board::card::task_card_view::use_live_telemetry_unsupported;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores_board::Shared;
use serde_json::{Value, json};

use crate::drawing::settle;
use crate::markup::app::main_process::MainProcess;
use crate::markup::app::{read, use_app_with};

#[derive(Clone, Default)]
struct Seen {
    page: Rc<RefCell<Option<BoardPage>>>,
    drawn: Rc<Cell<usize>>,
    fact: Rc<RefCell<Option<AgentLiveTelemetryUnsupported>>>,
}

#[expect(non_snake_case, reason = "a component")]
fn App() -> Element {
    let seen = use_context::<Seen>();
    let (scenario, main) = use_hook(|| {
        let cases = load(env!("CARGO_MANIFEST_DIR"), "draw-cards");
        let scenario: Value = cases.first().expect("a card").argument(0);
        let main = MainProcess {
            asked: RefCell::default(),
            answers: RefCell::new(Some(HashMap::new())),
        };
        (scenario, Rc::new(main))
    });
    let time = LocalTime {
        now: 1_767_355_200_000.0,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    let page = use_app_with(&scenario, Some(time), &main);
    seen.page.replace(Some(page));
    rsx! {
        Fact {}
    }
}

#[component]
fn Fact() -> Element {
    let seen = use_context::<Seen>();
    seen.drawn.set(seen.drawn.get() + 1);
    seen.fact
        .replace(use_live_telemetry_unsupported(Some("aider")));
    rsx! {}
}

fn agents(label: &str) -> Shared<Vec<AgentDetectionInfo>> {
    read(&json!([{
        "name": "aider", "displayName": "Aider", "found": true, "path": "aider", "version": "0.80",
        "permissions": [], "defaultPermission": "default",
        "liveTelemetryUnsupported": { "unavailableLabel": label, "unavailableTitle": "No usage." },
    }]))
}

#[test]
fn a_list_of_agents_that_loads_again_draws_a_card_only_when_its_own_agent_changed() {
    let seen = Seen::default();
    let mut dom = VirtualDom::new(App).with_root_context(seen.clone());
    dom.rebuild_in_place();
    settle(&mut dom);
    let configs = seen.page.borrow().as_ref().expect("a page").configs.clone();
    let mut load = |label: &str| {
        configs
            .store()
            .set(|state| state.agent_list = agents(label));
        settle(&mut dom);
        let label = seen.fact.borrow().clone().expect("aider reports nothing");
        (seen.drawn.replace(0), label.unavailable_label)
    };
    load("No live data");
    // Each change of project loads the list again.
    assert_eq!(load("No live data"), (0, "No live data".to_owned()));
    assert_eq!(load("Nothing live"), (1, "Nothing live".to_owned()));
}
