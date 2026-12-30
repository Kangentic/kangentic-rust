//! The list of a field with choices lies over the form and not in it, so the form cannot cut it off. What it lies outside of still has
//! to know it: a click in the list is no click outside, and the arrow keys find the choices.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_settings, run_id, settle_frames};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Area, Find, Locator, Role};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "model dropdown escapes the task-detail edit form and stays within the viewport",
        escapes_the_form,
    ),
    (
        "portaled model menu matches the trigger width",
        as_wide_as_its_field,
    ),
    (
        "a click inside the portaled menu counts as inside: the Older versions toggle expands without dismissing",
        click_inside,
    ),
    (
        "clicking a portaled option commits the model and closes the menu",
        takes_the_model,
    ),
    (
        "Git tab branch picker portals out of the settings scroller and keeps the trigger width",
        branch_picker,
    ),
    (
        "arrow keys reach the portaled options and the Older versions toggle",
        arrow_keys,
    ),
]);

const WAIT: u64 = 3_000;
/// Two models are behind Older versions: 4.7, because there is a 4.8, and the Haiku of a day.
const MODELS: &str = "window.__mockAgentListOverrides = { claude: { capabilities: {
  effortLevels: ['low', 'medium', 'high', 'xhigh', 'max'],
  supportsModelOverride: true,
  models: [
    'claude-haiku-4-5', 'claude-haiku-4-5-20251001', 'claude-opus-4-7', 'claude-opus-4-8', 'claude-opus-4-8[1m]',
  ],
  modelDisplayNames: {
    'claude-haiku-4-5': 'Haiku 4.5',
    'claude-haiku-4-5-20251001': 'Haiku 4.5',
    'claude-opus-4-7': 'Opus 4.7',
    'claude-opus-4-8': 'Opus 4.8',
    'claude-opus-4-8[1m]': 'Opus 4.8 (1M)',
  },
} } };";

/// The form of a task with the list of models open. The window is so low that the field is near the end of the form, where the list
/// was cut off.
struct Form {
    page: Page,
    input: Locator,
    menu: Locator,
}

impl Form {
    #[track_caller]
    fn open() -> Self {
        let page = OneAgent {
            task: json!({ "title": "Model dropdown clip task" }),
            without_session: true,
            before: MODELS.to_owned(),
            size: Some((1280, 700)),
            ..OneAgent::default()
        }
        .launch();
        // A task without an agent opens as a form.
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .locator("text=Model dropdown clip task")
            .first()
            .click();
        page.get_by_test_id("task-detail-dialog")
            .wait_visible(5_000);
        page.get_by_test_id("task-advanced-toggle").click();
        let input = page.locator(r#"input[data-testid="task-model-override"]"#);
        input.wait_visible(5_000);
        input.click();
        let menu = page.get_by_test_id("task-model-override-menu");
        expect(&menu).timeout(WAIT).to_be_visible();
        Self { page, input, menu }
    }
}

/// Whether both are there, and the second is not inside the first.
#[track_caller]
fn is_outside(page: &Page, around: &str, inner: &str) -> bool {
    page.read(
        "(ids) => {
          const [around, inner] = ids.map((id) => document.querySelector(`[data-testid=\"${id}\"]`));
          return Boolean(around && inner) && !around.contains(inner);
        }",
        [around, inner],
    )
}

/// The list grows as it opens, so its width is right only after that.
#[track_caller]
fn expect_same_width(menu: &Locator, field: Area) {
    poll(|| {
        menu.try_bounding_box()
            .map(|area| (area.width - field.width).abs())
    })
    .timeout(WAIT)
    .until(|apart| apart.is_some_and(|apart| apart <= 2.0));
}

fn escapes_the_form() {
    let Form { page, menu, .. } = Form::open();
    assert!(is_outside(
        &page,
        "task-detail-dialog",
        "task-model-override-menu"
    ));
    let area = present(menu.try_bounding_box(), "place of the list");
    let (_, height) = page.viewport_size();
    assert!(height > 0.0);
    assert!(area.y >= 0.0);
    assert!(area.bottom() <= height + 1.0);

    // Only the last rows were cut off, so it is one of those.
    let last = page.locator(r#"[data-model-option][data-model-id="claude-opus-4-8"]"#);
    expect(&last).to_be_visible();
    let area = present(last.try_bounding_box(), "place of the option");
    assert!(area.bottom() <= height + 1.0);
}

fn as_wide_as_its_field() {
    let Form { input, menu, .. } = Form::open();
    // The border is around the field and its button.
    let field = input.locator("xpath=..");
    expect(&field).to_have_count(1);
    let area = present(field.try_bounding_box(), "place of the field");
    assert!(area.width > 0.0);
    expect_same_width(&menu, area);
}

fn click_inside() {
    let Form { page, menu, .. } = Form::open();
    // An option is no proof. A list that closes for the wrong reason still takes the click, because it is there until its animation is
    // over. This button only makes the list longer.
    let older = page.locator("[data-model-pinned-toggle]");
    expect(&older).to_be_visible();
    older.click();

    settle_frames(&page, 2);
    let moving = || {
        page.evaluate(
            "() => document.getAnimations().filter((one) => (
              one.playState === 'running' && one.effect?.getComputedTiming().iterations !== Infinity
            )).length",
        )
    };
    poll(moving).to_be(0);
    settle_frames(&page, 2);
    expect(&menu).to_be_visible();
    expect(&page.locator("[data-model-pinned-option]").first()).to_be_visible();
}

fn takes_the_model() {
    let Form { page, input, menu } = Form::open();
    page.locator(r#"[data-model-option][data-model-id="claude-opus-4-8"]"#)
        .click();
    expect(&input).to_have_value("Opus 4.8");
    expect(&menu).not().timeout(WAIT).to_be_visible();
}

fn branch_picker() {
    let page = launch_page();
    create_project(&page, &format!("branch-picker-portal-{}", run_id()));
    open_settings(&page);
    page.get_by_role(&Role::exactly("button", "Git")).click();
    let field = page.get_by_test_id("branch-picker-input");
    expect(&field).timeout(WAIT).to_be_visible();
    let area = present(field.try_bounding_box(), "place of the field");
    assert!(area.width > 0.0);

    field.click();
    let menu = page.get_by_test_id("branch-picker-dropdown");
    expect(&menu).timeout(WAIT).to_be_visible();
    assert!(is_outside(
        &page,
        "settings-panel",
        "branch-picker-dropdown"
    ));
    expect_same_width(&menu, area);
    let opened = present(menu.try_bounding_box(), "place of the list");
    assert!((opened.x - area.x).abs() <= 2.0);
}

fn arrow_keys() {
    let Form { page, .. } = Form::open();
    // The first press leaves the field for the list. When it found nothing there, no later one did anything.
    page.press("ArrowDown");
    poll(|| {
        page.evaluate("() => document.activeElement?.getAttribute('data-model-option') ?? null")
    })
    .timeout(WAIT)
    .until(|option| *option != Value::Null);
    // The button for older versions is one of the stops.
    poll(|| {
        page.press("ArrowDown");
        page.evaluate(
            "() => document.activeElement?.hasAttribute('data-model-pinned-toggle') ?? false",
        )
    })
    .timeout(WAIT)
    .to_be(true);
    page.press("Enter");
    expect(&page.locator("[data-model-pinned-option]").first())
        .timeout(WAIT)
        .to_be_visible();
}
