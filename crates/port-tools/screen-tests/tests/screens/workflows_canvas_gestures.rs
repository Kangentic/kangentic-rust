//! What a hand does on the canvas of a workflow: it draws a link, moves a card, pans, and clicks beside the cards. Without these tests a
//! drag can stay on the pointer after it was let go, a place or a link can land in another workflow, and a click can close a window or not
//! as chance has it. They look at states and styles. Where to press is read right before each press.
use serde_json::{Value, json};

use crate::app::{computed_color, page_now, settle_frames};
use crate::board::set_light_dismiss;
use crate::expect::{expect, poll};
use crate::gestures::press_port_to_start_link;
use crate::locator::{Area, Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;
use crate::workflow_seed::{PROJECT, WorkflowSeed, canvas_card, links, planned, planned_link};
use crate::workflows_page::{open_workflow_on_page, switch_workflow_on_page};

pub const FILE: File = File::free(&[
    (
        "Workflows canvas gestures > a link drag keeps only the ports that can take it and draws a dashed accent line, with a hint over empty canvas",
        link_over_empty_canvas,
    ),
    (
        "Workflows canvas gestures > an arrow is named for a screen reader with the task that waits first, then the one it waits for",
        arrow_name,
    ),
    (
        "Workflows canvas gestures > over a task that can take the link it rings, its port fills, and the link it makes stays in the accent until the selection moves",
        link_that_fits,
    ),
    (
        "Workflows canvas gestures > over a task that cannot take the link the pointer is refused and the hint says why",
        link_that_is_refused,
    ),
    (
        "Workflows canvas gestures > a link whose save is still on its way selects the task that now waits, once the save lands",
        late_save_selects,
    ),
    (
        "Workflows canvas gestures > a link saved after another workflow is picked leaves that workflow's own selection alone",
        late_save_in_another_workflow,
    ),
    (
        "Workflows canvas gestures > a card drag let go over a disabled tool ends",
        card_over_tool,
    ),
    (
        "Workflows canvas gestures > a pan let go over a disabled tool ends",
        pan_over_tool,
    ),
    (
        "Workflows canvas gestures > a link drag let go over a disabled tool ends",
        link_over_tool,
    ),
    (
        "Workflows canvas gestures > a card drag let go over a disabled control outside the canvas ends",
        card_over_outside,
    ),
    (
        "Workflows canvas gestures > a link drag let go over a disabled control outside the canvas ends",
        link_over_outside,
    ),
    (
        "Workflows canvas gestures > a pan let go over a disabled button, input, select or textarea outside the canvas ends",
        pan_over_each_control,
    ),
    (
        "Workflows canvas gestures > a card being moved lifts, and settles when it is let go",
        card_lifts,
    ),
    (
        "Workflows canvas gestures > grabbing a card while Auto layout slides the cards ends the slide at once",
        grab_during_slide,
    ),
    (
        "Workflows canvas gestures > a card that grows while another is dragged re-spaces its column at the drop, not mid-drag",
        growth_during_drag,
    ),
    (
        "Workflows canvas gestures > arrow keys move the selected card, and its place is saved once the keys rest",
        arrow_keys,
    ),
    (
        "Workflows canvas gestures > a card tells a screen reader that the arrow keys move it",
        arrow_keys_are_told,
    ),
    (
        "Workflows canvas gestures > arrow-key places still waiting when another workflow is picked are saved to the workflow they were made on",
        waiting_places,
    ),
    (
        "Workflows canvas gestures > a click that drifts under the drag threshold still selects, and a drag selects the card it moved",
        drift_on_card,
    ),
    (
        "Workflows canvas gestures > a press on empty canvas that drifts under the drag threshold is a click, and one past it pans",
        drift_on_canvas,
    ),
    (
        "Workflows canvas gestures > a 3.6px press on empty canvas is a click for React Flow and for light dismiss alike",
        short_press,
    ),
    (
        "Workflows canvas gestures > a card moves once dragged past 4px and not before",
        card_threshold,
    ),
    (
        "Workflows canvas gestures > a card focused from the keyboard wears the app's accent ring, never the browser's",
        focus_ring,
    ),
    (
        "Workflows canvas gestures > a layout save main refuses puts the moved card back where the workflow says it is",
        refused_layout,
    ),
    (
        "Workflows canvas gestures > a double-click on a planned card selects it and opens the task form",
        dblclick_planned,
    ),
    (
        "Workflows canvas gestures > a clean click on empty canvas closes the task window, and a pan, a card or a port does not",
        click_beside_window,
    ),
    (
        "Workflows canvas gestures > in the detached Workflows window a clean click on empty canvas closes the task window too",
        click_in_own_window,
    ),
    (
        "Workflows canvas gestures > a double-click on a started card selects it and opens its task window",
        dblclick_started,
    ),
]);

const KEYS: [&str; 3] = ["task-1", "task-2", "task-3"];
/// How long the first hint of a drag may take on a busy computer.
const HINT: u64 = 15_000;
/// Nothing is held: no card, no pan, no link.
const NOTHING: [u32; 3] = [0, 0, 0];
const TRANSFORM: &str = "(element) => element.style.transform";

/// Three planned tasks. The second waits for the first and the third is free, so that a link to it is drawn. One that the others already
/// imply is not.
fn draft() -> Value {
    json!({
        "id": "wf-draft", "title": "Theme tokens", "state": "draft",
        "draft": {
            "tasks": [
                planned("task-1", "Token table"),
                planned("task-2", "Token picker"),
                planned("task-3", "Token docs"),
            ],
            "links": [planned_link("task-1", "task-2")],
        },
    })
}

/// Its tasks have the same keys as those of `draft`. So what is meant for the wrong workflow lands there, and does not just miss.
fn other_draft() -> Value {
    json!({
        "id": "wf-other", "title": "Relay notes", "state": "draft",
        "draft": {
            "tasks": [
                planned("task-1", "Note table"),
                planned("task-2", "Note picker"),
                planned("task-3", "Note docs"),
            ],
        },
    })
}

/// Two tasks in To Do, the second waiting for the first.
fn started() -> WorkflowSeed {
    let task = |number: u32| {
        json!({
            "id": format!("run-task-{number}"), "display_id": 39 + number,
            "title": format!("Reconnect step {number}"), "workflow_id": "wf-running",
        })
    };
    WorkflowSeed {
        tasks: vec![task(1), task(2)],
        workflows: vec![
            json!({ "id": "wf-running", "title": "Relay reconnect", "state": "running" }),
        ],
        links: links(&[("run-task-1", "run-task-2")]),
        ..WorkflowSeed::default()
    }
}

fn is_near(one: f64, other: f64) -> bool {
    (one - other).abs() <= 1.0
}

fn are_near(one: (f64, f64), other: (f64, f64)) -> bool {
    is_near(one.0, other.0) && is_near(one.1, other.1)
}

/// The place in `translate(12px, 34px)`.
fn place_in(transform: &str) -> Option<(f64, f64)> {
    let (_, rest) = transform.split_once("translate(")?;
    let (x, rest) = rest.split_once("px,")?;
    let (y, _) = rest.split_once("px")?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

struct Canvas {
    page: Page,
}

impl Canvas {
    #[track_caller]
    fn open(seed: &WorkflowSeed, title: &str) -> Self {
        set_timeout(30_000);
        let page = seed.launch();
        open_workflow_on_page(&page, Some(title));
        Self::of(page)
    }

    #[track_caller]
    fn of(page: Page) -> Self {
        page.get_by_test_id("workflow-canvas-card")
            .first()
            .wait_visible(15_000);
        Self { page }
    }

    #[track_caller]
    fn draft(has_clock: bool) -> Self {
        let seed = WorkflowSeed {
            workflows: vec![draft()],
            has_clock,
            ..WorkflowSeed::default()
        };
        Self::open(&seed, "Theme tokens")
    }

    #[track_caller]
    fn two_drafts(has_clock: bool) -> Self {
        let seed = WorkflowSeed {
            workflows: vec![draft(), other_draft()],
            has_clock,
            ..WorkflowSeed::default()
        };
        Self::open(&seed, "Theme tokens")
    }

    #[track_caller]
    fn started() -> Self {
        Self::open(&started(), "Relay reconnect")
    }

    fn by_id(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    fn card(&self, key: &str) -> Locator {
        canvas_card(&self.page, key)
    }

    /// What the canvas moves: the card with its ports.
    fn node(&self, key: &str) -> Locator {
        self.page
            .locator(&format!(r#".react-flow__node[data-id="{key}"]"#))
    }

    fn port_in(&self, key: &str) -> Locator {
        self.node(key).locator(".workflow-port-in")
    }

    fn port_out(&self, key: &str) -> Locator {
        self.node(key).locator(".workflow-port-out")
    }

    fn links(&self) -> Locator {
        self.page.locator(".react-flow__edge")
    }

    fn fresh_link(&self) -> Locator {
        self.page
            .locator(r#".react-flow__edge-path[data-link-state="fresh"]"#)
    }

    fn auto_layout(&self) -> Locator {
        self.by_id("workflow-auto-layout")
    }

    fn task_window(&self) -> Locator {
        self.by_id("task-detail-dialog")
    }

    #[track_caller]
    fn expect_selected(&self, key: &str, is_selected: bool) {
        let state = if is_selected { "true" } else { "false" };
        expect(&self.card(key)).to_have_attribute("data-selected", state);
    }

    /// A color of the theme, as the page computes it.
    #[track_caller]
    fn color(&self, name: &str) -> String {
        let color = computed_color(&self.page, &format!("var(--color-{name})"));
        color.as_str().expect("a style is a text").to_owned()
    }

    /// The empty canvas behind the cards.
    #[track_caller]
    fn pane(&self) -> Area {
        self.page
            .locator(".workflow-canvas .react-flow__pane")
            .bounding_box()
    }

    /// Where the canvas is panned and zoomed to.
    #[track_caller]
    fn viewport(&self) -> Value {
        self.page
            .locator(".workflow-canvas .react-flow__viewport")
            .evaluate(TRANSFORM)
    }

    #[track_caller]
    fn transform(&self, key: &str) -> String {
        let transform = self.node(key).evaluate(TRANSFORM);
        transform.as_str().expect("a style is a text").to_owned()
    }

    /// Where the canvas has put a card. It is what it writes on the card, and nothing measured.
    #[track_caller]
    fn place(&self, key: &str) -> (f64, f64) {
        let transform = self.transform(key);
        match place_in(&transform) {
            Some(place) => place,
            None => panic!("{key} has no place: {transform:?}"),
        }
    }

    #[track_caller]
    fn y_of(&self, key: &str) -> f64 {
        self.place(key).1
    }

    /// How many cards are dragged, how many pans go on and how many links are drawn.
    #[track_caller]
    fn held(&self) -> [u32; 3] {
        self.page.read(
            r#"() => ['.react-flow__node.dragging', '.react-flow__pane.dragging', '[data-testid="workflow-canvas"][data-linking]']
              .map((selector) => document.querySelectorAll(selector).length)"#,
            (),
        )
    }

    /// After a gesture nothing is held any more: a move with no button down leaves the canvas where it is.
    #[track_caller]
    fn expect_let_go(&self, to: (f64, f64)) {
        self.expect_nothing_held();
        let rested = self.viewport();
        self.page.mouse_move_in(to.0, to.1, 6);
        settle_frames(&self.page, 3);
        assert_eq!(self.viewport(), rested);
        assert_eq!(self.held(), NOTHING);
    }

    #[track_caller]
    fn expect_nothing_held(&self) {
        poll(|| self.held()).to_be(NOTHING);
    }

    /// Presses at a point and moves on by a way, with the button still down.
    #[track_caller]
    fn press_and_move(&self, from: (f64, f64), by: (f64, f64), steps: u32) {
        self.page.mouse_move(from.0, from.1);
        self.page.mouse_down();
        self.page.mouse_move_in(from.0 + by.0, from.1 + by.1, steps);
    }

    /// Where a hand takes a card: below its title.
    #[track_caller]
    fn grip(&self, key: &str) -> (f64, f64) {
        let card = self.card(key).bounding_box();
        (card.middle().0, card.y + 60.0)
    }

    #[track_caller]
    fn take_card(&self, key: &str, by: (f64, f64), steps: u32) {
        self.press_and_move(self.grip(key), by, steps);
    }

    #[track_caller]
    fn start_link(&self, key: &str) {
        press_port_to_start_link(&self.page, &self.port_out(key));
    }

    /// Takes the link that is drawn to the middle of a card.
    #[track_caller]
    fn link_to(&self, key: &str) {
        let (x, y) = self.card(key).bounding_box().middle();
        self.page.mouse_move_in(x, y, 12);
    }

    #[track_caller]
    fn draw_link(&self, blocker: &str, blocked: &str) {
        self.start_link(blocker);
        self.link_to(blocked);
        expect(&self.node(blocked).get_by_test_id("workflow-link-hint"))
            .timeout(HINT)
            .to_have_attribute("data-link-verdict", "valid");
        self.page.mouse_up();
    }

    /// Has the core take the next save of a link only when the test says so. Then it goes on unchanged.
    #[track_caller]
    fn hold_link_saves(&self) {
        self.page.evaluate(
            "() => {
              const { workflows } = window.electronAPI;
              const setLink = workflows.setLink;
              window.__heldLinkSaves = [];
              workflows.setLink = async (project, workflowId, blockerKey, blockedKey, linked) => {
                window.__heldLinkSaves.push({ workflowId, blockerKey, blockedKey });
                await new Promise((resolve) => { window.__releaseLinkSave = resolve; });
                return setLink.call(workflows, project, workflowId, blockerKey, blockedKey, linked);
              };
            }",
        );
    }

    /// Waits until the save of the link from task 1 to task 3 is held.
    #[track_caller]
    fn expect_link_save_held(&self) {
        let wanted =
            json!([{ "workflowId": "wf-draft", "blockerKey": "task-1", "blockedKey": "task-3" }]);
        poll(|| self.page.evaluate("() => window.__heldLinkSaves")).to_be(wanted);
    }

    /// Its answer comes after this.
    #[track_caller]
    fn release_link_save(&self) {
        self.page.evaluate("() => { window.__releaseLinkSave(); }");
    }

    /// The links that the core has for the draft.
    #[track_caller]
    fn saved_links(&self) -> Vec<Value> {
        self.page.read(
            "async (project) => (await window.electronAPI.workflows.get(project, 'wf-draft')).links",
            PROJECT,
        )
    }

    /// The workflow and the task that the page has selected. No task is `null`, and a field that is gone is not the same.
    #[track_caller]
    fn selection(&self) -> Value {
        self.page.evaluate(
            "() => {
              const { selectedWorkflowId, selectedTaskKey } = window.__zustandStores.workflow.getState();
              return [selectedWorkflowId, selectedTaskKey === undefined ? 'no such field' : selectedTaskKey];
            }",
        )
    }

    /// The tasks of a workflow, each with the place that the core has for it.
    #[track_caller]
    fn saved_places(&self, workflow: &str) -> Vec<(String, Option<f64>, Option<f64>)> {
        self.page.read(
            "async ([project, id]) => (await window.electronAPI.workflows.get(project, id)).tasks
              .map((task) => [task.key, task.canvasX, task.canvasY])",
            [PROJECT, workflow],
        )
    }

    /// The tasks that a hand has placed.
    #[track_caller]
    fn placed(&self, workflow: &str) -> Vec<String> {
        let places = self.saved_places(workflow).into_iter();
        places
            .filter(|(_, x, y)| x.is_some() && y.is_some())
            .map(|(key, ..)| key)
            .collect()
    }

    /// Makes a card higher by this much, as new text in it would. 0 makes it as it was.
    #[track_caller]
    fn grow(&self, key: &str, by: f64) {
        self.card(key).evaluate_with(
            "(element, by) => { element.style.minHeight = by === 0 ? '' : `${element.offsetHeight + by}px`; }",
            by,
        );
    }

    /// Keeps each place that a card is given from now on.
    #[track_caller]
    fn record_places(&self, key: &str) {
        self.node(key).evaluate(
            "(element) => {
              window.__places = [];
              new MutationObserver(() => { window.__places.push(element.style.transform); })
                .observe(element, { attributes: true, attributeFilter: ['style'] });
            }",
        );
    }

    #[track_caller]
    fn recorded_places(&self) -> Vec<String> {
        self.page.read("() => window.__places", ())
    }

    /// A point where nothing lies on the canvas: no card, no arrow, no tool and no window.
    #[track_caller]
    fn empty_point(&self) -> (f64, f64) {
        // The margin is wider than the 20 pixels of the press that goes away and comes back. Whole pixels, so that a way is as long as the
        // test says.
        let point: Option<(f64, f64)> = self.page.read(
            "() => {
              const pane = document.querySelector('.workflow-canvas .react-flow__pane');
              const box = pane.getBoundingClientRect();
              const margin = 40;
              for (let y = Math.round(box.top + margin); y < box.bottom - margin; y += 30) {
                for (let x = Math.round(box.left + margin); x < box.right - margin; x += 30) {
                  if (document.elementFromPoint(x, y) === pane) return [x, y];
                }
              }
              return null;
            }",
            (),
        );
        point.expect("some of the canvas is empty")
    }

    /// Presses on the empty canvas, goes through these points as seen from the press, and lets go at the last one.
    #[track_caller]
    fn press_on_canvas(&self, points: &[(f64, f64)]) {
        let (x, y) = self.empty_point();
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        for (right, down) in points {
            self.page.mouse_move_in(x + right, y + down, 3);
        }
        self.page.mouse_up();
    }

    /// Waits until what was just done is drawn and every animation with an end is over. A window goes at the release and then fades, so one
    /// that is there after this was not closed.
    #[track_caller]
    fn expect_still_open(&self) {
        settle_frames(&self.page, 2);
        let running = || {
            self.page.evaluate(
                "() => document.getAnimations().filter((animation) => animation.playState === 'running'
                  && animation.effect?.getComputedTiming().iterations !== Infinity).length",
            )
        };
        poll(running).to_be(0);
        settle_frames(&self.page, 2);
        expect(&self.task_window()).to_have_count(1);
    }
}

/// A press and a release without a move, sent to an element that a window covers.
#[track_caller]
fn send_clean_press(target: &Locator) {
    target.evaluate(
        "(element) => {
          const box = element.getBoundingClientRect();
          const at = {
            bubbles: true, cancelable: true, button: 0, pointerId: 1,
            clientX: box.left + box.width / 2, clientY: box.top + box.height / 2,
          };
          element.dispatchEvent(new PointerEvent('pointerdown', { ...at, buttons: 1 }));
          element.dispatchEvent(new PointerEvent('pointerup', { ...at, buttons: 0 }));
        }",
    );
}

