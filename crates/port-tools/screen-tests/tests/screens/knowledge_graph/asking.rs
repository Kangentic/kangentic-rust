//! What the page shows without a map, its Index, and the chat with the agent that answers.
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::{Graph, Setup, answered, chat_row, project};
use crate::app::{WINDOW_FLOOR, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::steps::set_timeout;

/// Keeps the answer back until the test lets it go, so that something can come before it.
const HOLD_ANSWER: &str = "window.__mockHoldAnswer = true;";

/// A project whose first build is at this percentage.
fn first_build_at(percent: u32) -> Setup {
    Setup {
        is_building: true,
        is_stale: true,
        build_progress: json!({ "pass": 1, "stage": "reading", "percent": percent }),
        ..Setup::default()
    }
}

/// A map of 12 with an agent that says this about these tasks.
fn answering(answer: &str, rows: &[Value]) -> Setup {
    Setup {
        answer: answered(answer, rows, rows),
        ..Setup::map(12)
    }
}

fn six_rows() -> Vec<Value> {
    (0..6)
        .map(|index| chat_row(index, 1.0 - f64::from(index) * 0.1))
        .collect()
}

/// The button beside a line of the Index that says what the line means.
fn about(line: &Locator) -> Locator {
    line.get_by_role(&Role::named("button", pattern("^About ", "")))
}

impl Graph {
    #[track_caller]
    fn open_index(&self) -> Locator {
        self.part("index-toggle").click();
        self.part("index-panel")
    }

    /// The line of a source in the Index, such as `conversations`, and what stands at its end.
    fn source(&self, name: &str) -> Locator {
        self.part(&format!("index-source-{name}"))
    }

    fn source_value(&self, name: &str) -> Locator {
        self.source(&format!("{name}-value"))
    }

    #[track_caller]
    fn expect_settings_open(&self) {
        expect(&self.page.get_by_test_id("settings-panel")).to_be_visible();
    }

    /// Settings are open at the tab where the agent is chosen.
    #[track_caller]
    fn expect_settings_at_its_tab(&self) {
        self.expect_settings_open();
        expect(&self.page.get_by_test_id("settings-tab-knowledgeGraph"))
            .to_have_class(pattern("font-medium", ""));
    }

    /// Has the core say how far the first build of a project is.
    #[track_caller]
    fn push_progress(&self, project: &str, stage: &str, percent: u32) {
        self.page.evaluate_with(
            "([project, progress]) => { window.__mockFireGraphBuildProgress(project, progress); }",
            json!([project, { "pass": 1, "stage": stage, "percent": percent }]),
        );
    }

    fn progress_bar(&self) -> Locator {
        self.part("building-progress")
            .locator(r#"[role="progressbar"]"#)
    }

    /// How many conversations the map draws.
    #[track_caller]
    fn drawn_count(&self) -> Option<String> {
        self.part("canvas").get_attribute("data-drawn-count")
    }

    #[track_caller]
    fn questions(&self) -> Vec<String> {
        let calls = self.answer_calls();
        calls
            .iter()
            .filter_map(|call| call["question"].as_str().map(str::to_owned))
            .collect()
    }

    /// Waits until so many questions went to the core, and gives them back.
    #[track_caller]
    fn expect_calls(&self, count: usize) -> Vec<Value> {
        poll(|| self.answer_calls().len()).to_be(count);
        self.answer_calls()
    }

    /// Has the agent send a part of its answer.
    #[track_caller]
    fn stream(&self, event: &Value) {
        self.page.evaluate_with(
            "(event) => { window.__mockFireAnswerStream(event); }",
            event,
        );
    }
}

pub fn index_panel() {
    set_timeout(45_000);
    let graph = Setup::map(20).open();
    let controls = graph.part("controls");
    expect(&controls).to_contain_text("Display");
    expect(&controls).to_contain_text("Index");
    expect(&graph.part("index-panel")).to_have_count(0);

    // All that can be searched, and not only the 224 whose transcript is still there.
    let index = graph.open_index();
    expect(&graph.source_value("conversations")).to_have_text("638");
    expect(&graph.part("coverage-strip")).to_have_count(0);

    // Most conversations of an old index are like this, so it must not look like a failure.
    let gone = graph.part("index-fact-transcript-gone");
    expect(&gone.get_by_test_id("knowledge-graph-index-fact-transcript-gone-value"))
        .to_have_text("414");
    expect(&about(&gone)).to_have_accessible_description(pattern("still searchable", ""));
    expect(&graph.part("index-fact-failed")).to_have_count(0);

    // It opens to the side. Below the list of regions there is no room, and its lines would run off the window.
    expect(&index).to_contain_text("Size on disk");
    expect(&index).to_contain_text("Links");
    let left = controls.bounding_box();
    let flyout = index.bounding_box();
    let (_, height) = graph.page.viewport_size();
    assert!(flyout.x >= left.right() - 2.0);
    assert!(flyout.bottom() <= height);
}

/// The local model has no build for an Intel Mac, so nothing there can make a map, and no setting helps.
pub fn intel_mac() {
    let graph = Setup {
        after: "window.__mockPlatform = 'darwin'; window.__mockArch = 'x64';".to_owned(),
        ..Setup::map(20)
    }
    .open();
    let card = graph.part("unsupported-card");
    expect(&card).to_contain_text("Knowledge Graph");
    expect(&card).to_contain_text("Unavailable");
    expect(&graph.part("unsupported-why"))
        .to_have_text("The local model does not run on Intel Macs.");
    for id in ["off-card", "off-settings", "index-toggle"] {
        expect(&graph.part(id)).to_have_count(0);
    }
}

pub fn off_card() {
    let graph = Setup {
        has_meaning: false,
        ..Setup::default()
    }
    .open();
    let card = graph.part("off-card");
    expect(&card).to_contain_text("Knowledge Graph");
    expect(&card).to_contain_text("Off");
    expect(&card).to_contain_text("Places conversations by meaning");
    // Without a map this card is all there is.
    expect(&graph.part("index-toggle")).to_have_count(0);
    expect(&graph.part("no-map-panel")).to_have_count(0);
    graph.part("off-settings").click();
    graph.expect_settings_at_its_tab();
}

pub fn first_build() {
    let graph = first_build_at(41).open();
    let card = graph.part("building-card");
    expect(&card).to_contain_text("Building the map");
    expect(&graph.part("building-progress-label")).to_have_text("Reading conversations");
    expect(&graph.part("building-progress-text")).to_have_text("41%");
    // The lines of the Index are in the card as long as there is no map.
    expect(&card.get_by_test_id("knowledge-graph-index-source-conversations-value"))
        .to_have_text("638");
    expect(&card.get_by_test_id("knowledge-graph-building-settings")).to_be_visible();
    expect(&graph.part("index-toggle")).to_have_count(0);

    // It is in the middle of the page, where the box for questions will be.
    poll(|| {
        let (page, _) = graph.part("body").try_bounding_box()?.middle();
        let (card, _) = graph.part("no-map").try_bounding_box()?.middle();
        Some((card - page).abs())
    })
    .until(|apart| apart.is_some_and(|apart| apart <= 2.0));
}

pub fn first_build_at_the_floor() {
    // The card is highest when the conversations and the tasks are both still being read.
    let graph = Setup {
        is_building: true,
        is_stale: true,
        embedded_passages: 50_000,
        projects: json!([
            project("project-1", "Kangentic", 638, 412, Some(1_700_000_100_000)),
            project("project-2", "Mobile App", 10, 12, Some(1_700_000_050_000)),
        ]),
        ..Setup::default()
    }
    .launch();
    let (width, height) = WINDOW_FLOOR;
    graph.page.set_viewport_size(width, height);
    graph.open();
    expect(&graph.part("building-card")).to_be_visible();
    let picker = graph.part("no-map-panel").bounding_box();
    let card = graph.part("no-map").bounding_box();
    let body = graph.part("body").bounding_box();
    assert!(card.x >= picker.right());
    assert!(card.right() <= f64::from(width));
    assert!(card.y >= body.y);
    assert!(card.bottom() <= body.bottom());
    // The room around the card fits too, so there is nothing to scroll.
    let hidden = graph.part("no-map").evaluate(
        "(card) => {
          const scroller = card.closest('.overflow-y-auto');
          return scroller ? scroller.scrollHeight - scroller.clientHeight : null;
        }",
    );
    assert_eq!(hidden, 0);
}

/// The page asks the core for a build before it draws. Else the card without a map would show until the first news of the build.
pub fn first_build_at_once() {
    let graph = Setup {
        after: "window.__mockRefreshGraphResult = { pass: 1, stage: 'reading', percent: 0 };"
            .to_owned(),
        ..Setup::default()
    }
    .launch();
    graph.page.evaluate(
        r#"() => {
          window.__emptyCardSeen = false;
          new MutationObserver(() => {
            if (document.querySelector('[data-testid="knowledge-graph-empty-card"]')) window.__emptyCardSeen = true;
          }).observe(document.body, { childList: true, subtree: true });
        }"#,
    );
    graph.open();
    expect(&graph.part("building-progress-text")).to_have_text("0%");
    let was_seen = graph.page.evaluate("() => window.__emptyCardSeen");
    assert_eq!(was_seen, false);
}

