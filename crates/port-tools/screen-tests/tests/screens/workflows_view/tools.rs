//! The canvas around the cards: what it says before there is a task, the tools at its lower edge, the places it gives to the cards, a link
//! drawn by hand, and Find.
use kangentic_browser_page::Media;

use super::{DRAFT, NO_FILL, View, chain_seed, draft_seed, style_of};
use crate::expect::{expect, poll};
use crate::gestures::press_port_to_start_link;
use crate::locator::{Find, Locator, Role};
use crate::steps::set_timeout;
use crate::workflow_seed::{PROJECT, WorkflowSeed};

/// How long the hint of a link may take on a busy computer.
const HINT: u64 = 15_000;
const TRANSFORM: &str = "(element) => element.style.transform";

/// So wide that the tools have their words.
fn wide_draft() -> WorkflowSeed {
    WorkflowSeed {
        size: Some((2000, 950)),
        ..chain_seed()
    }
}

impl View {
    /// What the canvas moves: the card with its ports.
    fn node(&self, key: &str) -> Locator {
        self.page
            .locator(&format!(r#".react-flow__node[data-id="{key}"]"#))
    }

    /// The core takes in a planned task, as when the agent of the workflow makes one.
    #[track_caller]
    fn add_planned(&self, title: &str) {
        self.page.evaluate_with(
            "async ([project, title]) => { await window.electronAPI.workflows.addTask(project, 'wf-draft', { title }); }",
            [PROJECT, title],
        );
    }

    /// Starts a link at the port of one card, and takes it to the middle of another. That one is looked for once the link is there.
    #[track_caller]
    fn draw_link_to(&self, from: &str, to: &str) {
        let port = self.node(from).locator(".react-flow__handle.source");
        press_port_to_start_link(&self.page, &port.first());
        let (x, y) = self.card(to).bounding_box().middle();
        self.page.mouse_move_in(x, y, 12);
    }

    #[track_caller]
    fn drag_card(&self, key: &str) {
        let card = self.card(key).bounding_box();
        let (middle, _) = card.middle();
        self.page.mouse_move(middle, card.y + 40.0);
        self.page.mouse_down();
        self.page.mouse_move_in(middle + 60.0, card.y + 120.0, 8);
        self.page.mouse_up();
    }

    /// Moves the third card by hand, and has Auto layout bring it home. The page keeps whether the canvas said on the way that it slides.
    #[track_caller]
    fn move_away_and_home(&self) {
        let node = self.node("task-3");
        let home = node.evaluate(TRANSFORM);
        self.drag_card("task-3");
        let auto_layout = self.by_id("workflow-auto-layout");
        expect(&auto_layout).to_be_enabled();
        self.by_id("workflow-canvas").evaluate(
            "(element) => {
              window.__arranging = false;
              new MutationObserver(() => { if (element.hasAttribute('data-arranging')) window.__arranging = true; })
                .observe(element, { attributes: true, attributeFilter: ['data-arranging'] });
            }",
        );
        auto_layout.click();
        poll(|| node.evaluate(TRANSFORM)).to_be(home);
    }
}

pub fn welcome() {
    let view = View::open(&draft_seed(Vec::new(), Vec::new()), DRAFT);
    let welcome = view.by_id("workflow-canvas-welcome");
    expect(&welcome).to_be_visible();
    expect(&welcome.get_by_test_id("workflows-empty-illustration")).to_have_count(1);
    expect(&view.by_id("workflow-canvas-welcome-title")).to_have_text("Nothing planned yet");
    let steps = welcome.get_by_test_id("workflow-canvas-welcome-step");
    expect(&steps.locator(":scope > span:first-child")).to_have_texts(&["1", "2", "3"]);
    expect(&steps.locator(":scope > span:last-child")).to_have_texts(&[
        "Tell the workflow agent what to build, and it plans the tasks.",
        "Review the plan, and click a task to change its route or blockers.",
        "Press Start and the tasks run automatically in order until complete.",
    ]);
    // Add task is one of the tools and not here a second time.
    expect(&welcome.locator(r#"button, [role="button"], a"#)).to_have_count(0);
    expect(&view.by_id("workflow-add-task")).to_be_visible();
    expect(&view.by_id("workflow-run-order")).to_contain_text("No tasks yet.");

    // The agent plans two tasks while the user looks on, and the second one has to come first.
    view.page.evaluate_with(
        "async (project) => {
          const { workflows } = window.electronAPI;
          await workflows.addTask(project, 'wf-draft', { title: 'Token docs' });
          await workflows.addTask(project, 'wf-draft', { title: 'Token table' });
          await workflows.setLink(project, 'wf-draft', 'task-2', 'task-1', true);
        }",
        PROJECT,
    );
    expect(&welcome).to_have_count(0);
    view.expect_selected("task-2", true);
    view.expect_selected("task-1", false);
    expect(&view.by_id("workflow-inspector-title")).to_contain_text("Token table");

    // A selection that the user took away does not come back with the next task.
    view.click_empty_canvas();
    expect(&view.selected_card()).to_have_count(0);
    view.add_planned("Token picker");
    expect(&view.cards()).to_have_count(3);
    expect(&view.selected_card()).to_have_count(0);
    expect(&welcome).to_have_count(0);
}

pub fn planned_task_form() {
    let view = View::draft();
    view.card("task-2").dblclick();
    let dialog = view.by_id("new-task-dialog");
    expect(&dialog).to_contain_text("Edit Task");
    let title = dialog.get_by_placeholder("Task title");
    expect(&title).to_have_value("Token picker");
    title.fill("Token picker with search");
    dialog.get_by_role(&Role::named("button", "Save")).click();
    expect(&dialog).to_have_count(0);
    expect(&view.card("task-2")).to_contain_text("Token picker with search");
}

pub fn draw_link() {
    set_timeout(30_000);
    let view = View::draft();
    let hint = view.by_id("workflow-link-hint");
    view.draw_link_to("task-1", "task-3");
    expect(&hint)
        .timeout(HINT)
        .to_have_text("Release to make \"Token docs\" wait for \"Token table\"");
    view.page.mouse_up();
    // The task that now waits is selected, with both of its blockers.
    view.expect_selected("task-3", true);
    expect(&view.by_id("workflow-link-row")).to_have_count(2);

    // The last task cannot come before the first one.
    view.draw_link_to("task-3", "task-1");
    expect(&hint)
        .timeout(HINT)
        .to_have_text("That link closes a loop. A workflow's links cannot go in a circle.");
    view.page.mouse_up();
    expect(&hint).to_have_count(0);
}

/// #419 waits for nothing, and only #418 waits for it. So it stands beside the other blockers of #418, and not with the first tasks.
pub fn column_of_free_task() {
    let view = View::running();
    // What the canvas writes on the card, and nothing measured.
    let column_of = |key: &str| {
        view.node(key).evaluate(
            r"(element) => /translate\(\s*(-?[\d.]+)px/.exec(element.style.transform)?.[1] ?? ''",
        )
    };
    expect(&view.card("t419")).to_be_visible();
    let free = column_of("t419");
    assert_ne!(free, "");
    assert_eq!(free, column_of("t415"));
    assert_eq!(column_of("t411"), column_of("t412"));
    assert_ne!(free, column_of("t411"));
}

pub fn auto_layout() {
    let view = View::draft();
    let auto_layout = view.by_id("workflow-auto-layout");
    expect(&auto_layout).to_be_disabled();
    expect(&auto_layout).to_have_accessible_description("No card has been moved");
    view.drag_card("task-3");
    expect(&auto_layout).to_be_enabled();
    auto_layout.click();
    expect(&auto_layout).to_be_disabled();
}

pub fn slide() {
    let view = View::draft();
    view.move_away_and_home();
    assert_eq!(view.page.evaluate("() => window.__arranging"), true);
    expect(&view.by_id("workflow-canvas"))
        .not()
        .to_have_some_attribute("data-arranging");
}

pub fn no_slide() {
    let view = View::draft();
    view.page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    view.move_away_and_home();
    assert_eq!(view.page.evaluate("() => window.__arranging"), false);
}

pub fn buttons() {
    set_timeout(45_000);
    let view = View::open(&wide_draft(), DRAFT);
    expect(&view.by_id("workflow-auto-layout")).to_contain_text("Auto layout");
    let tools: Vec<(String, f64, bool)> = view.page.read(
        r#"(ids) => ids.map((id) => {
          const element = document.querySelector(`[data-testid="${id}"]`);
          return [id, element?.getBoundingClientRect().width ?? 0, element ? element.scrollWidth > element.clientWidth : true];
        })"#,
        ["workflow-fit-view", "workflow-auto-layout", "workflow-add-task"],
    );
    // One width that is more than any of the words needs, in the font of each system.
    let too_long: Vec<_> = tools.iter().filter(|(.., is_cut)| *is_cut).collect();
    assert!(too_long.is_empty(), "{too_long:?}");
    let widths = tools.iter().map(|(_, width, _)| *width);
    let least = widths.clone().fold(f64::INFINITY, f64::min);
    let most = widths.fold(0.0, f64::max);
    assert!(least > 0.0, "{tools:?}");
    assert!(most - least <= 1.0, "{tools:?}");