fn link_over_empty_canvas() {
    let canvas = Canvas::draft(false);
    // At rest every task that has not started has both ports.
    for key in KEYS {
        expect(&canvas.port_in(key)).to_be_visible();
        expect(&canvas.port_out(key)).to_be_visible();
    }

    let card = canvas.card("task-2").bounding_box();
    canvas.start_link("task-1");
    canvas
        .page
        .mouse_move_in(card.middle().0, card.bottom() + 80.0, 10);
    let hint = canvas.by_id("workflow-link-canvas-hint");
    expect(&hint)
        .timeout(HINT)
        .to_have_text("Release on a task to make it wait for \"Token table\"");
    expect(&canvas.by_id("workflow-link-hint")).to_have_count(0);
    let line = canvas.by_id("workflow-connection-line").locator("path");
    for style in [
        r"stroke-dasharray:\s*6,?\s*5",
        r"stroke-width:\s*2(;|$)",
        r"stroke:\s*var\(--color-accent-fg\)",
    ] {
        expect(&line).to_have_attribute("style", pattern(style, ""));
    }

    // The second task already waits for the first, and no task waits for itself.
    expect(&canvas.port_in("task-3")).to_be_visible();
    expect(&canvas.port_in("task-2")).to_be_hidden();
    expect(&canvas.port_in("task-1")).to_be_hidden();
    for key in KEYS {
        expect(&canvas.port_out(key)).to_be_hidden();
    }

    canvas.page.mouse_up();
    expect(&hint).to_have_count(0);
    expect(&canvas.links()).to_have_count(1);
    expect(&canvas.port_in("task-2")).to_be_visible();
    expect(&canvas.port_out("task-1")).to_be_visible();
}

