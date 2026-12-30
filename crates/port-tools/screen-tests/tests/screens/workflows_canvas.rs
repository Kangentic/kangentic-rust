//! The canvas of a workflow: its cards and the links between them, what a selection shows, the page before there is a workflow, and the
//! shortcut that opens the page. Without these tests a user can no longer see what waits for what, or loses the way there and back.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use crate::app::computed_color;
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::values::matches;
use crate::workflow_seed::{PROJECT, WorkflowSeed, canvas_card, links, planned, planned_link};
use crate::workflows_page::{close_workflows_page, open_workflow_on_page, open_workflows_page};

pub const FILE: File = File::free(&[
    (
        "Workflows canvas > a project with no workflows shows the empty state",
        no_workflows,
    ),
    (
        "Workflows canvas > draws a workflow's cards and the links between them",
        cards_and_links,
    ),
    (
        "Workflows canvas > once a task is on another board, every card names its project",
        projects_on_cards,
    ),
    (
        "Workflows canvas > once a task is on another board, the inspector names that board above the task's title",
        project_in_inspector,
    ),
    (
        "Workflows canvas > a selected task's links: what feeds it, what it feeds, flowing, and every other link faded",
        links_of_selected,
    ),
    (
        "Workflows canvas > a fit leaves a margin between the cards and the canvas edge",
        fit_margin,
    ),
    (
        "Workflows canvas > the canvas keeps the app's surface under a dark OS and a light one, in a dark theme and a light one",
        surface_in_each_theme,
    ),
    (
        "Workflows canvas > a click selects a card, and a click on empty canvas or Escape clears it",
        selection,
    ),
    (
        "Workflows canvas > a started task's card follows the board when an agent renames it",
        renamed_by_agent,
    ),
    (
        "Workflows canvas > Mod+Shift+L opens the Workflows page on its last view, and on the page goes to its list",
        shortcut,
    ),
]);

const KEYS: [&str; 3] = ["task-1", "task-2", "task-3"];
const OTHER_PROJECT: &str = "project-mobile";

/// In this width the pane of the agent stands beside the canvas. In a smaller one it lies over the cards.
const SIZE: (u32, u32) = (1440, 900);

#[track_caller]
fn launch(workflows: Vec<Value>) -> Page {
    let seed = WorkflowSeed {
        project: json!({ "name": "workflows-canvas" }),
        other_projects: vec![json!({ "id": OTHER_PROJECT, "name": "workflows-mobile" })],
        workflows,
        size: Some(SIZE),
        ..WorkflowSeed::default()
    };
    seed.launch()
}

/// A workflow that has not started: three tasks in a chain, the last one on the board of `last_project`.
#[track_caller]
fn launch_chain(last_project: Option<&str>) -> Page {
    let mut last = planned("task-3", "Budgets in board_summary");
    last["project_id"] = json!(last_project);
    launch(vec![json!({
        "id": "wf-usage", "title": "Usage budgets", "state": "draft",
        "draft": {
            "tasks": [
                planned("task-1", "Budget table and repository"),
                planned("task-2", "Budget checks on spawn"),
                last,
            ],
            "links": [planned_link("task-1", "task-2"), planned_link("task-2", "task-3")],
        },
    })])
}

fn cards(page: &Page) -> Locator {
    page.get_by_test_id("workflow-canvas-card")
}

