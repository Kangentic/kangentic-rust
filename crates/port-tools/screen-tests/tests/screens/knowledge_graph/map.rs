//! What a person does with the map: its regions and filters, its titles, the panel of a conversation, the camera, and a map that the
//! core has built anew.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{Graph, Setup, Title, answered, chat_row, number_after};
use crate::app::WINDOW_FLOOR;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, Text, pattern};
use crate::page::page_errors;
use crate::steps::set_timeout;

const CONVERSATION: &str = "what was conversation 0?";

/// Two blocks of twenty conversations far from each other, each a region. When one is hidden, the camera has a long way to go.
const TWO_BLOCKS: &str = "(map) => {
  map.nodes.forEach((node, index) => {
    const region = index < 20 ? 0 : 1;
    const start = region === 0 ? 0.12 : 0.55;
    node.clusters = { coarse: 0, balanced: region, fine: region };
    node.x = start + (index % 5) * 0.06;
    node.y = start + (Math.floor(index / 5) % 4) * 0.06;
    node.z = start + (index % 4) * 0.06;
  });
}";

/// A map with so many regions, whatever the detail. The conversations go into them in turn.
fn with_regions(conversations: u32, regions: u32) -> Setup {
    let split = "(map, count) => {
      const size = map.nodes.length / count;
      const regions = Array.from({ length: count }, (_, id) => ({ id, label: `topic ${id}`, x: 0.5, y: 0.5, z: 0.5, size }));
      for (const clustering of map.clusterings) clustering.regions = regions;
      map.nodes.forEach((node, index) => {
        const region = index % count;
        node.clusters = { coarse: region, balanced: region, fine: region };
      });
    }";
    changed(
        conversations,
        &format!("(map) => ({split})(map, {regions})"),
    )
}

/// A map that a function of JavaScript has changed.
fn changed(conversations: u32, change: &str) -> Setup {
    Setup {
        change_map: change.to_owned(),
        ..Setup::map(conversations)
    }
}

/// The name of a region on the map. It stays on the page when it is not drawn, and only its opacity says so.
fn region_label(graph: &Graph, region: u32) -> Locator {
    graph.page.locator(&format!(
        r#"[data-testid="knowledge-graph-cluster-label"][data-cluster="{region}"]"#
    ))
}

#[track_caller]
fn expect_drawn(label: &Locator) {
    expect(label).not().to_have_css("opacity", "0");
}

#[track_caller]
fn expect_not_drawn(label: &Locator) {
    expect(label).to_have_css("opacity", "0");
}

/// Whether each region is switched on in the list.
#[track_caller]
fn expect_all_regions(graph: &Graph, is_on: bool) {
    let rows = graph.part("region-row");
    for place in 0..rows.count() {
        expect(&rows.nth(place)).to_have_attribute("data-region-on", is_on.to_string());
    }
}

/// How often the page asked the core to build the map anew.
#[track_caller]
fn builds_asked_for(graph: &Graph) -> Value {
    graph
        .page
        .evaluate("() => window.__mockRefreshGraphCalls?.length ?? 0")
}

/// From now on the core answers with a map that a function of JavaScript has changed, and it says that there is news, as it does after
/// a build. The function gets the map and the argument.
#[track_caller]
fn push_map(graph: &Graph, change: &str, argument: impl Serialize) {
    let push = "(change, argument) => {
      const api = window.electronAPI.knowledgeGraph;
      const previous = api.graphSnapshot.bind(api);
      api.graphSnapshot = async (...asked) => {
        const snapshot = await previous(...asked);
        if (snapshot?.projection) change(snapshot.projection, argument);
        return snapshot;
      };
      window.__mockFireGraphChanged('project-1');
    }";
    graph.page.evaluate_with(
        &format!("(argument) => {{ ({push})({change}, argument); }}"),
        argument,
    );
}

/// The core lists the conversations from back to front. Each stays where it is on the map and keeps its neighbors. Its number stays
/// too, and `Conversation 3` becomes `Rebuilt 3`. So `Conversation` means that the page has not seen the new map yet, and another number
/// means that it went by the place in the list. With an even count no conversation keeps its place.
#[track_caller]
fn push_reversed(graph: &Graph) {
    push_map(
        graph,
        "(map) => {
          const last = map.nodes.length - 1;
          map.signature = 'sig-reshaped';
          map.nodes.reverse();
          for (const node of map.nodes) node.title = node.title.replace('Conversation', 'Rebuilt');
          for (const edge of map.edges) {
            edge.source = last - edge.source;
            edge.target = last - edge.target;
          }
          map.nodeNeighbors.reverse();
          for (const neighbor of map.nodeNeighbors.flat()) neighbor.index = last - neighbor.index;
        }",
        (),
    );
}

/// Whether this is the word and a number, such as `Rebuilt 3`.
fn is_numbered(title: &str, word: &str) -> bool {
    title
        .strip_prefix(word)
        .and_then(|rest| rest.strip_prefix(' '))
        .is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|letter| letter.is_ascii_digit())
        })
}

/// Waits until the new map is drawn, which it is when each title has the new word.
#[track_caller]
fn expect_all_titles(graph: &Graph, word: &str) {
    poll(|| {
        let titles = graph.title_texts();
        !titles.is_empty() && titles.iter().all(|title| is_numbered(title, word))
    })
    .to_be(true);
}

/// These words with a number at their end that is not the start of a longer one.
fn ending(words: &str) -> Text {
    pattern(&format!(r"{words}\b"), "")
}

/// The middle of a title, if it is drawn.
#[track_caller]
fn middle_of(graph: &Graph, text: &str) -> Option<(f64, f64)> {
    let titles = graph.titles();
    titles
        .iter()
        .find(|title| title.text == text)
        .map(Title::middle)
}

fn distance(from: (f64, f64), to: (f64, f64)) -> f64 {
    (to.0 - from.0).hypot(to.1 - from.1)
}

pub fn filters() {
    let graph = Setup::map(20).open();
    let since = graph.part("filter-since");
    let outcome = graph.part("filter-outcome");
    expect(&since).to_be_visible();
    expect(&outcome).to_be_visible();
    // Each choice is on screen in a short form, and has its full words for a screen reader.
    expect(&since.get_by_role(&Role::named("radio", "Last 30 days"))).to_have_text("30 days");
    expect(&outcome.get_by_role(&Role::named("radio", "Done"))).to_be_visible();
    let last_90_days = graph.part("filter-since-90d");
    last_90_days.click();
    expect(&last_90_days).to_have_attribute("aria-checked", "true");

    let cut_off = graph.page.evaluate(
        r#"() => ['since', 'outcome']
          .flatMap((row) => [...document.querySelectorAll(`[data-testid="knowledge-graph-filter-${row}"] [role="radio"]`)])
          .filter((choice) => {
            const end = choice.closest('[role="radiogroup"]').getBoundingClientRect().right;
            return choice.scrollWidth > choice.clientWidth + 1 || choice.getBoundingClientRect().right > end + 1;
          })
          .map((choice) => choice.textContent)"#,
    );
    assert_eq!(cut_off, json!([]));

    // The regions have a card of their own.
    let rows_in = |card: &str| {
        graph
            .part(card)
            .get_by_test_id("knowledge-graph-region-row")
    };
    expect(&rows_in("regions-card")).to_have_count(2);
    expect(&rows_in("filter-card")).to_have_count(0);
}