pub fn progress_without_map() {
    let graph = Setup::default().open();
    expect(&graph.part("empty-card")).to_be_visible();
    let value = graph.part("building-progress-text");
    graph.push_progress("project-1", "reading", 12);
    expect(&value).to_have_text("12%");
    graph.push_progress("project-1", "placing", 96);
    expect(&value).to_have_text("96%");
    expect(&graph.part("building-progress-label")).to_have_text("Placing conversations");
}

pub fn progress_bar() {
    let graph = first_build_at(41).open();
    let bar = graph.progress_bar();
    let fill = bar.locator(":scope > div");
    // The bar says the number to a screen reader, and draws it as the width of its fill.
    let width = |percent: u32| pattern(&format!(r"width:\s*{percent}%"), "");
    expect(&bar).to_have_attribute("aria-valuenow", "41");
    expect(&fill).to_have_attribute("style", width(41));

    graph.push_progress("project-1", "reading", 63);
    expect(&bar).to_have_attribute("aria-valuenow", "63");
    expect(&fill).to_have_attribute("style", width(63));
}

/// Each project has a card of its own. With one card for both, the bar would slide from the number of the first project to that of
/// the second. An attribute that the test puts on the card tells whether it is still the same one.
pub fn progress_of_another_project() {
    let graph = Setup {
        second: Some("reading"),
        ..first_build_at(41)
    }
    .open();
    let card = graph.part("building-card");
    let bar = graph.progress_bar();
    let mark = |project: &str| {
        card.evaluate_with(
            "(card, project) => { card.setAttribute('data-mounted-for', project); }",
            project,
        );
    };
    expect(&bar).to_have_attribute("aria-valuenow", "41");
    mark("project-1");
    expect(&card).to_have_attribute("data-mounted-for", "project-1");

    // As a window does that follows the project of the main window. The graph stays open, because closing it would end the card anyway.
    graph.page.evaluate(
        "async () => { await window.__zustandStores.knowledgeGraph.getState().loadSnapshot('project-2'); }",
    );
    // The number and the new card come together, so one look is enough.
    expect(&bar).to_have_attribute("aria-valuenow", "63");
    assert_eq!(card.get_attribute("data-mounted-for"), None);

    // Within one project the card stays, so there the bar can slide.
    mark("project-2");
    graph.push_progress("project-2", "reading", 77);
    expect(&bar).to_have_attribute("aria-valuenow", "77");
    expect(&card).to_have_attribute("data-mounted-for", "project-2");
}