fn arrow_name() {
    let canvas = Canvas::draft(false);
    expect(&canvas.links()).to_have_count(1);
    expect(&canvas.links())
        .to_have_attribute("aria-label", "\"Token picker\" waits for \"Token table\"");
}

fn link_that_fits() {
    let canvas = Canvas::draft(false);
    canvas.start_link("task-1");
    canvas.link_to("task-3");

    let node = canvas.node("task-3");
    let hint = node.get_by_test_id("workflow-link-hint");
    expect(&hint)
        .timeout(HINT)
        .to_have_text("Release to make \"Token docs\" wait for \"Token table\"");
    expect(&hint).to_have_attribute("data-link-verdict", "valid");
    // It is a plain box above the card, and begins where the card does.
    expect(&hint).to_have_css("top", "-44px");
    expect(&hint).to_have_css("left", "0px");
    expect(&hint).to_have_css("border-top-color", canvas.color("edge-input"));
    expect(&hint).to_have_css("background-color", canvas.color("surface-raised"));
    let ring = node.get_by_test_id("workflow-link-target");
    expect(&ring).to_have_count(1);
    expect(&ring).to_have_css("box-shadow", pattern("0px 0px 0px 7px", ""));
    let port = node.get_by_test_id("workflow-link-target-port");
    expect(&port).to_be_visible();
    expect(&port).to_have_css("width", "14px");
    expect(&port).to_have_css("background-color", canvas.color("accent"));
    expect(&canvas.by_id("workflow-link-canvas-hint")).to_have_count(0);
    // It lies over its neighbors, so that no other card covers the hint above it.
    expect(&node).to_have_css("z-index", "2000");

    canvas.page.mouse_up();
    canvas.expect_selected("task-3", true);
    expect(&canvas.links()).to_have_count(2);
    expect(&canvas.fresh_link()).to_have_count(1);
    expect(&canvas.fresh_link())
        .to_have_attribute("style", pattern(r"stroke:\s*var\(--color-accent-fg\)", ""));

    // With another selection it looks like any other link.
    canvas.card("task-1").click();
    canvas.expect_selected("task-1", true);
    expect(&canvas.fresh_link()).to_have_count(0);
}