pub fn regions_and_filters() {
    set_timeout(45_000);
    let graph = Setup::map(20).open();
    let rows = graph.part("region-row");
    expect(&rows).to_have_count(2);
    expect(&rows.nth(0)).to_contain_text("terminal / pty");
    expect(&rows.nth(1)).to_contain_text("database / schema");
    // How many conversations it has.
    expect(&rows.nth(0)).to_contain_text("10");

    let radio = Role::of("radio");
    expect(&graph.part("filter-since").get_by_role(&radio))
        .to_have_texts(&["Any", "30 days", "90 days"]);
    expect(&graph.part("filter-outcome").get_by_role(&radio))
        .to_have_texts(&["Any", "Done", "Open"]);
    expect(&graph.part("filter-outcome-done")).to_be_enabled();
    expect(&graph.part("filter-outcome-active")).to_be_enabled();

    // Three choices under three make columns. One that is missing would move them by about 75 pixels, and a font by a few.
    let [since, outcome]: [Vec<f64>; 2] = graph.page.read(
        r#"() => ['since', 'outcome'].map((row) => (
          [...document.querySelectorAll(`[data-testid="knowledge-graph-filter-${row}"] [role="radio"]`)]
            .map((choice) => choice.getBoundingClientRect().left)
        ))"#,
        (),
    );
    assert_eq!(since.len(), 3);
    assert_eq!(outcome.len(), 3);
    for (above, below) in since.iter().zip(&outcome) {
        assert!((above - below).abs() <= 3.0, "{since:?} over {outcome:?}");
    }

    // So few regions are read at a glance, so there is no field to search them.
    expect(&rows).to_have_count(2);
    expect(&graph.part("region-filter")).to_have_count(0);
}

pub fn region_filter() {
    let graph = Setup::map(20).open();
    let first = region_label(&graph, 0);
    let second = region_label(&graph, 1);
    let row = graph.part("region-row").nth(1);
    expect_drawn(&first);
    expect_drawn(&second);

    // A name over the place where its conversations were would name nothing.
    row.click();
    expect_not_drawn(&second);
    expect_drawn(&first);

    row.click();
    expect_drawn(&second);
}

/// The summaries of tasks give the regions better names. The map stays the same one, so nothing is built and what was switched off
/// stays off.
pub fn renames_regions() {
    let graph = Setup::map(20).open();
    let first = region_label(&graph, 0);
    let second = region_label(&graph, 1);
    expect(&first).to_have_text("terminal / pty");
    graph.part("region-row").nth(1).click();
    expect_not_drawn(&second);

    push_map(
        &graph,
        "(map, names) => {
          for (const region of map.clusterings.flatMap((clustering) => clustering.regions)) {
            region.label = names[region.id] ?? region.label;
          }
        }",
        ["alt screen / wheel scroll", "schema migration / sqlite"],
    );
    expect(&first).to_have_text("alt screen / wheel scroll");
    expect(&graph.part("region-row").first()).to_contain_text("alt screen / wheel scroll");
    expect_not_drawn(&second);
    expect_drawn(&first);
    assert_eq!(builds_asked_for(&graph), 0);
}

/// A name stands in the middle of its region. With one conversation left that is the conversation itself, which has a title already.
pub fn thinned_region() {
    // Three conversations of the first region, and one of the second.
    let rows = [0, 1, 2, 15].map(|index| {
        let mut row = chat_row(index, 1.0);
        row["passage"] = Value::Null;
        row
    });
    let graph = Setup {
        answer: answered("Four conversations.", &rows, &[]),
        ..Setup::map(20)
    }
    .open();
    let kept = region_label(&graph, 0);
    let thinned = region_label(&graph, 1);
    expect_drawn(&kept);
    expect_drawn(&thinned);

    graph.ask("terminal");
    expect(&graph.part("chat-row")).to_have_count(4);
    expect_not_drawn(&thinned);
    expect_drawn(&kept);
}

pub fn regions_toggle() {
    set_timeout(45_000);
    let graph = Setup::map(20).open();
    let rows = graph.part("region-row");
    let controls = graph.part("controls");
    expect(&rows).to_have_count(2);
    expect_all_regions(&graph, true);
    expect(&graph.part("regions-toggle")).to_contain_text("Regions");
    expect(&controls).to_contain_text("2 of 2 shown");

    rows.nth(0).click();
    expect(&rows.nth(0)).to_have_attribute("data-region-on", "false");
    expect(&rows.nth(1)).to_have_attribute("data-region-on", "true");
    expect(&controls).to_contain_text("1 of 2 shown");
}

pub fn all_and_none() {
    let graph = Setup::map(20).open();
    let all = graph.part("regions-all");
    let none = graph.part("regions-none");
    // All are on already.
    expect(&all).to_be_disabled();

    none.click();
    expect_all_regions(&graph, false);
    expect(&none).to_be_disabled();

    all.click();
    expect_all_regions(&graph, true);
}

pub fn long_region_list() {
    let graph = with_regions(42, 14).open();
    let rows = graph.part("region-row");
    let field = graph.part("region-filter");
    let controls = graph.part("controls");
    expect(&rows).to_have_count(14);
    expect(&field).to_be_visible();

    // These are 1 and 10 to 13.
    field.fill("topic 1");
    expect(&rows).to_have_count(5);
    field.fill("topic 7");
    expect(&rows).to_have_count(1);
    expect(&rows.nth(0)).to_contain_text("topic 7");

    // The text narrows the list and not the map, and the buttons are for every region, also for those the text hides.
    expect(&controls).to_contain_text("14 of 14 shown");
    graph.part("regions-none").click();
    expect(&controls).to_contain_text("0 of 14 shown");
    graph.part("regions-all").click();
    expect(&controls).to_contain_text("14 of 14 shown");

    field.fill("nothing matches this");
    expect(&rows).to_have_count(0);
    expect(&graph.part("region-filter-empty")).to_be_visible();
    graph.part("region-filter-clear").click();
    expect(&rows).to_have_count(14);
}