pub fn exact_links() {
    let graph = Setup::map(60).open();
    expect(&graph.part("canvas")).to_be_visible();
    expect(&graph.part("index-panel")).to_have_count(0);
    let index = graph.open_index();
    expect(&index).to_contain_text("Conversations");
    expect(&index).to_contain_text("638");
    expect(&graph.part("index-fact-size-value")).to_have_text("3.00 GB");
    // A place on the map is only about a third true to the vectors. The links are taken from the vectors themselves.
    let links = graph.part("index-fact-map");
    expect(&links).to_contain_text("Links");
    expect(&about(&links)).to_have_accessible_description(pattern("exact", ""));
}

pub fn index_like_settings() {
    let graph = Setup::map(20).open();
    let index = graph.open_index();
    expect(&index).to_contain_text("What Quick Find and the Knowledge Graph search.");
    let lines = graph
        .part("index-sources")
        .locator(r#"[data-testid^="knowledge-graph-index-source-"]:not([data-testid$="-value"])"#);
    let names = lines
        .evaluate_all("(all) => all.map((line) => line.querySelector('span')?.textContent ?? '')");
    assert_eq!(
        names,
        json!([
            "Conversations",
            "Tasks",
            "Commits",
            "Task summaries",
            "Source code"
        ])
    );

    expect(&graph.source_value("conversations")).to_have_text("638");
    // Half of the tasks are read by the model.
    expect(&graph.source_value("tasks")).to_have_text("50%");
    expect(&index).not().to_contain_text("Task records");
    // Commits are kept as text, so there is only a number of them.
    expect(&graph.source_value("commits")).to_have_text("1,422");
    // The summaries are off. This is how many would be written.
    expect(&graph.source_value("summaries")).to_have_text("112 tasks");
    expect(&graph.source_value("code")).to_have_text("Off");
    expect(&index).not().to_contain_text("Session changes");

    // What is searched is changed in Settings only.
    expect(&index.locator(r#"[role="switch"]"#)).to_have_count(0);
    let facts = graph.part("index-facts");
    expect(&facts).to_contain_text("Size on disk");
    expect(&facts).not().to_contain_text("Chunks");
    expect(&facts).not().to_contain_text("Embedded");

    graph.part("index-settings").click();
    graph.expect_settings_at_its_tab();
    expect(&index).to_have_count(0);
}

#[track_caller]
fn expect_summaries(setup: &Setup, wanted: &str) {
    let graph = setup.open();
    graph.open_index();
    let line = graph.source("summaries");
    expect(&line).to_contain_text("Task summaries");
    expect(&line).to_contain_text(wanted);
}

/// How many would be written.
pub fn summaries_off() {
    let setup = Setup {
        summaries_written: 0,
        summary_state: "idle",
        ..Setup::map(20)
    };
    expect_summaries(&setup, "412 tasks");
}

/// What is missing, and not a number that does not move.
pub fn summaries_without_agent() {
    let setup = Setup {
        has_summaries: true,
        has_agent: false,
        summaries_written: 0,
        summary_state: "idle",
        ..Setup::map(20)
    };
    expect_summaries(&setup, "Needs an agent");
}

pub fn summaries_being_written() {
    let setup = Setup {
        has_summaries: true,
        ..Setup::map(20)
    };
    expect_summaries(&setup, "72%");
}

/// Nothing is being written, so a percentage would stand still.
pub fn summaries_at_rest() {
    let setup = Setup {
        has_summaries: true,
        summary_state: "idle",
        ..Setup::map(20)
    };
    expect_summaries(&setup, "300 of 412, 1 skipped");
}

/// The map stays when the Knowledge Graph is switched off, and the model reads nothing any more. So the Index gives numbers, and no
/// percentage that would stand still.
pub fn index_while_off() {
    let graph = Setup {
        is_on: false,
        has_summaries: true,
        ..Setup::map(20)
    }
    .open();
    graph.open_index();
    expect(&graph.source_value("tasks")).to_have_text("412");
    expect(&graph.source("summaries")).to_contain_text("Needs the Knowledge Graph");
    expect(&graph.source("code")).to_contain_text("Needs the Knowledge Graph");
}

/// Switching the setting on starts no build, so no news of one would take the card away.
pub fn settings_change() {
    let graph = Setup {
        has_meaning: false,
        ..Setup::default()
    }
    .open();
    let card = graph.part("off-card");
    expect(&card).to_be_visible();
    graph.page.evaluate(
        "() => {
          const api = window.electronAPI.knowledgeGraph;
          const before = api.graphSnapshot.bind(api);
          api.graphSnapshot = async () => {
            const snapshot = await before();
            return snapshot ? { ...snapshot, semanticAvailable: true } : snapshot;
          };
          window.__mockEmitConfigChanged();
        }",
    );
    expect(&card).to_have_count(0);
}

pub fn press_selects() {
    let graph = Setup::map(12).open();
    let index = graph.select_conversation();
    let detail = graph.part("detail");
    let chunks = format!("{} chunks", 10 + index);
    for text in ["Indexed", &chunks, "Agent", "Claude Code", "Region"] {
        expect(&detail).to_contain_text(text);
    }
    let open = graph.part("open-conversation");
    expect(&open).to_be_enabled();

    // It opens over the map. On the board's layer it would be under the map, where nobody sees it.
    open.click();
    poll(|| graph.windows_in("knowledgeGraphWindows"))
        .to_be(vec![format!("conversation:session-{index}")]);
}

/// The name of a region on the map.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegionLabel {
    is_drawn: bool,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

#[track_caller]
fn region_labels(graph: &Graph) -> Vec<RegionLabel> {
    graph.page.read(
        r#"() => [...document.querySelectorAll('[data-testid="knowledge-graph-cluster-label"]')].map((label) => {
          const { left, top, right, bottom } = label.getBoundingClientRect();
          return { isDrawn: Number(label.style.opacity || '0') > 0, left, top, right, bottom };
        })"#,
        (),
    )
}