fn link_that_is_refused() {
    let canvas = Canvas::draft(false);
    canvas.start_link("task-2");
    canvas.link_to("task-1");

    let node = canvas.node("task-1");
    let hint = node.get_by_test_id("workflow-link-hint");
    expect(&hint)
        .timeout(HINT)
        .to_have_text("That link closes a loop. A workflow's links cannot go in a circle.");
    expect(&hint).to_have_attribute("data-link-verdict", "refused");
    expect(&hint).to_have_css("border-top-color", canvas.color("edge-input"));
    expect(&node.get_by_test_id("workflow-link-target")).to_have_count(0);
    let target = node.locator(r#".react-flow__handle[data-handleid="card"]"#);
    expect(&target).to_have_class(pattern(r"\bconnectingto\b", ""));
    expect(&target)
        .not()
        .to_have_class(pattern(r"\bvalid\b", ""));
    expect(&target).to_have_css("cursor", "not-allowed");

    canvas.page.mouse_up();
    expect(&canvas.by_id("workflow-link-hint")).to_have_count(0);
    expect(&canvas.links()).to_have_count(1);
}

/// This also shows that a held save goes through in the end. Else the next test could pass because of a save that failed.
fn late_save_selects() {
    let canvas = Canvas::two_drafts(false);
    canvas.hold_link_saves();
    canvas.draw_link("task-1", "task-3");
    canvas.expect_link_save_held();

    settle_frames(&canvas.page, 2);
    canvas.expect_selected("task-3", false);
    let before = json!({ "blockerKey": "task-1", "blockedKey": "task-2" });
    assert_eq!(canvas.saved_links(), [before]);

    canvas.release_link_save();
    canvas.expect_selected("task-3", true);
    assert_eq!(canvas.selection(), json!(["wf-draft", "task-3"]));
    let new = json!({ "blockerKey": "task-1", "blockedKey": "task-3" });
    let saved = canvas.saved_links();
    assert!(saved.contains(&new), "{saved:?}");
}

/// The key of a task counts only in its own workflow, and both have a task 3.
fn late_save_in_another_workflow() {
    let canvas = Canvas::two_drafts(false);
    expect(&canvas.by_id("workflow-name")).to_contain_text("Theme tokens");
    canvas.hold_link_saves();
    canvas.draw_link("task-1", "task-3");
    canvas.expect_link_save_held();

    switch_workflow_on_page(&canvas.page, "Relay notes");
    // The keys are the same in both, so only a title shows that the other one is drawn.
    expect(&canvas.card("task-3")).to_contain_text("Note docs");
    // A choice of its own, because the page picks a first task by itself.
    canvas.card("task-1").click();
    canvas.expect_selected("task-1", true);
    canvas.expect_selected("task-3", false);
    assert_eq!(canvas.selection(), json!(["wf-other", "task-1"]));

    canvas.release_link_save();
    let new = json!({ "blockerKey": "task-1", "blockedKey": "task-3" });
    poll(|| canvas.saved_links().contains(&new)).to_be(true);
    // Time for the answer to select something.
    settle_frames(&canvas.page, 3);
    assert_eq!(canvas.selection(), json!(["wf-other", "task-1"]));
    expect(&canvas.card("task-3")).to_contain_text("Note docs");
    canvas.expect_selected("task-3", false);
    canvas.expect_selected("task-1", true);
}

enum Gesture {
    Card,
    Pan,
    Link,
}

/// At rest a disabled control takes the pointer, for the tip that says why it is disabled.
#[track_caller]
fn expect_disabled_at_rest(control: &Locator) {
    expect(control).to_be_disabled();
    expect(control).to_have_css("pointer-events", "auto");
}

/// Puts a disabled control over the top of the window, so far from its left edge.
#[track_caller]
fn add_disabled_control(canvas: &Canvas, tag: &str, left: u32) -> Locator {
    let id = format!("stand-in-{tag}");
    canvas.page.evaluate_with(
        "([tag, id, left]) => {
          const control = document.createElement(tag);
          control.disabled = true;
          control.setAttribute('data-testid', id);
          if (tag === 'button') control.textContent = 'Disabled';
          control.style.cssText = `position:fixed;top:4px;left:${left}px;width:120px;height:30px;z-index:99999`;
          document.body.appendChild(control);
        }",
        json!([tag, id, left]),
    );
    canvas.by_id(&id)
}