/// The rows of the filters never go away, because another choice of projects would move the panel then. The card of the regions goes.
pub fn idle_filter_row() {
    let graph = changed(
        6,
        "(map) => {
          for (const clustering of map.clusterings) clustering.regions = [clustering.regions[0]];
          for (const node of map.nodes) {
            node.clusters = { coarse: 0, balanced: 0, fine: 0 };
            node.outcome = 'done';
          }
        }",
    )
    .open();
    expect(&graph.part("canvas")).to_be_visible();
    expect(&graph.part("regions-toggle")).to_have_count(0);

    expect(&graph.part("filter-outcome")).to_be_visible();
    expect(&graph.part("filter-outcome-any")).to_be_enabled();
    let done = graph.part("filter-outcome-done");
    expect(&done).to_be_disabled();
    expect(&done).to_have_accessible_description("Every task on this map is done");
    let open = graph.part("filter-outcome-active");
    expect(&open).to_be_disabled();
    expect(&open).to_have_accessible_description("No open tasks on this map");

    // The conversations are years old, so the time still makes a difference.
    expect(&graph.part("filter-since-30d")).to_be_enabled();
}

pub fn all_recent() {
    let graph = changed(
        6,
        "(map) => { for (const node of map.nodes) node.lastActivityMs = Date.now() - 60 * 60 * 1000; }",
    )
    .open();
    expect(&graph.part("filter-since")).to_be_visible();
    expect(&graph.part("filter-since-any")).to_be_enabled();
    for time in ["30d", "90d"] {
        let choice = graph.part(&format!("filter-since-{time}"));
        expect(&choice).to_be_disabled();
        expect(&choice).to_have_accessible_description("Nothing on this map is older than 30 days");
    }
}

/// All three ways to cut the map come with it, so a switch asks the core for nothing.
pub fn detail_control() {
    let graph = Setup::map(12).open();
    let detail = graph.part("granularity");
    let rows = graph.part("region-row");
    expect(&detail).to_be_visible();
    expect(&rows).to_have_count(2);

    detail.get_by_role(&Role::named("radio", "Fine")).click();
    expect(&rows).to_have_count(3);

    // One region needs no list. The card stays, because without this control nobody could leave Coarse again.
    detail.get_by_role(&Role::named("radio", "Coarse")).click();
    expect(&graph.part("region-list")).to_have_count(0);
    expect(&detail).to_be_visible();
    assert_eq!(builds_asked_for(&graph), 0);
}

/// A small index has the same few regions whatever the detail.
pub fn no_detail_control() {
    let graph = changed(
        12,
        "(map) => {
          const { regions } = map.clusterings.find((clustering) => clustering.granularity === 'balanced');
          for (const clustering of map.clusterings) clustering.regions = regions;
          for (const node of map.nodes) {
            const region = node.clusters.balanced;
            node.clusters = { coarse: region, balanced: region, fine: region };
          }
        }",
    )
    .open();
    expect(&graph.part("region-row")).to_have_count(2);
    expect(&graph.part("granularity")).to_have_count(0);
}

pub fn hand_tremor() {
    let graph = Setup::map(12).open();
    let title = graph.part("node-title").first();
    expect(&title).to_be_visible();
    // The title is there before the map puts it in its place, and the map moves once more when its panels are measured.
    graph.expect_titles();
    graph.expect_camera_at_rest();
    let (x, y) = title.bounding_box().middle();

    graph.page.mouse_move(x, y);
    graph.page.mouse_down();
    graph.page.mouse_move(x + 1.0, y + 1.0);
    graph.page.mouse_up();
    let detail = graph.part("detail");
    expect(&detail).to_be_visible();
    // Nor does it close again at once, as when the release is taken for a click on empty space.
    let watched = graph.watch_frames("detail");
    assert_eq!(watched.frames_with_match, watched.frames);
    expect(&detail).to_be_visible();

    // A drag moves the camera, and keeps what is selected.
    graph.page.mouse_move(x, y);
    graph.page.mouse_down();
    graph.page.mouse_move_in(x + 120.0, y + 90.0, 8);
    graph.page.mouse_up();
    expect(&detail).to_be_visible();
}

pub fn labels_apart() {
    set_timeout(45_000);
    let graph = Setup::map(60).open();
    graph.expect_titles();

    let titles = graph.titles();
    let is_over = |one: &Title, other: &Title| {
        one.x < other.x + other.width
            && other.x < one.x + one.width
            && one.y < other.y + other.height
            && other.y < one.y + one.height
    };
    let overlaps = titles
        .iter()
        .enumerate()
        .flat_map(|(place, one)| titles[place + 1..].iter().map(move |other| (one, other)))
        .filter(|(one, other)| is_over(one, other))
        .count();
    assert_eq!(overlaps, 0, "{titles:?}");

    // The camera shows all conversations, and their titles have to fit too, which are wider. One pixel is for rounding.
    let cut_off = graph.page.evaluate(
        r#"() => {
          const canvas = document.querySelector('[data-testid="knowledge-graph-canvas"]').getBoundingClientRect();
          const labels = '[data-testid="knowledge-graph-node-title"], [data-testid="knowledge-graph-cluster-label"]';
          return [...document.querySelectorAll(labels)]
            .filter((label) => Number(label.style.opacity || '0') > 0)
            .map((label) => label.getBoundingClientRect())
            .filter((box) => box.left < canvas.left - 1 || box.right > canvas.right + 1
              || box.top < canvas.top - 1 || box.bottom > canvas.bottom + 1)
            .length;
        }"#,
    );
    assert_eq!(cut_off, 0);
}

/// Several conversations can be about one task and have its title. Several labels with the same words would look like a fault.
pub fn distinct_titles() {
    let graph = changed(
        20,
        "(map) => { map.nodes.forEach((node, index) => { node.title = `Shared ${index % 3}`; }); }",
    )
    .open();
    graph.expect_titles();
    let titles = graph.title_texts();
    let distinct: BTreeSet<&String> = titles.iter().collect();
    assert_eq!(titles.len(), distinct.len(), "{titles:?}");
    assert!(titles.len() <= 3, "{titles:?}");
}

pub fn titles_off() {
    let graph = Setup::map(12).open();
    graph.expect_titles();
    let choices = graph.part("toggle-titles");
    choices.get_by_role(&Role::named("radio", "Hidden")).click();
    poll(|| graph.titles().len()).to_be(0_usize);
    choices.get_by_role(&Role::named("radio", "Titles")).click();
    graph.expect_titles();
}