/// The browser speaks American English, so a date that does not ask the app for its language begins with the month.
pub fn german_dates() {
    let graph = Setup {
        after: "window.__mockPreConfigure((state) => { state.config.displayLanguage = 'de'; });"
            .to_owned(),
        ..Setup::map(12)
    }
    .open();
    expect(&graph.part("canvas")).to_have_attribute("data-drawn-count", "12");
    graph.expect_titles();
    graph.expect_camera_at_rest();

    // The label of a region gets the mouse before anything behind it. The day is the 14th or the 15th, by the time zone.
    let labels = region_labels(&graph);
    let label = labels.iter().find(|label| label.is_drawn);
    let label = label.expect("the name of a region is drawn");
    graph.page.mouse_move(
        (label.left + label.right) / 2.0,
        (label.top + label.bottom) / 2.0,
    );
    let card = graph.part("region-card");
    expect(&card).to_be_visible();
    expect(&card).to_contain_text(pattern(r"1[45]\.11\.2023.*1[45]\.11\.2023", ""));

    // For the same reason the title of a conversation has to be clear of them.
    let labels = region_labels(&graph);
    let is_clear = |(x, y): &(f64, f64)| {
        !labels.iter().any(|label| {
            (label.left - 8.0..=label.right + 8.0).contains(x)
                && (label.top - 8.0..=label.bottom + 8.0).contains(y)
        })
    };
    let aims = graph.free_titles();
    let aim = aims.iter().map(|title| title.aim()).find(is_clear);
    let (x, y) = aim.expect("a title is clear of the panels and the regions");
    graph.page.mouse_move(x, y);
    let card = graph.part("hover-card");
    expect(&card).to_be_visible();
    expect(&card).to_contain_text(pattern(r"1[45]\.11\.2023", ""));

    // Its own date, and those of its three neighbors.
    graph.select_conversation();
    let dates = graph
        .part("detail")
        .get_by_text(pattern(r"^1[45]\.11\.2023$", ""));
    expect(&dates).to_have_count(4);
}

pub fn summary_of_the_task() {
    {
        let graph = Setup {
            after: "window.__mockPreConfigure(() => ({
              memoryTaskSummaries: Object.fromEntries(Array.from({ length: 12 }, (_, index) => (
                [`task-${index}`, `Fixed the wheel scroll for task ${index}.`]
              ))),
            }));"
                .to_owned(),
            ..Setup::map(12)
        }
        .open();
        let index = graph.select_conversation();
        expect(&graph.part("detail-summary"))
            .to_have_text(format!("Fixed the wheel scroll for task {index}."));
        let last = graph
            .page
            .evaluate("() => (window.__mockTaskSummaryCalls ?? []).at(-1)");
        assert_eq!(
            last,
            json!({ "projectId": "project-1", "taskId": format!("task-{index}") })
        );
    }

    let graph = Setup::map(12).open();
    graph.select_conversation();
    expect(&graph.part("detail-title")).to_be_visible();
    poll(|| {
        graph
            .page
            .read::<u32>("() => window.__mockTaskSummaryCalls?.length ?? 0", ())
    })
    .until(|count| *count > 0);
    expect(&graph.part("detail-summary")).to_have_count(0);
}

fn is_some_text(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.is_empty())
}

pub fn enter_asks() {
    let graph = Setup::map(30).open();
    let input = graph.part("search-input");
    // The source code is not indexed, so the box does not offer it.
    expect(&input).to_have_attribute("placeholder", "Ask about your tasks and conversations");
    input.fill("sphere fit");
    input.fill("What was the most expensive task?");
    let watched = graph.watch_frames("chat");
    assert_eq!(watched.frames_with_match, 0);
    assert_eq!(watched.answer_calls, 0);
    expect(&graph.part("chat")).to_have_count(0);
    assert!(graph.answer_calls().is_empty());

    input.press("Enter");
    let calls = graph.expect_calls(1);
    let call = &calls[0];
    assert_eq!(call["question"], "What was the most expensive task?");
    assert_eq!(call["projectId"], "project-1");
    assert_eq!(call["granularity"], "balanced");
    assert!(is_some_text(&call["requestId"]));
    assert!(is_some_text(&call["context"]["chatId"]));
    assert_eq!(call["context"]["history"], json!([]));
    // No filter is set. The core gets that as a null, and not as nothing.
    assert_eq!(call["context"].get("scopeDocKeys"), Some(&Value::Null));
}

pub fn offers_code() {
    let graph = Setup {
        has_code: true,
        ..Setup::map(12)
    }
    .open();
    expect(&graph.part("search-input")).to_have_attribute(
        "placeholder",
        "Ask about your tasks, conversations and code",
    );
    graph.open_index();
    expect(&graph.source("code")).to_contain_text("Source code");
    // 4,210 of 12,186, rounded down.
    expect(&graph.source_value("code")).to_have_text("34%");
}

pub fn says_who_answers() {
    let graph = Setup::map(30).open();
    let ask = graph.part("ask");
    expect(&ask).to_have_count(0);
    graph.part("search-input").fill("sphere fit");
    expect(&ask).to_be_visible();
    expect(&ask).to_have_accessible_name("Ask Claude Code");
    ask.hover();
    expect(&graph.part("ask-tip")).to_have_text("Ask Claude Code");
    assert!(graph.answer_calls().is_empty());
}

