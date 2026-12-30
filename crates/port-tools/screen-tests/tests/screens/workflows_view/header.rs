//! The header of an open workflow: the way back, its name, the button that pauses it, how far it is, and what stays of all that in a
//! narrow window.
use serde_json::json;

use super::{RUNNING, View, both_seed, one_works_one_asks, running_seed, style_of, width_of};
use crate::app::settle_frames;
use crate::expect::expect;
use crate::locator::{Find, Role};
use crate::values::assert_matches;
use crate::workflow_seed::WorkflowSeed;
use crate::workflows_page::workflow_row;

const WIDE: u32 = 1700;
/// The least width of the app's window.
const NARROW: u32 = 964;

/// The running workflow in a wide window, with a sidebar that takes much of it.
fn wide_seed() -> WorkflowSeed {
    let mut seed = running_seed();
    seed.size = Some((WIDE, 950));
    seed.config["sidebar"]["width"] = json!(400);
    seed
}

pub fn rail_mark() {
    let view = View::running();
    let mark = view.by_id("app-rail-workflows-mark");
    expect(&mark).to_have_attribute("data-tone", "working");
    assert_eq!(style_of(&mark, "color"), view.color("active"));

    view.by_id("workflow-pause").click();
    expect(&view.by_id("workflow-resume")).to_be_visible();
    expect(&mark).to_have_attribute("data-tone", "quiet");

    view.by_id("workflow-resume").click();
    expect(&mark).to_have_attribute("data-tone", "working");
}

pub fn mark_of_any() {
    let view = View::open(&both_seed(), RUNNING);
    expect(&view.by_id("app-rail-workflows-mark")).to_have_attribute("data-tone", "working");
    view.by_id("workflows-back").click();
    expect(&view.by_id("workflows-row")).to_have_count(2);
    expect(&view.by_id("workflows-running-count")).to_have_text("1");
    expect(&view.by_id("workflows-draft-count")).to_have_text("1");
}