pub fn closes() {
    let graph = Setup::default().open();
    let shown = graph.part("page");
    graph.page.get_by_test_id("app-rail-projects").click();
    shown.wait_hidden(5_000);

    graph.open();
    graph.page.press("Escape");
    shown.wait_hidden(5_000);

    graph.page.press("Control+Shift+A");
    shown.wait_visible(5_000);
    graph.page.press("Control+Shift+A");
    shown.wait_hidden(5_000);
}

/// One press closes one thing, and that is the one on top. A conversation that went away only with the graph would come back with it.
pub fn escape_closes_the_conversation() {
    let graph = Setup::with_conversation().open();
    let conversation = graph.page.get_by_test_id("conversation-window");
    graph.part("canvas").wait_visible(15_000);
    graph.open_conversation_from_chat();

    graph.page.press("Escape");
    expect(&conversation).to_have_count(0);
    expect(&graph.part("page")).to_be_visible();

    graph.page.press("Escape");
    graph.part("page").wait_hidden(5_000);
    graph.open();
    expect(&conversation).to_have_count(0);
}

/// The board has a layer for windows too, and it is behind the graph. A window there counts as visible, and nobody can see it. So this
/// looks at where the window is.
pub fn own_layer() {
    let graph = Setup::with_conversation().open();
    graph.part("canvas").wait_visible(15_000);
    graph.open_conversation_from_chat();
    let conversation_in = |layer: &str| {
        graph
            .page
            .locator(layer)
            .get_by_test_id("conversation-window")
    };
    expect(&conversation_in("#knowledge-graph-detail-layer-root")).to_have_count(1);
    expect(&conversation_in("#window-layer-root")).to_have_count(0);
}

/// The window of a task is on the board, so the graph has to go first.
pub fn open_task() {
    let graph = Setup::with_conversation().open();
    graph.open_conversation_from_chat();
    let page = &graph.page;
    expect(&page.get_by_test_id("conversation-title")).to_contain_text("Conversation 0");
    expect(&page.get_by_test_id("conversation-copy-markdown-button")).to_have_count(1);

    page.get_by_test_id("conversation-open-task-button").click();
    expect(&graph.part("page")).to_have_count(0);
    poll(|| graph.task_on_board()).to_be("task-0");
}

pub fn open_finished_task() {
    let mut setup = Setup::with_conversation();
    setup
        .after
        .push_str(include_str!("../seeds/knowledge_graph_finished_tasks.js"));
    let graph = setup.open();
    graph.open_conversation_from_chat();
    graph
        .page
        .get_by_test_id("conversation-open-task-button")
        .click();
    poll(|| graph.windows_in("window"))
        .until(|windows| windows.iter().any(|window| window == "task-detail:task-0"));
}

pub fn same_conversation_again() {
    let graph = Setup::with_conversation().open();
    graph.open_conversation_from_chat();
    // The window can lie over the row, where no mouse gets at it.
    graph
        .part("chat-row")
        .first()
        .dispatch_event("click", &json!({}));
    expect(&graph.page.get_by_test_id("conversation-window")).to_have_count(1);
}

pub fn only_spatial() {
    let graph = Setup::map(30).open();
    expect(&graph.part("canvas")).to_have_attribute("data-view-mode", "3d");
    expect(&graph.part("view-2d")).to_have_count(0);
    expect(&graph.part("view-3d")).to_have_count(0);
}