fn selected_card(page: &Page) -> Locator {
    page.locator(r#"[data-testid="workflow-canvas-card"][data-selected="true"]"#)
}

#[track_caller]
fn expect_selected(page: &Page, key: &str, is_selected: bool) {
    let state = if is_selected { "true" } else { "false" };
    expect(&canvas_card(page, key)).to_have_attribute("data-selected", state);
}

/// Where the links of a card arrive (`left`) or leave (`right`). The canvas also makes the whole card a target, which is no port.
fn port(page: &Page, key: &str, side: &str) -> Locator {
    page.locator(&format!(
        r#".react-flow__node[data-id="{key}"] .react-flow__handle-{side}:not([data-handleid="card"])"#
    ))
}

/// Both ports stand at the middle of the title row, 49 pixels down. This reads what the card says, and measures nothing.
#[track_caller]
fn expect_ports_at_title(page: &Page, key: &str) {
    for side in ["left", "right"] {
        expect(&port(page, key, side))
            .to_have_attribute("style", pattern(r"(^|;)\s*top:\s*49px", ""));
    }
}

/// A color of the theme, as the page computes it.
#[track_caller]
fn color(page: &Page, name: &str) -> String {
    let color = computed_color(page, &format!("var(--color-{name})"));
    color.as_str().expect("a style is a text").to_owned()
}

/// Near the corner of the canvas there is no card.
#[track_caller]
fn click_empty_canvas(page: &Page) {
    page.locator(".react-flow__pane").click_with(Click {
        position: Some((8.0, 8.0)),
        ..Click::default()
    });
}

fn no_workflows() {
    let page = launch(Vec::new());
    open_workflows_page(&page);
    let empty = page.get_by_test_id("workflows-empty");
    expect(&empty).to_be_visible();
    expect(&empty).to_contain_text("No workflows");
    expect(&page.get_by_test_id("workflows-empty-line"))
        .to_have_text("Linked tasks that run through your board on their own.");
    expect(&page.get_by_test_id("workflows-create-first"))
        .to_have_text("Create your first workflow");
    expect(&page.get_by_test_id("workflows-empty-hint"))
        .to_have_text("Or right-click a task and choose New workflow.");
    expect(&page.get_by_test_id("app-rail-workflows-mark")).to_have_attribute("data-tone", "quiet");

    // The drawing: four linked cards, in the colors of the theme.
    let drawing = page.get_by_test_id("workflows-empty-illustration");
    expect(&drawing).to_be_visible();
    expect(&drawing).to_have_attribute("aria-hidden", "true");
    let states = drawing
        .locator("[data-illustration-card]")
        .evaluate_all("(all) => all.map((one) => one.getAttribute('data-illustration-card'))");
    assert_eq!(states, json!(["done", "running", "running", "waiting"]));
    let link = |state| drawing.locator(&format!(r#"[data-illustration-link="{state}"]"#));
    let frame = |state| {
        drawing.locator(&format!(
            r#"[data-illustration-card="{state}"] [data-illustration-frame]"#
        ))
    };
    expect(&link("satisfied")).to_have_count(2);
    expect(&link("pending")).to_have_count(2);
    let active = color(&page, "active");
    expect(&frame("done")).to_have_css("stroke", &active);
    expect(&link("satisfied").first()).to_have_css("stroke", &active);
    expect(&frame("waiting")).to_have_css("stroke", color(&page, "edge"));
    expect(&frame("waiting")).to_have_css("fill", color(&page, "surface-raised"));
    let moving = empty.evaluate("(element) => element.getAnimations({ subtree: true }).length");
    assert_eq!(moving, 0);
}

fn cards_and_links() {
    let page = launch_chain(None);
    // Nothing runs, so the mark at the edge of the app is plain.
    expect(&page.get_by_test_id("app-rail-workflows-mark")).to_have_attribute("data-tone", "quiet");
    open_workflows_page(&page);
    expect(&page.get_by_test_id("workflows-draft-count")).to_have_text("1");
    open_workflow_on_page(&page, None);
    expect(&cards(&page)).to_have_count(3);
    expect(&canvas_card(&page, "task-2")).to_contain_text("Budget checks on spawn");
    expect(&page.locator(".react-flow__edge")).to_have_count(2);
    // A task has no number before the start.
    expect(&canvas_card(&page, "task-1"))
        .not()
        .to_contain_text("#");
    // All are on one board, and each card still names it.
    expect(&page.get_by_test_id("workflow-card-project")).to_have_count(3);
    let strip = canvas_card(&page, "task-1").get_by_test_id("workflow-card-strip");
    expect(&strip.get_by_test_id("workflow-card-project")).to_have_text("workflows-canvas");
    for key in KEYS {
        expect_ports_at_title(&page, key);
    }
    let (accent, surface) = (color(&page, "accent-fg"), color(&page, "surface"));
    for side in ["left", "right"] {
        let port = port(&page, "task-2", side);
        expect(&port).to_have_css("border-top-color", &accent);
        expect(&port).to_have_css("border-top-width", "2px");
        expect(&port).to_have_css("background-color", &surface);
    }
}

fn projects_on_cards() {
    let page = launch_chain(Some(OTHER_PROJECT));
    open_workflow_on_page(&page, None);
    expect(&cards(&page)).to_have_count(3);
    let project = |key| canvas_card(&page, key).get_by_test_id("workflow-card-project");
    expect(&project("task-1")).to_have_text("workflows-canvas");
    expect(&project("task-3")).to_have_text("workflows-mobile");
    expect(&page.get_by_test_id("workflow-card-project")).to_have_count(3);
    for key in KEYS {
        let strip = canvas_card(&page, key).get_by_test_id("workflow-card-strip");
        expect(&strip.get_by_test_id("workflow-card-project")).to_have_count(1);
        expect_ports_at_title(&page, key);
    }
    let label = project("task-1");
    expect(&label).to_have_css("font-size", "12px");
    expect(&label).to_have_css("color", color(&page, "fg-tertiary"));
    expect(&label.locator("svg")).to_have_css("color", color(&page, "fg-muted"));
}

fn project_in_inspector() {
    let page = launch_chain(Some(OTHER_PROJECT));
    open_workflow_on_page(&page, None);
    canvas_card(&page, "task-3").click();
    let header = page.get_by_test_id("workflow-inspector-title");
    let board = header.get_by_test_id("workflow-route-board");
    expect(&board).to_have_text("workflows-mobile");
    expect(&page.get_by_test_id("workflow-route-board")).to_have_count(1);
    let board = board.bounding_box();
    let title = header.get_by_text("Budgets in board_summary");
    let title = title.bounding_box();
    assert!(board.bottom() <= title.y + 1.0, "{board:?} {title:?}");
}

/// How a link looks now. One that flows is drawn anew in each frame, so it has a layer of its own.
#[track_caller]
fn look(page: &Page, link: &str) -> Value {
    let line = format!(r#".react-flow__edge[data-id="{link}"] path.react-flow__edge-path"#);
    page.locator(&line).evaluate(
        "(element) => {
          const style = getComputedStyle(element);
          return {
            relation: element.getAttribute('data-link-relation'),
            stroke: style.stroke,
            opacity: style.opacity,
            flowing: element.classList.contains('workflow-link-flow') && style.strokeDasharray !== 'none',
            animated: style.animationName !== 'none',
            layered: getComputedStyle(element.closest('svg')).willChange === 'transform',
          };
        }",
    )
}

fn links_of_selected() {
    let page = launch_chain(None);
    open_workflow_on_page(&page, None);
    let (first, second) = ("task-1->task-2", "task-2->task-3");
    let expect_look = |link: &str, wanted: Value| {
        poll(|| look(&page, link)).until(|seen| matches(seen, &wanted));
    };

    canvas_card(&page, "task-2").click();
    expect_selected(&page, "task-2", true);
    expect_look(
        first,
        json!({
            "relation": "blocker", "opacity": "1", "flowing": true, "animated": true, "layered": true,
        }),
    );
    assert_eq!(look(&page, first)["stroke"], color(&page, "fg-muted"));
    expect_look(
        second,
        json!({ "relation": "dependent", "opacity": "1", "flowing": true }),
    );
    assert_eq!(look(&page, second)["stroke"], color(&page, "accent-fg"));

    // The other link has no part in this selection.
    canvas_card(&page, "task-1").click();
    expect_look(
        second,
        json!({ "relation": "muted", "opacity": "0.2", "flowing": false, "layered": false }),
    );
    expect_look(first, json!({ "relation": "dependent", "flowing": true }));

    click_empty_canvas(&page);
    expect_look(
        first,
        json!({ "relation": "none", "opacity": "0.7", "flowing": false }),
    );

    page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    canvas_card(&page, "task-2").click();
    expect_look(
        first,
        json!({ "relation": "blocker", "animated": false, "layered": false }),
    );
}

/// The chain is wider than the canvas, so only the margin of the fit says how near the cards come to its edge.
fn fit_margin() {
    let page = launch_chain(None);
    page.set_viewport_size(1300, 900);
    open_workflow_on_page(&page, None);
    expect(&cards(&page)).to_have_count(3);
    // The zoom, and the space at the left and the right as a part of the canvas.
    let framing = || -> Option<[f64; 3]> {
        page.read(
            r#"() => {
              const flow = document.querySelector('.workflow-canvas .react-flow');
              const cards = [...document.querySelectorAll('[data-testid="workflow-canvas-card"]')];
              if (!flow || cards.length === 0) return null;
              const frame = flow.getBoundingClientRect();
              const boxes = cards.map((element) => element.getBoundingClientRect());
              return [
                boxes[0].width / cards[0].offsetWidth,
                (Math.min(...boxes.map((box) => box.left)) - frame.left) / frame.width,
                (frame.right - Math.max(...boxes.map((box) => box.right))) / frame.width,
              ];
            }"#,
            (),
        )
    };
    // Before the canvas has its width, the first fit is at the smallest zoom. Neither that one nor full size shows the margin.
    poll(framing).until(|seen| seen.is_some_and(|[zoom, ..]| zoom > 0.5 && zoom < 0.95));
    let [_, left, right] = framing().expect("the cards are there");
    // It is about 0.065. The range only tells a margin from none.
    for margin in [left, right] {
        assert!(margin > 0.03, "{margin}");
        assert!(margin < 0.12, "{margin}");
    }
}

/// The canvas follows the system by itself, and would lay its own dark over the theme of the app.
fn surface_in_each_theme() {
    let page = launch_chain(None);
    open_workflow_on_page(&page, None);
    expect(&cards(&page)).to_have_count(3);
    let fills = || {
        page.evaluate(
            "() => ['.workflow-canvas .react-flow', '.workflow-canvas .react-flow__background'].map((selector) => {
              const element = document.querySelector(selector);
              return element ? getComputedStyle(element).backgroundColor : 'missing';
            })",
        )
    };
    let shown_theme = || {
        page.evaluate(
            "() => [...document.documentElement.classList].find((name) => name.startsWith('theme-'))
              ?.slice('theme-'.length) ?? 'dark'",
        )
    };
    let is_dark = || page.evaluate("() => matchMedia('(prefers-color-scheme: dark)').matches");
    for theme in ["dark", "light"] {
        page.evaluate_with(
            "(theme) => { window.__zustandStores.config.getState().setThemePreview(theme); }",
            theme,
        );
        poll(shown_theme).to_be(theme);
        for system in ["dark", "light"] {
            page.emulate_media(&Media {
                color_scheme: system.to_owned(),
                ..Media::default()
            });
            poll(is_dark).to_be(system == "dark");
            poll(fills).to_be(json!(["rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)"]));
        }
    }
}