/// The browser sends no mouse event to a disabled control. So a gesture let go over one never heard of it, and went on without a button
/// until the next click.
#[track_caller]
fn let_go_over_disabled(gesture: &Gesture, is_outside: bool) {
    let canvas = Canvas::draft(false);
    let page = &canvas.page;
    let target = if is_outside {
        add_disabled_control(&canvas, "button", 700)
    } else {
        // It is disabled until a card has been moved.
        canvas.auto_layout()
    };
    expect_disabled_at_rest(&target);
    let (x, y) = target.bounding_box().middle();

    let start = match gesture {
        Gesture::Card => Some(canvas.grip("task-3")),
        Gesture::Pan => {
            let pane = canvas.pane();
            Some((pane.middle().0, pane.y + 40.0))
        }
        Gesture::Link => None,
    };
    if let Some(start) = start {
        page.mouse_move(start.0, start.1);
        page.mouse_down();
    } else {
        canvas.start_link("task-1");
    }
    page.mouse_move_in(x, y, 14);
    // Without this a press that never began would pass.
    poll(|| canvas.held().iter().sum::<u32>()).to_be(1);

    page.mouse_up();
    canvas.expect_let_go((x + 200.0, y - 300.0));
}

fn card_over_tool() {
    let_go_over_disabled(&Gesture::Card, false);
}