pub fn tip_by_keyboard() {
    let graph = Setup::map(30).open();
    let input = graph.part("search-input");
    let ask = graph.part("ask");
    let tip = graph.part("ask-tip");
    input.fill("sphere fit");
    expect(&ask).to_be_visible();
    expect(&tip).to_have_count(0);
    // A screen reader hears it also while the tip is closed.
    expect(&ask).to_have_accessible_name("Ask Claude Code");

    input.press("Tab");
    expect(&ask).to_be_focused();
    expect(&tip).to_be_visible();
    expect(&tip).to_have_text("Ask Claude Code");

    graph.page.press("Shift+Tab");
    expect(&input).to_be_focused();
    expect(&tip).to_have_count(0);
}

pub fn related_first() {
    let graph = Setup {
        after: HOLD_ANSWER.to_owned(),
        ..answering("The settled answer, about #103.", &[chat_row(3, 1.0)])
    }
    .open();
    graph.ask("what fixed the relay?");
    let chat = graph.part("chat");
    let pending = graph.part("chat-pending");
    let answer = graph.part("chat-answer");
    expect(&chat).to_be_visible();
    expect(&graph.part("chat-title")).to_have_text("Chat");
    expect(&chat).not().to_contain_text("Claude Code");
    expect(&graph.part("search-input")).to_have_count(0);
    expect(&graph.part("chat-question")).to_have_text("what fixed the relay?");
    expect(&pending).to_contain_text("Finding related work");

    // What the agent gets to read comes before any word of the answer.
    let calls = graph.expect_calls(1);
    let request = &calls[0]["requestId"];
    let related = [chat_row(3, 1.0), chat_row(4, 0.5)];
    graph.stream(&json!({
        "requestId": request,
        "kind": "set",
        "related": related,
        "handedCount": 2,
    }));
    expect(&graph.part("chat-reading")).to_have_text("Reading 2 related tasks");
    let count = graph.page.evaluate(
        "() => window.__zustandStores.knowledgeGraph.getState().thread[0].related?.length",
    );
    assert_eq!(count, 2);

    // A search by the agent itself is one more step, named by what it looks for.
    graph.stream(&json!({
        "requestId": request,
        "kind": "search",
        "query": "relay pairing",
        "docKeys": ["conversation::doc-3"],
    }));
    expect(&pending).to_contain_text("Read 2 related tasks");
    expect(&pending).to_contain_text("relay pairing");

    // The first words take the place of the steps. Those for another question go nowhere.
    let words = "We dropped it because ";
    graph.stream(&json!({ "requestId": request, "kind": "text", "text": words }));
    expect(&answer).to_contain_text("We dropped it because");
    expect(&pending).to_have_count(0);
    graph.stream(&json!({ "requestId": "stale", "kind": "text", "text": "NOT THIS" }));
    expect(&answer).not().to_contain_text("NOT THIS");

    graph
        .page
        .evaluate("() => { window.__mockReleaseAnswer(); }");
    expect(&answer).to_contain_text("The settled answer");
    expect(&graph.part("chat-row")).to_have_count(1);
}

pub fn marks_and_rows() {
    let words = "Mostly #100, then #103. Step #999 is not a task here.";
    let graph = answering(words, &six_rows()).open();
    graph.ask("which tasks touched the relay?");
    // The number of a task that the answer is about is a mark. Any other stays text.
    expect(&graph.part("chat-ticket")).to_have_texts(&["#100", "#103"]);
    expect(&graph.part("chat-answer")).to_contain_text("#999");

    let rows = graph.part("chat-row");
    let more = graph.part("chat-rows-more");
    expect(&rows).to_have_count(5);
    expect(&rows.first()).to_contain_text("#100");
    expect(&rows.first()).to_contain_text("Conversation 0");
    expect(&more).to_have_text("Show all 6");
    more.click();
    expect(&rows).to_have_count(6);
    graph.part("chat-rows-fewer").click();
    expect(&rows).to_have_count(5);
    expect(&more).to_have_text("Show all 6");
}

pub fn row_opens_at_the_passage() {
    let graph = answering("#103 fixed it.", &[chat_row(3, 1.0)]).open();
    graph.ask("what fixed the relay?");

    // A window forgets its passage once it has scrolled there. It scrolls when the transcript is there, so without one the passage stays.
    graph
        .page
        .evaluate("() => { window.electronAPI.transcripts.get = () => new Promise(() => {}); }");
    let opened = || {
        graph.page.evaluate(
            "() => Object.values(window.__zustandStores.knowledgeGraphWindows.getState().windows)
              .map(({ kind, anchor, scrollToTurnUuid }) => ({ kind, anchor, scrollToTurnUuid }))",
        )
    };
    let at_the_passage = json!([
        { "kind": "conversation", "anchor": "session-3", "scrollToTurnUuid": "u-3" },
    ]);

    let row = graph.part("chat-row");
    row.click();
    poll(opened).to_be(at_the_passage.clone());
    graph.page.get_by_test_id("conversation-close").click();
    poll(opened).to_be(json!([]));

    // The mark in the answer leads to the same place.
    graph.part("chat-ticket").click();
    poll(opened).to_be(at_the_passage.clone());

    // Another press brings the window to the front, and opens no second one. The window may lie over the row, so no mouse can press it.
    row.dispatch_event("click", &json!({}));
    settle_frames(&graph.page, 2);
    assert_eq!(opened(), at_the_passage);
}