pub fn key_legend() {
    const BINDINGS: [(&str, &str); 5] = [
        ("move", "Fly Forward and Sideways"),
        ("up-and-down", "Fly Up and Down"),
        ("orbit", "Orbit the Map"),
        ("pan", "Pan the View"),
        ("zoom", "Zoom In and Out"),
    ];
    let graph = Setup::map(12).open();
    let legend = graph.part("camera-hint");
    let toggle = graph.part("camera-toggle");
    let tip = graph.part("camera-tip");
    let key = |name: &str| {
        let name = pattern(&format!("^{name}$"), "");
        legend.locator("kbd").having_text(name).first()
    };
    let binding = |id: &str| legend.locator(&format!(r#"[data-binding="{id}"]"#));
    expect(&legend).to_have_count(0);
    expect(&toggle).to_have_text("Controls");
    toggle.click();
    expect(&legend).to_be_visible();
    expect(&toggle).to_have_attribute("aria-expanded", "true");
    for name in ["W", "A", "S", "D", "Q", "E", "Drag", "Right Drag", "Scroll"] {
        expect(&key(name)).to_be_visible();
    }

    // The tip belongs to the page and not to the legend. Inside the map it would be cut off at its edge.
    expect(&tip).to_have_count(0);
    let (width, height) = graph.page.viewport_size();
    for (id, label) in BINDINGS {
        binding(id).hover();
        expect(&tip).timeout(3_000).to_have_text(label);
        let place = tip.bounding_box();
        assert!(place.x >= 0.0);
        assert!(place.y >= 0.0);
        assert!(place.right() <= width);
        assert!(place.bottom() <= height);
    }

    // A tip moves no key.
    let before = key("Scroll").bounding_box();
    binding("move").hover();
    let after = key("Scroll").bounding_box();
    assert!((after.x - before.x).abs() < 0.5);
    assert!((after.y - before.y).abs() < 0.5);

    // Who has no mouse reads the same words.
    let spoken = legend.text_content();
    for (_, label) in BINDINGS {
        assert!(spoken.contains(label), "{label} is not in {spoken:?}");
    }
    // Shift does nothing with the mouse here, so nothing may say that it does.
    expect(&legend.locator("kbd").having_text(pattern("Shift", ""))).to_have_count(0);

    // The keys lie as on a keyboard, with W above A, S and D.
    let [w, a, s, d] = ["W", "A", "S", "D"].map(|name| key(name).bounding_box());
    assert!(w.bottom() <= a.y + 1.0);
    assert!(a.x < s.x);
    assert!(s.x < d.x);
    let (middle, _) = w.middle();
    assert!(middle > a.x);
    assert!(middle < d.right());

    // Keys are beside keys, and the ways to use the mouse beside each other.
    let [q, drag, right_drag, scroll] =
        ["Q", "Drag", "Right Drag", "Scroll"].map(|name| key(name).bounding_box());
    assert!((q.x - d.x).abs() < (q.x - scroll.x).abs());
    assert!(drag.x < right_drag.x);
    assert!(right_drag.x < scroll.x);

    // The toolbar is at the bottom in the middle of the map, and the legend opens above it.
    let canvas = graph.part("canvas").bounding_box();
    let toolbar = graph.part("camera-controls").bounding_box();
    let opened = legend.bounding_box();
    assert!((toolbar.middle().0 - canvas.middle().0).abs() < canvas.width * 0.05);
    assert!(toolbar.y > canvas.middle().1);
    assert!(opened.bottom() <= toolbar.y);

    // One press closes one thing.
    graph.page.press("Escape");
    expect(&tip).to_have_count(0);
    expect(&legend).to_be_visible();
    graph.page.press("Escape");
    expect(&legend).to_have_count(0);
    expect(&graph.part("page")).to_be_visible();
}

pub fn rebuild_keeps_the_selection() {
    let graph = Setup::map(30).open();
    let title = graph.part("detail-title");
    let start = graph.select_conversation();
    // The nearest neighbor of each conversation is the next one.
    let next = (start + 1) % 30;
    graph.part("neighbor").first().click();
    expect(&title).to_have_text(format!("Conversation {next}"));

    push_reversed(&graph);
    expect(&title).to_have_text(format!("Rebuilt {next}"));
    let back = graph.part("detail-back");
    expect(&back).to_contain_text(ending(&format!("Rebuilt {start}")));
    back.click();
    expect(&title).to_have_text(format!("Rebuilt {start}"));
}

pub fn rebuild_keeps_the_neighborhood() {
    let graph = Setup::map(30).open();
    let index = graph.select_conversation();
    graph.part("explore-from").click();
    let chip = graph.part("explore-chip");
    expect(&chip).to_contain_text(ending(&format!("Conversation {index}")));

    push_reversed(&graph);
    expect(&chip).to_contain_text(ending(&format!("Rebuilt {index}")));
}

pub fn conversation_gone() {
    let graph = Setup::map(30).open();
    let index = graph.select_conversation();
    let detail = graph.part("detail");
    expect(&detail).to_be_visible();

    // Another conversation has its place in the list now.
    push_map(
        &graph,
        "(map, index) => {
          map.signature = 'sig-reshaped';
          Object.assign(map.nodes[index], { docKey: 'conversation::doc-replacement', title: 'Replacement' });
        }",
        index,
    );
    expect(&detail).to_have_count(0);
    expect(&graph.part("page")).to_be_visible();
}

/// The card under the mouse is that of a conversation by its place in the list, and a smaller map has no such place any more.
pub fn smaller_map() {
    let graph = Setup::map(30).open();
    let canvas = graph.part("canvas");
    let card = graph.part("hover-card");
    expect(&canvas).to_have_attribute("data-drawn-count", "30");
    graph.expect_titles();
    graph.expect_camera_at_rest();

    // The last one of the list. When the mouse finds the one beside it, that is not one of the first two either.
    let number = |title: &Title| number_after("Conversation", &title.text);
    let title = graph
        .free_titles()
        .into_iter()
        .filter(|title| number(title) >= Some(2))
        .max_by_key(number)
        .expect("a conversation after the first two is drawn clear of the panels");
    let (x, y) = title.aim();
    graph.page.mouse_move(x, y);
    expect(&card).to_be_visible();
    let hovered =
        number_after("Conversation", &card.inner_text()).expect("the card names a conversation");
    assert!(hovered >= 2);

    // The mouse rests while the map loses this conversation and all after it.
    push_map(
        &graph,
        "(map, count) => {
          map.signature = 'sig-rebuilt';
          map.nodes = map.nodes.slice(0, count);
          map.edges = map.edges.filter(({ source, target }) => source < count && target < count);
          map.nodeNeighbors = map.nodeNeighbors.slice(0, count).map((list) => list.filter(({ index }) => index < count));
        }",
        hovered,
    );
    expect(&canvas).to_have_attribute("data-drawn-count", hovered.to_string());
    expect(&graph.part("page")).to_be_visible();
    expect(&canvas).to_be_visible();
    expect(&card).to_have_count(0);
    assert_eq!(page_errors(), Vec::<String>::new());
}

pub fn rebuild_clears_the_hover() {
    let graph = Setup::map(30).open();
    let card = graph.part("hover-card");
    expect(&graph.part("canvas")).to_have_attribute("data-drawn-count", "30");
    graph.expect_titles();
    graph.expect_camera_at_rest();
    let titles = graph.free_titles();
    let (x, y) = titles
        .first()
        .expect("a title is drawn clear of the panels")
        .aim();
    graph.page.mouse_move(x, y);
    expect(&card).to_be_visible();
    let hovered = present(
        number_after("Conversation", &card.inner_text()),
        "number of the conversation on the card",
    );

    push_reversed(&graph);
    expect_all_titles(&graph, "Rebuilt");

    // The mouse has not moved. In its place in the list is another conversation now, and no frame may show the card of that one.
    let seen: Vec<String> = graph.page.read(
        r#"async (frames) => {
          const texts = [];
          for (let frame = 0; frame < frames; frame += 1) {
            await new Promise((resolve) => requestAnimationFrame(() => resolve(null)));
            texts.push(document.querySelector('[data-testid="knowledge-graph-hover-card"]')?.textContent ?? '');
          }
          return texts;
        }"#,
        20,
    );
    let in_its_place = format!("Rebuilt {}", 29 - hovered);
    let before = format!("Conversation {hovered}");
    let is_wrong = |text: &String| text.contains(&in_its_place) || text.contains(&before);
    assert!(!seen.iter().any(is_wrong), "{seen:?}");
    assert!(seen.iter().all(String::is_empty), "{seen:?}");

    // The next move finds the same conversation, because it is still drawn there.
    graph.page.mouse_move(x + 1.0, y);
    expect(&card).to_contain_text(format!("Rebuilt {hovered}"));
}