fn selection() {
    let page = launch_chain(None);
    open_workflow_on_page(&page, None);
    // It opens on the task that runs first.
    expect_selected(&page, "task-1", true);
    expect(&page.get_by_test_id("workflow-inspector-title"))
        .to_contain_text("Budget table and repository");

    let [first, second, third] = KEYS.map(|key| canvas_card(&page, key));
    second.click();
    expect_selected(&page, "task-2", true);
    expect_selected(&page, "task-1", false);
    // Only the color of its border tells it from the others.
    let edge = color(&page, "edge");
    expect(&second).to_have_css("border-top-width", "1px");
    expect(&second).to_have_css("border-top-color", color(&page, "accent"));
    expect(&second).to_have_css("border-top-style", "solid");
    expect(&second).to_have_css("box-shadow", "none");
    expect(&first).to_have_css("border-top-width", "1px");
    expect(&first).to_have_css("border-top-style", "solid");
    expect(&first).to_have_css("border-top-color", edge);
    expect(&third).to_have_css("border-top-style", "solid");

    click_empty_canvas(&page);
    expect_selected(&page, "task-2", false);
    expect(&second).to_have_css("border-top-style", "solid");
    expect(&selected_card(&page)).to_have_count(0);
    // The inspector shows the order of the run now, and no words that ask for a choice.
    expect(&page.get_by_test_id("workflow-run-order-row")).to_have_count(3);
    expect(&page.get_by_test_id("workflow-inspector-prompt")).to_have_count(0);

    third.click();
    expect_selected(&page, "task-3", true);
    page.press("Escape");
    expect_selected(&page, "task-3", false);
    expect(&selected_card(&page)).to_have_count(0);
}