pub fn narrows_the_map() {
    let related = [chat_row(3, 1.0), chat_row(4, 0.9), chat_row(5, 0.8)];
    let graph = Setup {
        answer: answered("It was #103.", &related[..1], &related),
        ..Setup::map(30)
    }
    .open();
    assert_eq!(graph.drawn_count().as_deref(), Some("30"));
    graph.ask("what fixed the relay?");
    // Only the task of the answer. What the agent read for it is not on the map either.
    poll(|| graph.title_texts()).to_be(vec!["Conversation 3"]);
    poll(|| graph.drawn_count()).to_be(Some("1".to_owned()));
}

pub fn task_without_conversation() {
    let mut row = chat_row(0, 1.0);
    row["key"] = json!("task-old");
    row["taskId"] = json!("task-old");
    row["displayId"] = json!(14);
    row["title"] = json!("Add support for OpenCode agent");
    row["docKeys"] = json!([]);
    row["passage"] = Value::Null;
    let setup = Setup {
        answer: answered("That was #14.", &[row], &[]),
        ..Setup::map(12)
    };

    {
        let graph = setup.open();
        graph.ask("which task added OpenCode?");
        let row = graph.part("chat-row");
        expect(&row).to_be_enabled();
        row.click();
        expect(&graph.part("page")).to_have_count(0);
        poll(|| graph.task_on_board()).to_be("task-old");
    }

    // A window of its own has no board, so the row only names the task.
    let graph = setup.open_detached();
    graph.ask("which task added OpenCode?");
    expect(&graph.part("chat-row")).to_be_disabled();
    let button = graph
        .page
        .locator(r#"button[data-testid="knowledge-graph-chat-ticket"]"#);
    expect(&button).to_have_count(0);
}

pub fn follow_up() {
    let rows = six_rows();
    let graph = answering("Mostly #100.", &rows).open();
    graph.ask("which tasks touched the relay?");
    expect(&graph.part("chat-row")).to_have_count(5);
    let composer = graph.part("chat-input");
    expect(&composer).to_have_attribute("placeholder", "Ask a follow-up");
    composer.fill("which of those cost the most?");
    composer.press("Enter");

    let calls = graph.expect_calls(2);
    let (first, second) = (&calls[0]["context"], &calls[1]["context"]);
    assert_eq!(second["chatId"], first["chatId"]);
    let keys: Vec<&Value> = rows.iter().map(|row| &row["key"]).collect();
    assert_eq!(
        second["history"],
        json!([{
            "question": "which tasks touched the relay?",
            "answer": "Mostly #100.",
            "taskKeys": keys,
        }])
    );

    expect(&graph.part("chat-question")).to_have_count(2);
    let collapsed = graph.part("chat-rows-collapsed");
    expect(&collapsed).to_have_text("Show 6 tasks");
    expect(&graph.part("chat-row")).to_have_count(5);
    expect(&graph.part("search-input")).to_have_count(0);

    // Opening the rows of the first answer puts its tasks back on the map.
    let is_first_on_map = || {
        graph.page.evaluate(
            "() => {
              const { focusedTurnId, thread } = window.__zustandStores.knowledgeGraph.getState();
              return focusedTurnId === thread[0].id;
            }",
        )
    };
    assert_eq!(is_first_on_map(), false);
    collapsed.click();
    poll(is_first_on_map).to_be(true);
}

pub fn one_conversation() {
    let rows = [chat_row(10, 1.0)];
    let graph = Setup {
        answer: answered("That was #110, one conversation.", &rows, &rows),
        ..Setup::map(30)
    }
    .open();
    graph.ask("what was the longest conversation?");
    expect(&graph.part("chat-row")).to_have_count(1);
    // Without its neighbors.
    poll(|| graph.title_texts()).to_be(vec!["Conversation 10"]);
    poll(|| graph.drawn_count()).to_be(Some("1".to_owned()));
}

/// The agent always gets what is closest to the question, also when nothing fits. That must not light up under an answer that says so.
pub fn names_no_tasks() {
    let related = [chat_row(3, 1.0), chat_row(4, 0.9), chat_row(5, 0.8)];
    let graph = Setup {
        answer: answered("Nothing here covers Kubernetes autoscaling.", &[], &related),
        ..Setup::map(30)
    }
    .open();
    let whole_map = graph.drawn_count();
    assert_eq!(whole_map.as_deref(), Some("30"));
    graph.ask("How did we set up Kubernetes autoscaling?");
    // What the map lights up comes together with the answer. A look before that would prove nothing, because the map was whole.
    expect(&graph.part("chat-answer")).to_contain_text("Nothing here covers");

    // The number counts only when it stays for some frames.
    let settled = || {
        let before = graph.drawn_count();
        settle_frames(&graph.page, 2);
        graph
            .drawn_count()
            .filter(|after| before.as_ref() == Some(after))
    };
    poll(settled).to_be(whole_map);
    // With tasks lit up only those have a title.
    let has_other_title = || {
        let is_related = |title: &String| related.iter().any(|row| row["title"] == *title);
        !graph.title_texts().iter().all(is_related)
    };
    poll(has_other_title).to_be(true);
}

pub fn detached() {
    let graph = answering("It was #103.", &[chat_row(3, 1.0)]).open_detached();
    // There is no board behind it.
    expect(&graph.part("page")).to_have_count(0);
    graph.ask("what fixed the relay?");
    expect(&graph.part("chat-answer")).to_contain_text("It was");
    expect(&graph.part("chat-row")).to_have_count(1);
    graph.part("chat-end").click();
    expect(&graph.part("search-input")).to_be_visible();
}

pub fn detached_without_agent() {
    let graph = Setup {
        has_agent: false,
        ..Setup::map(12)
    }
    .open_detached();
    graph.ask("what fixed the relay?");
    expect(&graph.part("setup-hint")).to_contain_text("Settings > Knowledge Graph");
    expect(&graph.part("chat")).to_have_count(0);
    assert!(graph.answer_calls().is_empty());
}