fn pan_over_tool() {
    let_go_over_disabled(&Gesture::Pan, false);
}

fn link_over_tool() {
    let_go_over_disabled(&Gesture::Link, false);
}

fn card_over_outside() {
    let_go_over_disabled(&Gesture::Card, true);
}

fn link_over_outside() {
    let_go_over_disabled(&Gesture::Link, true);
}

fn pan_over_each_control() {
    let canvas = Canvas::draft(false);
    let page = &canvas.page;
    let controls = [
        add_disabled_control(&canvas, "button", 700),
        add_disabled_control(&canvas, "input", 840),
        add_disabled_control(&canvas, "select", 980),
        add_disabled_control(&canvas, "textarea", 1120),
    ];
    for control in &controls {
        expect_disabled_at_rest(control);
        let (x, y) = control.bounding_box().middle();
        let pane = canvas.pane();
        // At the left edge there are no cards.
        page.mouse_move(pane.x + 12.0, pane.y + 40.0);
        page.mouse_down();
        page.mouse_move_in(x, y, 14);
        poll(|| canvas.held()).to_be([0, 1, 0]);
        // While it goes on, the control does not take the pointer.
        expect(control).to_have_css("pointer-events", "none");

        page.mouse_up();
        canvas.expect_nothing_held();
        // It has the pointer back before the mouse moves again.
        expect(control).to_have_css("pointer-events", "auto");
        canvas.expect_let_go((x + 100.0, y + 300.0));
    }
}

fn card_lifts() {
    let canvas = Canvas::draft(false);
    let node = canvas.node("task-3");
    let lifted = node.locator(".workflow-node");
    let dragged = canvas.page.locator(".react-flow__node.dragging");
    // A card is there to be clicked, and the canvas around it to be grabbed.
    expect(&node).to_have_css("cursor", "pointer");
    expect(&canvas.card("task-3")).to_have_css("cursor", "pointer");
    let pane = canvas.page.locator(".workflow-canvas .react-flow__pane");
    poll(|| pane.evaluate("(pane) => getComputedStyle(pane, '::before').cursor")).to_be("grab");

    canvas.take_card("task-3", (60.0, 80.0), 8);
    expect(&dragged).to_have_count(1);
    expect(&node).to_have_class(pattern(r"\bdragging\b", ""));
    expect(&lifted).to_have_css("box-shadow", pattern("0px 18px 40px", ""));
    expect(&node).to_have_css("cursor", "grabbing");
    canvas.page.mouse_up();
    expect(&dragged).to_have_count(0);
    expect(&lifted).to_have_css("box-shadow", "none");
    expect(&node).to_have_css("cursor", "pointer");
}

/// The slide ends by itself after 340 ms. So the clock is stopped before the click, and then only the grab can end the slide.
fn grab_during_slide() {
    let canvas = Canvas::draft(true);
    let page = &canvas.page;
    let area = canvas.by_id("workflow-canvas");
    canvas.take_card("task-3", (60.0, 80.0), 8);
    page.mouse_up();
    expect(&canvas.auto_layout()).to_be_enabled();

    page.pause_clock_at(page_now() + 1_000);
    canvas.auto_layout().click();
    // The stand-in for the core answers by a timer, so the clock goes on a little at a time.
    let slides = || {
        page.run_for(20);
        area.get_attribute("data-arranging")
    };
    poll(slides).timeout(10_000).to_be(Some(String::new()));

    // This card does not slide.
    canvas.take_card("task-1", (40.0, 40.0), 6);
    expect(&canvas.node("task-1")).to_have_class(pattern(r"\bdragging\b", ""));
    expect(&area).not().to_have_some_attribute("data-arranging");
    page.mouse_up();
}

/// The first and the third card stand in one column, and the second in the next, at the middle of both. So when the first one grows, the
/// third goes down by all of it and the second by half.
fn growth_during_drag() {
    const GROWTH: f64 = 120.0;
    let canvas = Canvas::draft(false);
    let page = &canvas.page;
    let picker = canvas.place("task-2");
    let docs = canvas.place("task-3");

    // Without a drag the column makes room. How many frames that takes says how long the drag below has to wait.
    page.evaluate(
        r#"() => {
          const element = document.querySelector('.react-flow__node[data-id="task-2"]');
          const before = element.style.transform;
          window.__framesUntilMoved = (async () => {
            for (let frame = 1; frame <= 300; frame += 1) {
              await new Promise((resolve) => requestAnimationFrame(resolve));
              if (element.style.transform !== before) return frame;
            }
            return 0;
          })();
        }"#,
    );
    canvas.grow("task-1", GROWTH);
    let frames: u32 = page.read("() => window.__framesUntilMoved", ());
    assert!(
        frames > 0,
        "the card grew, and its column did not make room"
    );
    let has_made_room = || is_near(canvas.y_of("task-2"), picker.1 + GROWTH / 2.0);
    poll(has_made_room).to_be(true);
    let y = canvas.y_of("task-3");
    assert!(is_near(y, docs.1 + GROWTH), "{y}");
    canvas.grow("task-1", 0.0);
    poll(|| is_near(canvas.y_of("task-2"), picker.1)).to_be(true);
    poll(|| is_near(canvas.y_of("task-3"), docs.1)).to_be(true);

    canvas.take_card("task-3", (60.0, 80.0), 8);
    expect(&canvas.node("task-3")).to_have_class(pattern(r"\bdragging\b", ""));
    let held = canvas.place("task-3");
    assert!(!is_near(held.1, docs.1), "{held:?}");

    // Nothing shows that a layout did not happen, so this waits three times as long as it took above.
    canvas.grow("task-1", GROWTH);
    settle_frames(page, (frames * 3).max(10));
    assert_eq!(canvas.place("task-3"), held);
    assert_eq!(canvas.place("task-2"), picker);

    canvas.record_places("task-3");
    page.mouse_up();
    poll(has_made_room).to_be(true);
    let dropped = canvas.place("task-3");
    assert!(are_near(dropped, held), "{dropped:?}");
    // On its way it was never drawn back in its old place.
    let mut elsewhere = canvas.recorded_places();
    elsewhere.retain(|transform| !place_in(transform).is_some_and(|place| are_near(place, held)));
    assert_eq!(elsewhere, Vec::<String>::new());
}