/// Such a change tells the page of the board and not that the workflow has changed. So the card has to read the board.
fn renamed_by_agent() {
    let task = |number: u32| {
        json!({
            "id": format!("run-task-{number}"), "display_id": 39 + number,
            "title": format!("Reconnect step {number}"), "workflow_id": "wf-running",
        })
    };
    let seed = WorkflowSeed {
        tasks: vec![task(1), task(2)],
        workflows: vec![
            json!({ "id": "wf-running", "title": "Relay reconnect", "state": "running" }),
        ],
        links: links(&[("run-task-1", "run-task-2")]),
        size: Some(SIZE),
        ..WorkflowSeed::default()
    };
    let page = seed.launch();
    open_workflow_on_page(&page, None);
    let first = canvas_card(&page, "run-task-1");
    expect(&first).to_contain_text("Reconnect step 1");
    page.evaluate_with(
        "async (project) => {
          const title = 'Reconnect with backoff';
          await window.electronAPI.tasks.update({ id: 'run-task-1', title });
          window.__mockFireTaskUpdatedByAgent('run-task-1', title, project);
        }",
        PROJECT,
    );
    expect(&first).to_contain_text("Reconnect with backoff");
    // One that waits says why.
    expect(&canvas_card(&page, "run-task-2")).to_contain_text("Blocked by #40...");
}

fn shortcut() {
    let page = launch_chain(None);
    let view = |name| page.get_by_test_id(&format!("view-toggle-{name}"));
    let list = page.get_by_test_id("workflows-list");
    let press = || page.press("ControlOrMeta+Shift+L");
    page.locator("body").click_with(Click {
        position: Some((600.0, 500.0)),
        ..Click::default()
    });
    press();
    expect(&list).to_be_visible();
    open_workflow_on_page(&page, None);
    expect(&cards(&page)).to_have_count(3);
    // The page comes back as it was left, and a press on it goes to its list.
    close_workflows_page(&page);
    expect(&view("board")).to_have_attribute("aria-checked", "true");
    press();
    expect(&cards(&page)).to_have_count(3);
    press();
    expect(&list).to_be_visible();

    // Below it the board keeps its view.
    close_workflows_page(&page);
    view("backlog").click();
    press();
    expect(&page.get_by_test_id("workflows-page")).to_be_visible();
    close_workflows_page(&page);
    expect(&view("backlog")).to_have_attribute("aria-checked", "true");
}