    // Start alone is filled. The main button of the canvas and that of the inspector have a tint, and Find is plain.
    expect(&view.by_id("workflow-open-task")).to_be_visible();
    let accent = view.color("accent-fg");
    let filled = view.color("accent-emphasis");
    let raised = view.color("surface-raised");
    let background_of = |id: &str| style_of(&view.by_id(id), "backgroundColor");
    let color_of = |id: &str| style_of(&view.by_id(id), "color");
    assert_eq!(background_of("workflow-start"), filled);
    for id in ["workflow-add-task", "workflow-open-task"] {
        assert_eq!(color_of(id), accent, "{id}");
        let background = background_of(id);
        assert_ne!(background, filled, "{id}");
        assert_ne!(background, raised, "{id}");
        // A tint that no style sheet has would be nothing at all.
        assert_ne!(background, NO_FILL, "{id}");
    }
    assert_ne!(color_of("workflow-find"), accent);
}

/// Add task is in the right corner and the other tools in the left one, so they come near each other only on a narrow canvas.
pub fn tools_at_each_width() {
    let view = View::open(&wide_draft(), DRAFT);
    // The width of the canvas and its right edge, the right edge of the tools at the left, both edges of Add task, and whether the
    // tools show their words.
    let read = || -> ([f64; 5], bool) {
        view.page.read(
            r#"() => {
              const box = (id) => document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect();
              const canvas = box('workflow-canvas');
              const addTask = box('workflow-add-task');
              const label = document.querySelector('[data-testid="workflow-auto-layout"] span');
              return [
                [canvas.width, canvas.right, box('workflow-auto-layout').right, addTask.left, addTask.right],
                label !== null && getComputedStyle(label).display !== 'none',
              ];
            }"#,
            (),
        )
    };
    for width in [2000, 1700, 1500, 1340, 1200, 1000, 900] {
        view.page.set_viewport_size(width, 950);
        let has_settled = || {
            let ([canvas, ..], has_words) = read();
            has_words == (canvas >= 480.0)
        };
        poll(has_settled).to_be(true);
        let ([canvas, canvas_right, tools_right, add_left, add_right], _) = read();
        let at = format!("a window of {width}, a canvas of {canvas}");
        assert!(tools_right < add_left, "{at}: {tools_right} {add_left}");
        assert!(
            canvas_right - add_right < 24.0,
            "{at}: {canvas_right} {add_right}"
        );
    }
    // Without its words a tool keeps its name.
    expect(&view.by_id("workflow-fit-view")).to_have_attribute("aria-label", "Fit view");
    expect(&view.by_id("workflow-auto-layout")).to_have_attribute("aria-label", "Auto layout");
    expect(&view.by_id("workflow-add-task")).to_contain_text("Add task");
}

pub fn find_task() {
    let view = View::running();
    let shown = view
        .page
        .locator(r#"[data-testid="workflow-canvas-card"]:visible"#);
    let rows = view.by_id("workflow-run-order-row");
    let find = view.by_id("workflow-find");
    expect(&shown).to_have_count(9);
    // The order of the run is there while no task is selected.
    view.click_empty_canvas();
    expect(&view.selected_card()).to_have_count(0);
    find.fill("budget");
    // Five titles have the word.
    expect(&rows).to_have_count(5);
    expect(&shown).to_have_count(5);
    // A number is that task alone.
    find.fill("#411");
    expect(&rows).to_have_count(1);
}