/// A drag turns the map about the selected conversation, which stays where it is on screen. When a new map has it in another place, the
/// drag has to turn about that. Here it changes places with a partner, so the partner is where the map turned before and has to swing.
/// The others change places among themselves, so the map is as large as before and all of it stays in view.
pub fn orbit_after_a_rebuild() {
    let graph = Setup::map(12).open();
    let selected = graph.select_conversation();
    graph.expect_camera_at_rest();
    let name = format!("Conversation {selected}");
    let before = middle_of(&graph, &name).expect("the selected conversation has a title");

    // The one that is highest above or deepest below it. The map turns sideways, and from here that moves those the most.
    let canvas = graph.part("canvas").bounding_box();
    let margin = canvas.width * 0.2;
    let mut others = graph.titles();
    others.retain(|title| {
        title.text != name
            && title.x > canvas.x + margin
            && title.x + title.width < canvas.right() - margin
    });
    let rise = |title: &Title| (title.middle().1 - before.1).abs();
    others.sort_by(|one, other| rise(other).total_cmp(&rise(one)));
    let partner = others
        .first()
        .and_then(|title| number_after("Conversation", &title.text))
        .expect("a second conversation is drawn");

    push_map(
        &graph,
        "(map, [first, second]) => {
          const places = map.nodes.map(({ x, y, z }) => ({ x, y, z }));
          const others = [...places.keys()].filter((index) => index !== first && index !== second);
          const move = (index, to) => { Object.assign(map.nodes[index], places[to]); };
          map.signature = 'sig-permuted';
          for (const node of map.nodes) node.title = node.title.replace('Conversation', 'Moved');
          move(first, second);
          move(second, first);
          others.forEach((index, turn) => { move(index, others[(turn + 1) % others.length]); });
        }",
        [selected, partner],
    );
    let selected = format!("Moved {selected}");
    let partner = format!("Moved {partner}");
    expect(&graph.part("detail-title")).to_have_text(&selected);
    poll(|| middle_of(&graph, &selected).is_some()).to_be(true);
    graph.expect_camera_at_rest();
    let selected_before = middle_of(&graph, &selected).expect("it was drawn just now");
    let partner_before = middle_of(&graph, &partner).expect("the partner is drawn on the new map");
    assert!(distance(before, selected_before) > 60.0);

    let (x, _) = canvas.middle();
    let y = canvas.y + canvas.height * 0.35;
    graph.page.mouse_move(x, y);
    graph.page.mouse_down();
    graph.page.mouse_move_in(x + 60.0, y, 10);
    graph.page.mouse_up();
    graph.expect_camera_at_rest();

    let selected_after = middle_of(&graph, &selected).expect("it is drawn after the drag");
    let partner_after = middle_of(&graph, &partner).expect("the partner is drawn after the drag");
    let selected_way = distance(selected_before, selected_after);
    let partner_way = distance(partner_before, partner_after);
    assert!(selected_way < 4.0, "it moved by {selected_way}");
    // Else the camera has not moved at all.
    assert!(partner_way > 40.0, "the partner moved by {partner_way}");
    assert!(selected_way < partner_way * 0.1);
}

pub fn rebuild_retitles() {
    let graph = Setup::map(30).open();
    graph.expect_titles();
    let titles = graph.title_texts();
    let are_old = titles
        .iter()
        .all(|title| is_numbered(title, "Conversation"));
    assert!(are_old, "{titles:?}");

    push_map(
        &graph,
        "(map) => {
          map.signature = 'sig-rebuilt';
          map.nodes.forEach((node, index) => { node.title = `Renamed ${index}`; });
        }",
        (),
    );
    expect_all_titles(&graph, "Renamed");
}

/// A map with an answer about its fourth conversation.
fn with_answer() -> Setup {
    let rows = [chat_row(3, 1.0)];
    Setup {
        answer: answered("#103 fixed it.", &rows, &rows),
        ..Setup::map(12)
    }
}

/// Asks, and waits until the panel with the chat has slid in. Something inside it moves for as long as it loads, so only the panel's own
/// animations count.
#[track_caller]
fn open_chat(graph: &Graph) {
    graph.ask("what fixed the relay?");
    expect(&graph.part("chat")).to_be_visible();
    graph.page.wait_for_function(
        r#"() => {
          const panel = document.querySelector('[data-graph-chrome="right"]');
          return panel !== null && panel.getAnimations().every((animation) => animation.playState === 'finished');
        }"#,
        (),
        15_000,
    );
}