fn arrow_keys() {
    let canvas = Canvas::draft(false);
    expect(&canvas.auto_layout()).to_be_disabled();
    canvas.card("task-3").click();
    canvas.expect_selected("task-3", true);
    for _ in 0..3 {
        canvas.page.press("ArrowRight");
    }

    // The card has a place given by hand now, which Auto layout could undo.
    expect(&canvas.auto_layout()).to_be_enabled();
    let saved: Vec<(String, bool)> = canvas
        .saved_places("wf-draft")
        .into_iter()
        .map(|(key, x, y)| (key, x.is_some() && y.is_some()))
        .collect();
    let wanted = KEYS.map(|key| (key.to_owned(), key == "task-3"));
    assert_eq!(saved, wanted);
}

fn arrow_keys_are_told() {
    let canvas = Canvas::draft(false);
    expect(&canvas.node("task-3")).to_have_accessible_description(pattern("arrow keys", ""));
}

/// A place is saved once the keys rest, or when the canvas goes away. That save once went to the workflow that was picked by then. The
/// clock stands still here, so that the rest never comes.
fn waiting_places() {
    let canvas = Canvas::two_drafts(true);
    let page = &canvas.page;
    expect(&canvas.by_id("workflow-name")).to_contain_text("Theme tokens");
    // Before the click: a terminal that arrives takes the focus in a frame of this clock, and none comes after this.
    page.pause_clock_at(page_now() + 1_000);
    canvas.card("task-3").click();
    canvas.expect_selected("task-3", true);
    // The key goes to what has the focus.
    expect(&canvas.node("task-3")).to_be_focused();

    let before = canvas.place("task-3");
    page.press("ArrowRight");
    poll(|| canvas.place("task-3")).until(|place| *place != before);
    assert_eq!(canvas.placed("wf-draft"), Vec::<String>::new());

    switch_workflow_on_page(page, "Relay notes");
    poll(|| canvas.placed("wf-draft")).to_be(vec!["task-3".to_owned()]);
    assert_eq!(canvas.placed("wf-other"), Vec::<String>::new());
}

/// A hand often moves by a pixel or two between press and release. That was neither a click nor a drag once.
fn drift_on_card() {
    let canvas = Canvas::draft(false);
    let press_and_drift = |key: &str, drift: f64| {
        let middle = canvas.card(key).bounding_box().middle();
        canvas.press_and_move(middle, (drift, 1.0), 2);
        canvas.page.mouse_up();
    };
    canvas.expect_selected("task-3", false);
    press_and_drift("task-3", 2.0);
    canvas.expect_selected("task-3", true);
    // It was a click, so nothing has a place by hand.
    expect(&canvas.auto_layout()).to_be_disabled();

    press_and_drift("task-2", 8.0);
    canvas.expect_selected("task-2", true);
    expect(&canvas.auto_layout()).to_be_enabled();
}

fn drift_on_canvas() {
    let canvas = Canvas::draft(false);
    let press_and_drift = |drift: f64| {
        let pane = canvas.pane();
        canvas.press_and_move((pane.middle().0, pane.y + 40.0), (drift, 0.0), 2);
        canvas.page.mouse_up();
    };
    canvas.card("task-3").click();
    canvas.expect_selected("task-3", true);
    let resting = canvas.viewport();

    press_and_drift(2.0);
    canvas.expect_selected("task-3", false);
    settle_frames(&canvas.page, 3);
    assert_eq!(canvas.viewport(), resting);

    press_and_drift(60.0);
    poll(|| canvas.viewport()).until(|seen| *seen != resting);
}

/// The canvas and the closing of windows once had two limits. Between them one press did both: it moved the canvas and closed the window.
fn short_press() {
    let canvas = Canvas::started();
    set_light_dismiss(&canvas.page, "single");
    canvas.card("run-task-1").dblclick();
    expect(&canvas.task_window()).to_be_visible();
    let resting = canvas.viewport();
    canvas.press_on_canvas(&[(2.0, 3.0)]);
    expect(&canvas.task_window()).to_have_count(0);
    settle_frames(&canvas.page, 3);
    assert_eq!(canvas.viewport(), resting);
}

fn card_threshold() {
    let canvas = Canvas::draft(false);
    let resting = canvas.place("task-3");
    // That is 3.6 pixels.
    canvas.take_card("task-3", (2.0, 3.0), 3);
    canvas.page.mouse_up();
    settle_frames(&canvas.page, 3);
    assert_eq!(canvas.place("task-3"), resting);
    expect(&canvas.auto_layout()).to_be_disabled();

    canvas.take_card("task-3", (10.0, 0.0), 3);
    canvas.page.mouse_up();
    poll(|| canvas.place("task-3")).until(|place| *place != resting);
}