pub fn running() {
    let view = View::open(&one_works_one_asks(), RUNNING);
    let name = view.by_id("workflow-name");
    let pause = view.by_id("workflow-pause");
    let resume = view.by_id("workflow-resume");
    expect(&name).to_contain_text(RUNNING);
    expect(&pause).to_have_attribute("aria-label", "Running. Pause workflow");
    // The words on the button change with the width, and its name does not.
    expect(&pause).to_have_accessible_name("Running. Pause workflow");
    name.click();
    expect(&view.by_id("workflow-rename")).to_have_accessible_name("Rename");
    expect(&view.by_id("workflow-delete")).to_have_accessible_name("Delete workflow");
    view.page.press("Escape");
    expect(&view.by_id("workflow-name-menu")).to_have_count(0);

    // One dot for each task, which shows what its agent does.
    let pill = view.by_id("workflow-progress-pill");
    let dots = |state: &str| pill.locator(&format!(r#"i[data-bar="{state}"]"#));
    expect(&view.by_id("workflow-progress-count")).to_have_text("2/9");
    expect(&pill).to_have_accessible_name("2 of 9 tasks done, 1 working, 1 waiting on you");
    expect(&dots("done")).to_have_count(2);
    expect(&dots("working")).to_have_count(1);
    expect(&dots("needs-you")).to_have_count(1);
    expect(&dots("idle")).to_have_count(5);
    let done = style_of(&dots("done").first(), "backgroundColor");
    assert_eq!(done, view.color("active"));
    let waiting = style_of(&dots("needs-you"), "backgroundColor");
    assert_eq!(waiting, view.color("attention"));
    // All dots that breathe began at the start of the page, so they breathe together.
    let starts = dots("working")
        .evaluate("(element) => element.getAnimations().map((animation) => animation.startTime)");
    assert_matches(&starts, &json!([0]));

    // Pause and Resume take each other's place, and nothing beside them moves.
    let pause_area = pause.bounding_box();
    let pill_area = pill.bounding_box();
    pause.click();
    expect(&resume).to_be_visible();
    let resume_area = resume.bounding_box();
    let is_near = |one: f64, other: f64| (one - other).abs() <= 1.0;
    assert!(
        is_near(resume_area.x, pause_area.x),
        "{resume_area:?} {pause_area:?}"
    );
    assert!(
        is_near(resume_area.width, pause_area.width),
        "{resume_area:?} {pause_area:?}"
    );
    let pill_now = pill.bounding_box();
    assert!(
        is_near(pill_now.x, pill_area.x),
        "{pill_now:?} {pill_area:?}"
    );
    // A hidden word holds the width, and is no part of the name.
    expect(&resume).to_have_accessible_name("Resume");
    resume.click();
    expect(&pause).to_be_visible();
}

pub fn every_width() {
    let view = View::open(&wide_seed(), RUNNING);
    let text = view.by_id("workflow-header").inner_text();
    for label in ["Workflows", "Running", "2/9"] {
        assert!(text.contains(label), "{label} is not in {text:?}");
    }

    // As long as the way back has a word to give up, the name keeps its width, or this much of a long one.
    let name_floor = width_of(&view.by_id("workflow-name")).min(120.0);
    let mut broken: Vec<String> = Vec::new();
    let mut first_height = None;
    for width in (NARROW..=WIDE).step_by(20) {
        view.page.set_viewport_size(width, 700);
        // The page chooses its words a frame after the change.
        settle_frames(&view.page, 3);
        let (height, past_edge, name, step): (f64, Vec<String>, f64, i32) = view.page.read(
            r#"() => {
              const find = (id) => document.querySelector(`[data-testid="${id}"]`);
              const header = find('workflow-header').getBoundingClientRect();
              const ids = ['workflow-crumb-origin', 'workflows-back', 'workflow-name',
                'workflow-pause', 'workflow-progress-pill', 'workflow-find'];
              const pastEdge = ids.filter((id) => {
                const element = find(id);
                return element !== null && Math.round(element.getBoundingClientRect().right) > Math.round(header.right) + 1;
              });
              const step = Number(find('workflow-breadcrumb')?.getAttribute('data-crumb-step') ?? '-1');
              return [Math.round(header.height), pastEdge, find('workflow-name').getBoundingClientRect().width, step];
            }"#,
            (),
        );
        let usual = *first_height.get_or_insert(height);
        if (height - usual).abs() > 1.0 {
            broken.push(format!("{width}: the header is {height} high, not {usual}"));
        }
        for id in past_edge {
            broken.push(format!("{width}: {id} ends past the edge of the header"));
        }
        if step < 2 && name < name_floor - 1.0 {
            broken.push(format!(
                "{width}: the name has {name} of {name_floor} at step {step}"
            ));
        }
    }
    assert_eq!(broken, Vec::<String>::new());
}

pub fn breadcrumb_words() {
    let long_name = "kangentic-platform-services-monorepo";
    let mut seed = wide_seed();
    seed.project = json!({ "name": long_name, "path": "/mock/kangentic" });
    let view = View::open(&seed, RUNNING);
    let crumbs = view.by_id("workflow-breadcrumb");
    let origin = view.by_id("workflow-crumb-origin");
    let origin_word = origin.locator("[data-crumb-origin-word]");
    let workflows = view.by_id("workflows-back");
    // A tip with the same words as the name of its button is no description, so each is read while it is open.
    let tip = view.page.get_by_role(&Role::of("tooltip"));

    // Wide: both words are there, and the long one is cut.
    expect(&crumbs).to_have_attribute("data-crumb-step", "0");
    expect(&origin_word).to_be_visible();
    let width = width_of(&origin_word);
    assert!(width <= 221.0, "{width}");
    let is_cut = origin_word.evaluate("(element) => element.scrollWidth > element.clientWidth");
    assert_eq!(is_cut, true);
    origin.hover();
    expect(&tip).to_have_text(long_name);

    // Narrow: both words are gone, and each crumb keeps its name and its tip.
    view.page.mouse_move(1.0, 1.0);
    view.page.set_viewport_size(NARROW, 700);
    expect(&crumbs).to_have_attribute("data-crumb-step", "2");
    expect(&origin_word).to_be_hidden();
    expect(&workflows.locator("span")).to_be_hidden();
    expect(&origin).to_have_accessible_name(long_name);
    expect(&workflows).to_have_accessible_name("Workflows");
    workflows.hover();
    expect(&tip).to_have_text("Workflows");
    // Nothing else in the row can shrink, so the name does. This is how far it may.
    let name = width_of(&view.by_id("workflow-name"));
    assert!(name >= 104.0, "{name}");

    view.page.set_viewport_size(WIDE, 700);
    expect(&crumbs).to_have_attribute("data-crumb-step", "0");
    expect(&origin_word).to_be_visible();
}

pub fn first_crumb() {
    let view = View::running();
    let origin = view.by_id("workflow-crumb-origin");
    // No board led here, and the workflow has tasks on the open one.
    expect(&origin).to_have_attribute("data-crumb-kind", "project");
    expect(&origin).to_have_accessible_name("kangentic");
    expect(&view.by_id("workflow-name")).to_have_attribute("aria-current", "page");

    view.by_id("workflows-back").click();
    expect(&view.by_id("workflows-row")).to_have_count(1);
    workflow_row(&view.page, RUNNING)
        .get_by_test_id("workflows-row-name")
        .click();
    expect(&origin).to_have_accessible_name("kangentic");

    origin.click();
    expect(&view.by_id("workflows-view")).to_have_count(0);
    expect(&view.page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_visible();
}