pub fn ends_the_chat() {
    let graph = answering("Mostly #100.", &[chat_row(0, 1.0)]).open();
    graph.ask("which tasks touched the relay?");
    expect(&graph.part("chat-row")).to_have_count(1);
    graph.part("chat-end").click();
    expect(&graph.part("chat")).to_have_count(0);
    let input = graph.part("search-input");
    expect(&input).to_be_visible();
    expect(&input).to_have_value("");
}

/// The chats that the core was told of, by their ids.
#[derive(Debug, Deserialize)]
struct Chats {
    /// An agent was started for it before any question.
    warmed: Vec<String>,
    ended: Vec<String>,
    asked: Vec<String>,
}

impl Chats {
    fn last_warmed(&self) -> String {
        self.warmed.last().expect("an agent was started").clone()
    }
}

pub fn warm_agent() {
    let graph = answering("Mostly #100.", &[chat_row(0, 1.0)]).open();
    let chats = || -> Chats {
        graph.page.read(
            "() => ({
              warmed: (window.__mockAnswerPrewarms ?? []).map((one) => one.chatId),
              ended: window.__mockEndChatCalls ?? [],
              asked: (window.__mockGraphAnswerCalls ?? []).map((call) => call.context?.chatId ?? ''),
            })",
            (),
        )
    };
    let first = poll(chats)
        .until(|chats| !chats.warmed.is_empty())
        .last_warmed();
    graph.ask("which tasks touched the relay?");
    expect(&graph.part("chat-row")).to_have_count(1);
    assert_eq!(chats().asked, [first.as_str()]);

    // The end of a chat lets its agent go, and starts one for the next chat.
    graph.part("chat-end").click();
    poll(chats).until(|chats| chats.ended.contains(&first));
    let next = chats().last_warmed();
    assert_ne!(next, first);

    // So does the end of the graph.
    graph.page.get_by_test_id("app-rail-projects").click();
    graph.part("page").wait_hidden(5_000);
    poll(chats).until(|chats| chats.ended.contains(&next));
}

pub fn failed_answer() {
    let graph = Setup {
        after:
            "window.__mockAnswerResultQueue = [{ ok: false, reason: 'Claude Code CLI not found' }];"
                .to_owned(),
        ..answering("It was #100.", &[chat_row(0, 1.0)])
    }
    .open();
    graph.ask("what happened?");
    let failed = graph.part("chat-turn-failed");
    expect(&failed).to_contain_text("CLI not found");
    graph.part("chat-retry").click();
    expect(&graph.part("chat-answer")).to_contain_text("It was");
    expect(&failed).to_have_count(0);
    // The same question again, and not a second one below it.
    expect(&graph.part("chat-question")).to_have_count(1);
    assert_eq!(graph.questions(), ["what happened?", "what happened?"]);
}

pub fn filters_are_the_scope() {
    let graph = answering("Eight finished.", &[]).open();
    graph.part("filter-outcome-done").click();
    graph.ask("how many tasks finished?");
    let calls = graph.expect_calls(1);
    let scope = calls[0]["context"]["scopeDocKeys"].as_array();
    let mut scope: Vec<&str> = scope
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    scope.sort_unstable();
    // The tasks of the seed are open at each third place, from the second on.
    let mut wanted = [0, 2, 3, 5, 6, 8, 9, 11].map(|index| format!("conversation::doc-{index}"));
    wanted.sort_unstable();
    assert_eq!(scope, wanted);
    expect(&graph.part("chat")).not().to_contain_text("Done");
}

pub fn no_agent() {
    let graph = Setup {
        has_agent: false,
        ..Setup::map(30)
    }
    .open();
    let input = graph.part("search-input");
    expect(&input).to_be_enabled();
    graph.ask("what changed the renderer?");
    graph.expect_settings_at_its_tab();
    expect(&graph.part("chat")).to_have_count(0);
    expect(&input).to_have_value("what changed the renderer?");
}

/// Types into Quick Find, whose last row hands the words to the Knowledge Graph, and gives that row back.
#[track_caller]
fn type_into_quick_find(graph: &Graph) -> Locator {
    graph.page.press("Control+Shift+F");
    graph
        .page
        .get_by_test_id("search-palette-input")
        .fill("what changed the renderer?");
    graph.page.get_by_test_id("search-palette-ask")
}

pub fn quick_find() {
    let graph = Setup::map(30).launch();
    let ask = type_into_quick_find(&graph);
    // No word of it is found, so this row is the one that Enter takes.
    expect(&ask).to_have_attribute("aria-selected", "true");
    graph.page.press("Enter");
    expect(&graph.page.get_by_test_id("search-palette")).to_have_count(0);
    expect(&graph.part("page")).to_be_visible();
    expect(&graph.part("chat")).to_contain_text("what changed the renderer?");
}

pub fn quick_find_without_agent() {
    let graph = Setup {
        has_agent: false,
        ..Setup::map(30)
    }
    .launch();
    type_into_quick_find(&graph).click();
    graph.expect_settings_open();
    expect(&graph.part("chat")).to_have_count(0);
    // The question waits in the box of the graph.
    expect(&graph.part("search-input")).to_have_value("what changed the renderer?");
}

pub fn queued_question() {
    let graph = Setup {
        after: HOLD_ANSWER.to_owned(),
        ..answering("The first answer.", &[chat_row(0, 1.0)])
    }
    .open();
    graph.ask("first question");
    poll(|| graph.answer_calls().len()).to_be(1_usize);

    // The row in Quick Find calls this. Quick Find itself would have to lie over the open graph.
    graph.page.evaluate(
        "() => { window.__zustandStores.knowledgeGraph.getState().askInGraph('second question', null); }",
    );
    // While the first answer is on its way the second question waits.
    assert_eq!(graph.watch_frames("chat").answer_calls, 1);
    assert_eq!(graph.questions(), ["first question"]);

    graph
        .page
        .evaluate("() => { window.__mockHoldAnswer = false; window.__mockReleaseAnswer(); }");
    poll(|| graph.questions()).to_be(vec!["first question", "second question"]);
    expect(&graph.part("chat-question")).to_have_count(2);
}