/// The browser's own ring has the color of the system, and looked like a second selection.
fn focus_ring() {
    let canvas = Canvas::draft(false);
    let node = canvas.node("task-3");
    // After a key the browser takes the next focus for one by the keyboard.
    canvas.page.press("Shift");
    node.evaluate("(element) => { element.focus(); }");
    expect(&node).to_be_focused();
    let has_ring = node.evaluate("(element) => element.matches(':focus-visible')");
    assert_eq!(has_ring, true);
    expect(&node).to_have_css("outline-style", "none");
    let drawn = node.locator(".workflow-node");
    expect(&drawn).to_have_css("outline-style", "solid");
    expect(&drawn).to_have_css("outline-color", canvas.color("accent"));
}

fn refused_layout() {
    let canvas = Canvas::draft(false);
    let page = &canvas.page;
    let original = canvas.transform("task-3");
    assert_ne!(original, "");
    // The save goes out soon after the last key, so a look now and then could miss that the card had moved.
    canvas.record_places("task-3");
    let reason = "That workflow is no longer in this project.";
    page.evaluate_with(
        "(reason) => { window.__mockWorkflowSetPositionsRejectOnce = reason; }",
        reason,
    );

    canvas.card("task-3").click();
    canvas.expect_selected("task-3", true);
    for _ in 0..3 {
        page.press("ArrowRight");
    }
    let title = "Couldn't save the layout";
    let refusal = page.get_by_test_id("toast").having_text(title);
    expect(&refusal).to_be_visible();
    expect(&refusal.get_by_test_id("toast-title")).to_have_text(title);
    expect(&refusal.get_by_test_id("toast-body")).to_have_text(reason);

    let seen = canvas.recorded_places();
    assert!(seen.iter().any(|one| *one != original), "{seen:?}");
    poll(|| canvas.transform("task-3")).to_be(original.as_str());
    // No card has a place by hand, so Auto layout has nothing to undo.
    expect(&canvas.auto_layout()).to_be_disabled();
    let has_no_place = || {
        let places = canvas.saved_places("wf-draft");
        places.iter().all(|(_, x, y)| x.is_none() && y.is_none())
    };
    poll(has_no_place).to_be(true);
}

fn dblclick_planned() {
    let canvas = Canvas::draft(false);
    canvas.card("task-2").dblclick();
    expect(&canvas.by_id("new-task-dialog")).to_contain_text("Edit Task");
    canvas.expect_selected("task-2", true);
    expect(&canvas.by_id("workflow-inspector-title")).to_contain_text("Token picker");
}

/// Each press on the empty canvas is either a click, which closes the window, or a pan, which does not.
fn click_beside_window() {
    let canvas = Canvas::started();
    let window = canvas.task_window();
    set_light_dismiss(&canvas.page, "single");
    canvas.card("run-task-1").dblclick();
    expect(&window).to_be_visible();
    canvas.expect_selected("run-task-1", true);

    // Only 3 pixels each way, and 4.2 as the crow flies, which is a pan.
    let resting = canvas.viewport();
    canvas.press_on_canvas(&[(3.0, 3.0)]);
    poll(|| canvas.viewport()).until(|seen| *seen != resting);
    canvas.expect_still_open();
    canvas.expect_selected("run-task-1", true);

    // One that goes away and comes back is a pan too.
    canvas.press_on_canvas(&[(20.0, 0.0), (0.0, 0.0)]);
    canvas.expect_still_open();
    canvas.expect_selected("run-task-1", true);

    let resting = canvas.viewport();
    canvas.press_on_canvas(&[(60.0, 0.0)]);
    poll(|| canvas.viewport()).until(|seen| *seen != resting);
    canvas.expect_still_open();

    // The window covers the cards, so these two presses are sent to the element.
    send_clean_press(&canvas.card("run-task-2"));
    canvas.expect_still_open();
    // A port does not have the pointer of something to click, so it is spared only because it belongs to a card.
    let port = canvas.port_out("run-task-2");
    expect(&port).to_have_css("pointer-events", "all");
    expect(&port).to_have_css("cursor", "crosshair");
    send_clean_press(&port);
    canvas.expect_still_open();

    canvas.press_on_canvas(&[]);
    expect(&window).to_have_count(0);
    assert_eq!(canvas.selection()[1], Value::Null);

    // With the setting off the click only takes the selection away.
    set_light_dismiss(&canvas.page, "off");
    canvas.card("run-task-1").dblclick();
    expect(&window).to_be_visible();
    canvas.press_on_canvas(&[]);
    canvas.expect_still_open();
    poll(|| canvas.selection()[1].clone()).to_be(Value::Null);
}

fn click_in_own_window() {
    set_timeout(30_000);
    let seed = WorkflowSeed {
        pop_out: json!({
            "kind": "workflows",
            "params": { "homeProjectId": PROJECT, "workflowId": "wf-running" },
        }),
        ..started()
    };
    let canvas = Canvas::of(seed.launch());
    set_light_dismiss(&canvas.page, "single");
    canvas.card("run-task-1").dblclick();
    let layer = canvas.page.locator("#workflows-detail-layer-root");
    expect(&layer.get_by_test_id("task-detail-dialog")).to_be_visible();
    canvas.press_on_canvas(&[]);
    expect(&canvas.task_window()).to_have_count(0);
}

fn dblclick_started() {
    let canvas = Canvas::started();
    canvas.card("run-task-1").dblclick();
    expect(&canvas.task_window()).to_be_visible();
    canvas.expect_selected("run-task-1", true);
}