/// What stands at the `left` or the `right` side of the map.
fn side(graph: &Graph, side: &str) -> Locator {
    graph
        .page
        .locator(&format!(r#"[data-graph-chrome="{side}"]"#))
}

pub fn toolbar_beside_the_chat() {
    let graph = with_answer().open();
    let toolbar = graph.part("camera-controls");
    let before = toolbar.bounding_box();
    open_chat(&graph);
    let after = toolbar.bounding_box();
    assert!((after.x - before.x).abs() < 1.0);
}

/// There are about 200 pixels between the panels, so the word on the button gives way. It stays as its name.
pub fn toolbar_at_the_floor() {
    let graph = with_answer().launch();
    let (width, height) = WINDOW_FLOOR;
    graph.page.set_viewport_size(width, height);
    graph.open();
    open_chat(&graph);
    let toolbar = graph.part("camera-controls").bounding_box();
    let chat = side(&graph, "right").bounding_box();
    let controls = side(&graph, "left").bounding_box();
    assert!(toolbar.right() <= chat.x);
    assert!(toolbar.x >= controls.right());
    expect(&graph.part("camera-toggle")).to_have_accessible_name("Controls");
}

/// The toolbar as it is drawn, and the half of its width that its style counts with to stay clear of the panels.
#[derive(Debug, Deserialize)]
struct Toolbar {
    width: f64,
    half: Option<f64>,
}

impl Toolbar {
    #[track_caller]
    fn read(graph: &Graph) -> Self {
        // Both in one look, so that they are of the same frame.
        let toolbar = graph.part("camera-controls").evaluate(
            r"(toolbar) => {
              const half = /100%\s*-\s*([\d.]+)px/.exec(toolbar.getAttribute('style') ?? '');
              return { width: toolbar.offsetWidth, half: half ? Number(half[1]) : null };
            }",
        );
        serde_json::from_value(toolbar).expect("a toolbar")
    }

    fn agrees(&self) -> bool {
        self.half
            .is_some_and(|half| (half - self.width / 2.0).abs() <= 1.0)
    }
}

pub fn toolbar_width() {
    let graph = Setup::map(12).open();
    let label = graph.part("camera-toggle").locator("span");
    let agrees = || Toolbar::read(&graph).agrees();
    // With a panel there its width would be in the style too.
    expect(&side(&graph, "right")).to_have_count(0);

    expect(&label).to_be_visible();
    poll(agrees).to_be(true);
    let wide = Toolbar::read(&graph);

    // The map is less than 1100 pixels wide now, and the word goes.
    graph.page.set_viewport_size(1000, 800);
    expect(&label).to_be_hidden();
    poll(agrees).to_be(true);
    let narrow = Toolbar::read(&graph);
    assert!(
        narrow.width < wide.width - 20.0,
        "{narrow:?} after {wide:?}"
    );
    let half = |toolbar: &Toolbar| toolbar.half.expect("it agreed just now");
    assert!(half(&narrow) < half(&wide) - 10.0);

    graph.page.set_viewport_size(1600, 1000);
    expect(&label).to_be_visible();
    poll(agrees).to_be(true);
    assert!((Toolbar::read(&graph).width - wide.width).abs() <= 1.0);
}

/// The button is always on screen, because a person can turn the map until nothing of it is left to see.
pub fn reset_is_there() {
    let graph = Setup::map(30).open();
    let reset = graph.part("reset-view");
    expect(&reset).to_be_visible();
    graph.part("canvas").hover();
    graph.page.mouse_wheel(0.0, -300.0);
    reset.click();
    expect(&reset).to_be_visible();
    expect(&graph.part("body")).to_be_visible();
}

/// Waits until the camera has put the map somewhere, and gives back the middle between the ends of its titles.
#[track_caller]
fn settled_middle(graph: &Graph) -> f64 {
    let mut previous: Option<f64> = None;
    let (middle, _) = poll(|| {
        let titles = graph.titles();
        let left = titles.iter().map(|title| title.x).reduce(f64::min);
        let right = titles
            .iter()
            .map(|title| title.x + title.width)
            .reduce(f64::max);
        let current = left.zip(right).map(|(left, right)| (left + right) / 2.0);
        let drift = current.zip(previous).map(|(now, then)| (now - then).abs());
        previous = current;
        (current, drift)
    })
    .timeout(10_000)
    .until(|(_, drift)| drift.is_some_and(|drift| drift < 1.0));
    middle.expect("two looks in a row found titles")
}

pub fn reset_clears_the_selection() {
    let graph = Setup::map(30).open();
    let reset = graph.part("reset-view");
    reset.click();
    let home = settled_middle(&graph);

    graph.select_conversation();
    reset.click();
    expect(&graph.part("detail")).to_have_count(0);
    // With the closed panel still counted, the map would be about 150 pixels beside its place.
    assert!((settled_middle(&graph) - home).abs() < 40.0);
}

/// With a chat open, the panel of the conversation is the way back to it, so only the camera moves.
pub fn reset_keeps_the_selection() {
    let graph = Setup::with_conversation().open();
    graph.ask(CONVERSATION);
    expect(&graph.part("chat-row")).to_have_count(1);
    let index = graph.select_conversation();
    graph.part("reset-view").click();
    expect(&graph.part("detail-title")).to_have_text(format!("Conversation {index}"));
    expect(&graph.part("detail-back")).to_contain_text("the chat");
}

/// Nearly all would have the same percentage, so it would tell nothing. The order does, and the exact number is in the tip.
pub fn closest_conversations() {
    let graph = Setup::with_conversation().open();
    graph.select_conversation();
    let neighbor = graph.part("neighbor").first();
    let detail = graph.part("detail");
    expect(&neighbor).to_be_visible();
    expect(&neighbor).not().to_contain_text("%");
    expect(&neighbor).to_have_accessible_description(pattern(r"Cosine similarity 0\.\d+", ""));
    expect(&detail).not().to_contain_text("Strongest first");
    expect(&detail).not().to_contain_text("read off the map");
    // All of them, and not only those the map has a line to.
    expect(&graph.part("neighbor")).to_have_count(3);
}

pub fn explores_a_neighborhood() {
    let graph = Setup::with_conversation().open();
    let index = graph.select_conversation();
    let explore = graph.part("explore-from");
    expect(&explore).to_be_enabled();
    explore.click();

    let chip = graph.part("explore-chip");
    expect(&chip).to_be_visible();
    expect(&chip).to_contain_text(ending(&format!("Conversation {index}")));
    graph.part("explore-clear").click();
    expect(&chip).to_have_count(0);
}

pub fn back_to_the_chat() {
    let graph = Setup::with_conversation().open();
    let rows = graph.part("chat-row");
    graph.ask(CONVERSATION);
    expect(&rows).to_have_count(1);
    graph.select_conversation();

    let back = graph.part("detail-back");
    expect(&back).to_contain_text("the chat");
    back.click();
    expect(&rows).to_have_count(1);
    expect(&graph.part("detail")).to_have_count(0);
}

/// The panel of a conversation takes the place of the chat, and its box goes away with it. What was typed there belongs to the chat.
pub fn typed_follow_up() {
    let graph = Setup::with_conversation().open();
    let rows = graph.part("chat-row");
    let chat = graph.part("chat");
    let input = graph.part("chat-input");
    let typed = "and which of those cost the most?";
    let kept = || {
        graph
            .page
            .evaluate("() => window.__zustandStores.knowledgeGraph.getState().followUpDraft")
    };
    graph.ask(CONVERSATION);
    expect(&rows).to_have_count(1);
    input.fill(typed);
    assert_eq!(kept(), typed);

    graph.select_conversation();
    expect(&chat).to_have_count(0);
    expect(&input).to_have_count(0);
    assert_eq!(kept(), typed);

    graph.part("detail-back").click();
    expect(&input).to_be_visible();
    expect(&input).to_have_value(typed);

    // The next chat starts with an empty box.
    graph.part("chat-end").click();
    expect(&chat).to_have_count(0);
    graph.ask(CONVERSATION);
    expect(&rows).to_have_count(1);
    expect(&input).to_have_value("");
    assert_eq!(kept(), "");
}

pub fn back_along_the_trail() {
    let graph = Setup::with_conversation().open();
    let start = graph.select_conversation();
    // The nearest neighbor of each conversation is the next one.
    let after = |steps: u32| format!("Conversation {}", (start + steps) % 30);
    let title = graph.part("detail-title");
    let back = graph.part("detail-back");
    let nearest = graph.part("neighbor").first();
    nearest.click();
    expect(&title).to_have_text(after(1));
    nearest.click();
    expect(&title).to_have_text(after(2));

    // Each click goes back by one, and says to where.
    for steps in [1, 0] {
        expect(&back).to_contain_text(ending(&after(steps)));
        back.click();
        expect(&title).to_have_text(after(steps));
    }
    expect(&back).to_have_count(0);
}

pub fn escape_closes_the_index() {
    let graph = Setup::map(20).open();
    let index = graph.part("index-panel");
    graph.part("index-toggle").click();
    expect(&index).to_be_visible();

    graph.page.press("Escape");
    expect(&index).to_have_count(0);
    expect(&graph.part("page")).to_be_visible();
    // The next press is for the graph.
    graph.page.press("Escape");
    graph.part("page").wait_hidden(5_000);
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Panel {
    /// How many pixels of the panel and of its list of regions are out of sight.
    panel_hidden: f64,
    list_hidden: f64,
    list_height: f64,
    is_index_inside: bool,
}

pub fn region_list_scrolls() {
    // High enough for all cards, and too low for all fourteen regions.
    let graph = with_regions(42, 14).launch();
    graph.page.set_viewport_size(1280, 860);
    graph.open();
    expect(&graph.part("region-row")).to_have_count(14);
    let panel: Panel = graph.page.read(
        r#"() => {
          const [panel, list, index] = ['controls', 'region-list', 'index-toggle']
            .map((id) => document.querySelector(`[data-testid="knowledge-graph-${id}"]`));
          const around = panel.getBoundingClientRect();
          const inner = index.getBoundingClientRect();
          return {
            panelHidden: panel.scrollHeight - panel.clientHeight,
            listHidden: list.scrollHeight - list.clientHeight,
            listHeight: list.clientHeight,
            isIndexInside: inner.top >= around.top && inner.bottom <= around.bottom + 1,
          };
        }"#,
        (),
    );
    assert!(panel.panel_hidden <= 1.0, "{panel:?}");
    assert!(panel.list_hidden > 0.0, "{panel:?}");
    // About three regions.
    assert!(panel.list_height >= 60.0, "{panel:?}");
    assert!(panel.is_index_inside, "{panel:?}");
}

/// Whether there is more in the panel than fits.
#[track_caller]
fn has_to_scroll(panel: &Locator) -> Value {
    panel.evaluate("(panel) => panel.scrollHeight > panel.clientHeight")
}

/// In the smallest window the cards do not fit even without their regions. The Index opens outside of the panel, which would cut it off.
pub fn panel_at_the_floor() {
    let graph = Setup::map(20).launch();
    let (width, height) = WINDOW_FLOOR;
    graph.page.set_viewport_size(width, height);
    graph.open();
    let controls = graph.part("controls");
    assert_eq!(has_to_scroll(&controls), true);
    let body = graph.part("body").bounding_box();
    assert!(controls.bounding_box().bottom() <= body.bottom() + 1.0);

    let toggle = graph.part("index-toggle");
    toggle.scroll_into_view();
    toggle.click();
    let index = graph.part("index-panel").bounding_box();
    assert!(index.y >= 0.0);
    assert!(index.bottom() <= f64::from(height));
}

/// Whether the Index is within the column of the left panel, and level with its header unless it would run out of the column there.
/// Nothing when it is closed.
#[track_caller]
fn place_of_index(graph: &Graph) -> Value {
    graph.page.evaluate(
        r#"() => {
          const index = document.querySelector('[data-testid="knowledge-graph-index-panel"]')?.getBoundingClientRect();
          if (!index) return null;
          const header = document.querySelector('[data-testid="knowledge-graph-index-toggle"]').getBoundingClientRect();
          const column = document.querySelector('[data-graph-chrome="left"]').getBoundingClientRect();
          const top = Math.max(column.top, Math.min(header.top, column.bottom - index.height));
          return {
            withinTop: index.top >= column.top - 0.5,
            withinBottom: index.bottom <= column.bottom + 0.5,
            placed: Math.abs(index.top - top) <= 1,
          };
        }"#,
    )
}