/// The page asks what an agent can do, and never takes another one in its place.
pub fn agent_that_cannot_answer() {
    let graph = Setup {
        after:
            "window.__mockAgentListOverrides = { claude: { supportsAnswerFromContext: false } };"
                .to_owned(),
        ..Setup::map(30)
    }
    .open();
    graph.ask("anything");
    graph.expect_settings_open();
    expect(&graph.part("chat")).to_have_count(0);
}

/// Settings at the choice of the agent, with Grok beside Claude. A question without an agent leads there.
#[track_caller]
fn open_choice_of_agent(grok: &Value) -> Graph {
    let agents = json!({
        "grok": { "found": true, "path": "/usr/bin/grok", "version": "1", "capabilities": grok },
    });
    let graph = Setup {
        has_agent: false,
        after: format!(
            "window.__mockPreConfigure((state) => {{
              Object.assign(state.config.knowledgeGraph, {{ indexingEnabled: true, enabled: true }});
            }});
            window.__mockAgentListOverrides = {agents};"
        ),
        ..Setup::map(30)
    }
    .open();
    graph.ask("anything");
    graph.expect_settings_open();
    graph
}

impl Graph {
    #[track_caller]
    fn choose_agent(&self, agent: &str) {
        self.part("answer-agent").click();
        self.part(&format!("answer-agent-option-{agent}")).click();
    }

    fn effort_option(&self, level: &str) -> Locator {
        self.part(&format!("answer-effort-option-{level}"))
    }
}

pub fn effort_of_the_agent() {
    let graph = open_choice_of_agent(&json!({
        "effortLevels": ["low", "medium", "high", "xhigh"],
        "supportsModelOverride": true,
        "models": ["grok-4.7"],
    }));
    let effort = graph.part("answer-effort");
    // Nothing chosen shows what is recommended.
    let expect_recommended = || {
        expect(&effort).to_have_value("");
        expect(&effort).to_have_attribute("placeholder", "low");
    };
    graph.choose_agent("claude");
    for row in ["knowledgeGraph.model", "knowledgeGraph.effort"] {
        let row = format!("setting-row-{row}");
        expect(&graph.page.get_by_test_id(&row)).to_be_visible();
    }
    expect_recommended();
    effort.click();
    graph.effort_option("max").click();
    expect(&effort).to_have_value("max");

    // The levels are those of one agent, so another agent begins without one.
    graph.choose_agent("grok");
    expect_recommended();
    effort.click();
    expect(&graph.effort_option("max")).to_have_count(0);
    expect(&graph.effort_option("xhigh")).to_be_visible();
}

pub fn effort_of_the_model() {
    let graph = open_choice_of_agent(&json!({
        "effortLevels": [],
        "effortLevelsByModel": { "model-a": ["low", "high"], "model-b": ["max"] },
        "supportsModelOverride": true,
        "models": ["model-a", "model-b"],
    }));
    graph.choose_agent("grok");
    let effort = graph.part("answer-effort");
    let choose_model = |model: &str| {
        graph.part("answer-model").click();
        graph
            .part("answer-model-menu")
            .locator(&format!(r#"[data-model-id="{model}"]"#))
            .click();
    };
    let [low, high, max] = ["low", "high", "max"].map(|level| graph.effort_option(level));

    choose_model("model-a");
    expect(&effort).to_be_visible();
    effort.click();
    expect(&low).to_be_visible();
    expect(&high).to_be_visible();
    expect(&max).to_have_count(0);
    low.click();

    choose_model("model-b");
    effort.click();
    expect(&max).to_be_visible();
    expect(&low).to_have_count(0);
    expect(&high).to_have_count(0);
}

/// The tab asks the core every 1,500 ms how the index is doing. One such question can take longer than that, and a second one would
/// only add to the work. Here each answer waits for the test, and the test moves the clock.
pub fn one_status_read() {
    let graph = Setup {
        has_clock: true,
        ..Setup::default()
    }
    .launch();
    let page = &graph.page;
    // The tab asks only while the index is on, so that comes first.
    page.evaluate(
        "async () => {
          await window.electronAPI.config.set({ knowledgeGraph: { indexingEnabled: true, enabled: true } });
          await window.__zustandStores?.config.getState().loadConfig();
        }",
    );
    page.evaluate(
        "() => {
          const api = window.electronAPI.knowledgeGraph;
          const realRead = api.getStatus.bind(api);
          const reads = { started: 0, held: [] };
          window.__statusReads = reads;
          api.getStatus = () => new Promise((resolve) => {
            reads.started += 1;
            reads.held.push(() => resolve(realRead()));
          });
        }",
    );
    let started = || page.read::<u32>("() => window.__statusReads.started", ());

    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-panel").wait_visible(10_000);
    page.get_by_test_id("settings-tab-knowledgeGraph").click();
    poll(started).timeout(10_000).until(|count| *count > 0);
    // Counted from here on, because the tab may ask more than once as it opens.
    let at_start = started();

    // Three times 1,500 ms. The clock has rung each of them by the time this comes back.
    page.run_for(4_600);
    assert_eq!(started(), at_start);

    page.evaluate(
        "() => { for (const release of window.__statusReads.held.splice(0)) release(); }",
    );
    poll(|| {
        page.run_for(1_500);
        started()
    })
    .timeout(10_000)
    .to_be(at_start + 1);
}