/// Forty regions push the Index to the foot of the window. Beside its header it would run out of the window there.
pub fn flyout_stays_on_screen() {
    for size in [(1440, 800), WINDOW_FLOOR] {
        let graph = Setup {
            has_summaries: true,
            has_code: true,
            ..with_regions(80, 40)
        }
        .launch();
        let (width, height) = size;
        graph.page.set_viewport_size(width, height);
        graph.open();
        expect(&graph.part("region-row")).to_have_count(40);
        let toggle = graph.part("index-toggle");
        toggle.scroll_into_view();
        toggle.click();
        // It is on the page and hidden until it has its place.
        let index = graph.part("index-panel");
        expect(&index).to_be_visible();
        poll(|| place_of_index(&graph))
            .to_be(json!({ "withinTop": true, "withinBottom": true, "placed": true }));

        // Its end can be reached, also where the window is too low for all of it.
        let settings = graph.part("index-settings");
        settings.scroll_into_view();
        expect(&settings).to_be_in_viewport();
        expect(&index).to_be_visible();

        if size == WINDOW_FLOOR {
            // The panel scrolls here. The Index goes along with its header, and closes when that is out of sight.
            let controls = graph.part("controls");
            assert_eq!(has_to_scroll(&controls), true);
            controls.evaluate("(panel) => { panel.scrollTop -= 4; }");
            poll(|| place_of_index(&graph)).until(|place| place["placed"] == true);
            controls.evaluate("(panel) => { panel.scrollTop = 0; }");
            expect(&index).to_have_count(0);
        }
    }
}

/// Clicks on a region of the list, if one is given, and counts in how many of the next frames the camera moves. It moves in a frame
/// when a title is drawn somewhere else than in the frame before. Titles that come or go do not count.
#[track_caller]
fn moving_frames(graph: &Graph, region: Option<usize>, frames: u32) -> u32 {
    graph.page.read(
        r#"async ({ region, frames }) => {
          const look = () => new Map([...document.querySelectorAll('[data-testid="knowledge-graph-node-title"]')]
            .filter((title) => Number(title.style.opacity || '0') > 0)
            .map((title) => {
              const { left, top } = title.getBoundingClientRect();
              return [title.textContent ?? '', `${Math.round(left)},${Math.round(top)}`];
            }));
          if (region !== null) document.querySelectorAll('[data-testid="knowledge-graph-region-row"]')[region]?.click();
          let last = look();
          let moving = 0;
          for (let frame = 0; frame < frames; frame += 1) {
            await new Promise((resolve) => requestAnimationFrame(() => resolve(null)));
            const now = look();
            if ([...now].some(([text, place]) => last.has(text) && last.get(text) !== place)) moving += 1;
            last = now;
          }
          return moving;
        }"#,
        json!({ "region": region, "frames": frames }),
    )
}

#[track_caller]
fn expect_no_moving_frames(graph: &Graph) {
    poll(|| moving_frames(graph, None, 12))
        .timeout(10_000)
        .to_be(0_u32);
}

pub fn flies_back() {
    let graph = changed(40, TWO_BLOCKS).open();
    let titles = graph.part("node-title");
    poll(|| titles.count()).until(|count| *count > 0);
    expect_no_moving_frames(&graph);
    // One block goes, and comes back. Both times the camera flies.
    for _ in 0..2 {
        let moving = moving_frames(&graph, Some(1), 45);
        assert!(moving >= 5, "the camera moved in {moving} frames");
        expect_no_moving_frames(&graph);
    }

    // Another size of the window is followed at once. A window that is dragged changes in each frame, and a flight would never end.
    graph.page.set_viewport_size(1200, 760);
    let places: u32 = graph.page.read(
        r#"async () => {
          const seen = new Set();
          for (let frame = 0; frame < 20; frame += 1) {
            await new Promise((resolve) => requestAnimationFrame(() => resolve(null)));
            const titles = [...document.querySelectorAll('[data-testid="knowledge-graph-node-title"]')]
              .filter((title) => Number(title.style.opacity || '0') > 0)
              .map((title) => title.getBoundingClientRect());
            seen.add(titles.map(({ left, top }) => `${Math.round(left)},${Math.round(top)}`).join('|'));
          }
          return seen.size;
        }"#,
        (),
    );
    assert!(places <= 2, "the titles were in {places} places");
}
