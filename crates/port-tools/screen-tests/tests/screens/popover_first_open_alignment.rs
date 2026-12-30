//! Where a menu opens: below its field and as wide as it, also the first time, and in a low window only as high as there is room.
//!
//! The first time counts, because the menu is measured before it has its width. It once opened hundreds of pixels to the left, and the
//! second time it was right. So each case has a page of its own, where nothing has been open yet.
use serde::Deserialize;
use serde_json::json;

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Area, Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::terminal::{Setup, launch_with_transient, open_transient, usual_window};

pub const FILE: File = File::free(&[
    (
        "Settings > Agent: the agent menu opens under its field on the first open, and again on reopen",
        agent_menu,
    ),
    (
        "Settings > Agent: the model menu opens under its field on the first open",
        model_menu,
    ),
    (
        "Settings > Terminal: the font menu opens under its field on the first open",
        font_menu,
    ),
    (
        "Settings > Git: the default-base-branch dropdown opens under its field on the first open",
        branch_menu,
    ),
    (
        "Settings > Git: in a short window the branch list shrinks and scrolls instead of running past the window bottom",
        branch_menu_in_low_window,
    ),
    (
        "Settings > Agent: in a short window the agent menu caps itself to the room on its side and scrolls",
        agent_menu_in_low_window,
    ),
    (
        "a fixed popover that opens below its trigger publishes the room on that side",
        room_below,
    ),
    (
        "a fixed popover that opens above its trigger publishes the room on that side",
        room_above,
    ),
    (
        "Settings > Agent: in a short window the model menu caps itself to the room on its side and scrolls",
        model_menu_in_low_window,
    ),
    (
        "Settings > Terminal: in a short window the font menu caps itself to the room on its side and scrolls",
        font_menu_in_low_window,
    ),
    (
        "Command Terminal: in a short window the command palette caps itself to the room under its kebab and its list scrolls",
        palette_in_low_window,
    ),
    (
        "Knowledge Graph: in a short window the projects menu caps itself to the room on its side and its list scrolls",
        projects_in_low_window,
    ),
]);

/// Sizes that are no whole number differ a bit between the systems.
const TOLERANCE: f64 = 2.0;
/// What a menu leaves free to the edge of the window.
const EDGE: f64 = 8.0;
/// The same, and what it leaves free to its button.
const EDGE_AND_GAP: f64 = 16.0;
/// So low that the settings scroll. A field at their top then has less room above it than a menu needs.
const LOW_WINDOW: u32 = 330;
/// So many that each list is higher than its menu may be.
const ROWS: usize = 30;

const AGENT: &str = "project-default-agent";
const MODEL: &str = "project-default-model";
const FONT: &str = "terminal-font-family";
const BRANCH: &str = r#"[data-testid="branch-picker-input"]"#;
const BRANCH_MENU: &str = r#"[data-testid="branch-picker-dropdown"]"#;

#[derive(Deserialize)]
struct Edges {
    top: f64,
    bottom: f64,
    left: f64,
}

/// Where an open menu is, and the room that it was told to have.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Geometry {
    window_height: f64,
    window_width: f64,
    trigger: Edges,
    menu: Edges,
    /// Its height without the movement with which it opens.
    menu_height: f64,
    room_height: String,
    room_width: String,
    /// Of what scrolls: the menu or a list in it.
    content_height: f64,
    shown_height: f64,
    scroller_bottom: f64,
}

#[track_caller]
fn launch(project: &str) -> Page {
    let page = launch_page();
    create_project(&page, &format!("{project} {}", run_id()));
    page
}

#[track_caller]
fn open_tab(page: &Page, name: &str) {
    open_settings(page);
    page.get_by_role(&Role::exactly("button", name)).click();
}

fn input_of(page: &Page, id: &str) -> Locator {
    page.locator(&format!(r#"input[data-testid="{id}"]"#))
}

/// The field with the border that the input is in. The menu goes by its place.
fn field_of(page: &Page, id: &str) -> Locator {
    input_of(page, id).locator("xpath=..")
}

fn menu_of(page: &Page, id: &str) -> Locator {
    page.locator(&format!(r#"[data-testid="{id}-menu"]"#))
}

#[track_caller]
fn open_menu(field: &Locator) {
    field
        .locator(r#"button[aria-label="Open dropdown"]"#)
        .click();
}

/// How far the two are apart in one of their measures, once both are drawn.
#[track_caller]
fn difference(field: &Locator, menu: &Locator, measure: fn(Area) -> f64) -> Option<f64> {
    let field = field.try_bounding_box()?;
    let menu = menu.try_bounding_box()?;
    Some((measure(menu) - measure(field)).abs())
}

/// The menu begins where its field begins, and is as wide. It grows a little as it opens, so this looks until it is there.
#[track_caller]
fn expect_aligned(field: &Locator, menu: &Locator) {
    let is_small = |pixels: &Option<f64>| pixels.is_some_and(|pixels| pixels <= TOLERANCE);
    poll(|| difference(field, menu, |area| area.x))
        .timeout(3_000)
        .until(is_small);
    poll(|| difference(field, menu, |area| area.width))
        .timeout(3_000)
        .until(is_small);
}

#[track_caller]
fn expect_menu_under_field(page: &Page, id: &str) {
    let field = field_of(page, id);
    let menu = menu_of(page, id);
    open_menu(&field);
    menu.wait_visible(3_000);
    expect_aligned(&field, &menu);
}

/// Closes it with the button that opened it.
#[track_caller]
fn close_menu(page: &Page, id: &str) {
    field_of(page, id)
        .locator(r#"button[aria-label="Close dropdown"]"#)
        .click();
    menu_of(page, id).wait_hidden(3_000);
}

/// The button of the branches opens and closes their menu by itself.
#[track_caller]
fn expect_branch_menu_under_field(page: &Page) {
    let trigger = page.locator(BRANCH);
    let menu = page.locator(BRANCH_MENU);
    trigger.click();
    menu.wait_visible(3_000);
    expect_aligned(&trigger, &menu);
}

/// The number in a text such as `12.5px`.
#[track_caller]
fn parse_pixels(text: &str) -> f64 {
    let number = text
        .trim()
        .strip_suffix("px")
        .filter(|number| number.starts_with(|first: char| first.is_ascii_digit()))
        .filter(|number| number.ends_with(|last: char| last.is_ascii_digit()))
        .filter(|number| {
            number
                .chars()
                .all(|letter| letter.is_ascii_digit() || letter == '.')
        })
        .and_then(|number| number.parse().ok());
    present(number, &format!("number of pixels in '{text}'"))
}

/// Its place once it was the same twice. A menu goes by where its button is when it opens, and does not follow it.
#[track_caller]
fn steady_box(element: &Locator) -> Area {
    let mut previous = None;
    let steady = poll(|| {
        let current = element.try_bounding_box();
        let is_steady = current == previous;
        previous = current;
        current.filter(|_| is_steady)
    })
    .pauses(&[100])
    .until(Option::is_some);
    steady.expect("it holds still")
}

#[track_caller]
fn set_window_height(page: &Page, height: u32) {
    let (width, _) = page.viewport_size();
    page.set_viewport_size(width as u32, height);
}

/// Makes the window so low that this much is left below the element. Its place differs a bit between the systems, so no height is fixed.
/// Answers how far the element moved with it.
#[track_caller]
fn leave_below(page: &Page, element: &Locator, room: f64) -> f64 {
    let before = steady_box(element);
    set_window_height(page, (before.bottom() + room).round() as u32);
    (steady_box(element).y - before.y).abs()
}

/// The same with the room for a menu, below an element that has to stay where it is.
#[track_caller]
fn shorten_window_under(page: &Page, element: &Locator, room: f64) {
    let moved = leave_below(page, element, EDGE_AND_GAP + room);
    assert!(moved <= TOLERANCE);
}

/// Waits until the menu has grown to its size. What still turns inside it does not count.
#[track_caller]
fn wait_for_entrance(menu: &Locator) {
    menu.evaluate(
        "async (element) => {
          await Promise.all(element.getAnimations().map((animation) => animation.finished.catch(() => undefined)));
        }",
    );
}

/// `scroller` is what scrolls in the menu. Without it, that is the menu itself.
#[track_caller]
fn read_geometry(page: &Page, trigger: &str, menu: &str, scroller: Option<&str>) -> Geometry {
    page.read(
        "(selected) => {
          const trigger = document.querySelector(selected.trigger);
          const menu = document.querySelector(selected.menu);
          if (!trigger || !menu) throw new Error('trigger or menu is not in the page');
          const scroller = selected.scroller ? menu.querySelector(selected.scroller) : menu;
          if (!scroller) throw new Error('the menu has no scroller');
          const edges = (element) => {
            const { top, bottom, left } = element.getBoundingClientRect();
            return { top, bottom, left };
          };
          const style = getComputedStyle(menu);
          return {
            windowHeight: window.innerHeight,
            windowWidth: window.innerWidth,
            trigger: edges(trigger),
            menu: edges(menu),
            menuHeight: menu.offsetHeight,
            roomHeight: style.getPropertyValue('--popover-available-height'),
            roomWidth: style.getPropertyValue('--popover-available-width'),
            contentHeight: scroller.scrollHeight,
            shownHeight: scroller.clientHeight,
            scrollerBottom: edges(scroller).bottom,
          };
        }",
        json!({ "trigger": trigger, "menu": menu, "scroller": scroller }),
    )
}

/// The field of a menu in the settings, for `read_geometry`.
#[track_caller]
fn read_geometry_of(page: &Page, id: &str) -> Geometry {
    read_geometry(
        page,
        &format!(r#"div:has(> input[data-testid="{id}"])"#),
        &format!(r#"[data-testid="{id}-menu"]"#),
        None,
    )
}

/// The menu is as high as the room on its side, and scrolls. `own_height` is how high it may be in a high window.
#[track_caller]
fn expect_in_the_room(geometry: &Geometry, own_height: f64) {
    let room = parse_pixels(&geometry.room_height);
    let (trigger, menu) = (&geometry.trigger, &geometry.menu);
    // Without the room it would be higher than this, and run out of the window. Else the rest says nothing.
    assert!(geometry.content_height > own_height);
    assert!(own_height > room + EDGE + TOLERANCE);

    // It is in the window, and not over its button.
    assert!(menu.top >= -TOLERANCE);
    assert!(menu.bottom <= geometry.window_height + TOLERANCE);
    let is_above = menu.bottom <= trigger.top + TOLERANCE;
    let is_below = menu.top >= trigger.bottom - TOLERANCE;
    assert!(is_above || is_below);

    assert!(geometry.menu_height <= room + TOLERANCE);
    assert!(geometry.content_height > geometry.shown_height);
}

/// The same, and the list in the menu ends where the menu ends. One that did not get lower would be cut off there.
#[track_caller]
fn expect_menu_capped_to_room(geometry: &Geometry, own_height: f64) {
    expect_in_the_room(geometry, own_height);
    assert!(geometry.scroller_bottom <= geometry.menu.bottom + TOLERANCE);
}

/// Names of letters only. A model with a digit in its name would count as a version, and older versions are folded away.
fn sample_names() -> Vec<String> {
    ('a'..='z')
        .flat_map(|first| ('a'..='z').map(move |second| format!("sample-{first}{second}")))
        .take(ROWS)
        .collect()
}

/// Brings a field to the top of the settings, so that there is little room above it too.
#[track_caller]
fn scroll_to_top(input: &Locator) {
    input.evaluate("(element) => { element.scrollIntoView({ block: 'start' }); }");
}

fn agent_menu() {
    let page = launch("PopoverFirstOpen");
    open_tab(&page, "Agent");
    expect(&input_of(&page, AGENT))
        .timeout(3_000)
        .to_be_visible();
    expect_menu_under_field(&page, AGENT);

    close_menu(&page, AGENT);
    expect_menu_under_field(&page, AGENT);
}

fn model_menu() {
    let page = launch("PopoverFirstOpenModel");
    open_tab(&page, "Agent");
    expect(&input_of(&page, MODEL))
        .timeout(3_000)
        .to_be_visible();
    expect_menu_under_field(&page, MODEL);
}

fn font_menu() {
    let page = launch("PopoverFirstOpenFont");
    open_tab(&page, "Terminal");
    expect(&input_of(&page, FONT))
        .timeout(3_000)
        .to_be_visible();
    expect_menu_under_field(&page, FONT);

    close_menu(&page, FONT);
    expect_menu_under_field(&page, FONT);
}

fn branch_menu() {
    let page = launch("PopoverFirstOpenBranch");
    open_tab(&page, "Git");
    let trigger = page.locator(BRANCH);
    expect(&trigger).timeout(3_000).to_be_visible();
    expect_branch_menu_under_field(&page);

    trigger.click();
    page.locator(BRANCH_MENU).wait_hidden(3_000);
    expect_branch_menu_under_field(&page);
}

/// The menu opens while its branches are still read, and fits then. Only afterwards it grows. It opens once here, because the second time it
/// would have its branches at once and open above.
fn branch_menu_in_low_window() {
    let page = launch("BranchShortWindow");
    let branches: Vec<String> = (0..40)
        .map(|number| format!("feature/branch-{number:02}"))
        .collect();
    page.evaluate_with(
        "(names) => {
          window.electronAPI.git.listBranches = async () => names.map((name) => ({ name, local: false }));
        }",
        &branches,
    );
    open_tab(&page, "Git");
    let trigger = page.locator(BRANCH);
    expect(&trigger).timeout(3_000).to_be_visible();
    // More than the menu needs while it reads, and less than it needs with its branches.
    leave_below(&page, &trigger, EDGE_AND_GAP + 150.0);

    trigger.click();
    let menu = page.locator(BRANCH_MENU);
    expect(&menu).timeout(3_000).to_be_visible();
    let last = menu.locator("button").having_text("feature/branch-39");
    expect(&last).timeout(3_000).to_be_attached();
    wait_for_entrance(&menu);

    let geometry = read_geometry(&page, BRANCH, BRANCH_MENU, Some(".overflow-y-auto"));
    let room = parse_pixels(&geometry.room_height);
    let height_without_limit = menu.evaluate(
        "(element) => {
          const list = element.querySelector('.overflow-y-auto');
          if (!list) throw new Error('the menu has no list');
          const borders = element.offsetHeight - element.clientHeight;
          const listHeight = Math.min(list.scrollHeight, parseFloat(getComputedStyle(list).maxHeight));
          return element.firstElementChild.offsetHeight + listHeight + borders;
        }",
    );
    let height_without_limit = height_without_limit.as_f64().expect("a height");
    // It opened below, and would not fit there. Else the rest says nothing.
    assert!(geometry.menu.top >= geometry.trigger.bottom - TOLERANCE);
    assert!(height_without_limit > room + EDGE + TOLERANCE);

    assert!(geometry.menu.bottom <= geometry.window_height + TOLERANCE);
    assert!(geometry.menu_height <= room + TOLERANCE);
    assert!(geometry.content_height > geometry.shown_height);
}

fn agent_menu_in_low_window() {
    let page = launch("ComboboxShortWindow");
    set_window_height(&page, LOW_WINDOW);
    open_tab(&page, "Agent");
    let input = input_of(&page, AGENT);
    expect(&input).timeout(3_000).to_be_visible();
    scroll_to_top(&input);
    let field = field_of(&page, AGENT);
    steady_box(&field);

    open_menu(&field);
    let menu = menu_of(&page, AGENT);
    expect(&menu).timeout(3_000).to_be_visible();
    wait_for_entrance(&menu);
    expect_in_the_room(&read_geometry_of(&page, AGENT), 192.0);
}

/// Opens the menu of the branches, and reads where it is and how high and wide its room is. With `room` the window is made lower first.
#[track_caller]
fn open_branches(project: &str, room: Option<f64>) -> (Geometry, f64, f64) {
    let page = launch(project);
    open_tab(&page, "Git");
    let trigger = page.locator(BRANCH);
    expect(&trigger).timeout(3_000).to_be_visible();
    if let Some(room) = room {
        leave_below(&page, &trigger, room);
    }
    trigger.click();
    let menu = page.locator(BRANCH_MENU);
    expect(&menu).timeout(3_000).to_be_visible();
    wait_for_entrance(&menu);

    let geometry = read_geometry(&page, BRANCH, BRANCH_MENU, None);
    let height = parse_pixels(&geometry.room_height);
    let width = parse_pixels(&geometry.room_width);
    (geometry, height, width)
}

/// The menu begins where its button begins, so its room goes from there to the right edge of the window.
#[track_caller]
fn expect_room_to_the_right(geometry: &Geometry, width: f64) {
    let left = geometry.trigger.left;
    assert!((geometry.menu.left - left).abs() <= TOLERANCE);
    assert!(width >= 0.0);
    assert!((width - (geometry.window_width - left - EDGE)).abs() <= TOLERANCE);
}

fn room_below() {
    let (geometry, height, width) = open_branches("PublishedRoom below", None);
    let bottom = geometry.trigger.bottom;
    assert!(geometry.menu.top >= bottom - TOLERANCE);
    assert!(height > 0.0);
    assert!((height - (geometry.window_height - bottom - EDGE_AND_GAP)).abs() <= TOLERANCE);
    expect_room_to_the_right(&geometry, width);
}

/// Below the button there is less room than the menu needs while it reads its branches.
fn room_above() {
    let (geometry, height, width) = open_branches("PublishedRoom above", Some(EDGE + 40.0));
    let top = geometry.trigger.top;
    assert!(geometry.menu.bottom <= top + TOLERANCE);
    assert!(height > 0.0);
    assert!((height - (top - EDGE_AND_GAP)).abs() <= TOLERANCE);
    expect_room_to_the_right(&geometry, width);
}

fn model_menu_in_low_window() {
    let page = launch("ModelShortWindow");
    // The efforts and the choice of a model have to stand here too. Without them a row would be missing, and the field somewhere else.
    page.evaluate_with(
        "async (models) => {
          const effortLevels = ['low', 'medium', 'high', 'xhigh', 'max'];
          window.__mockAgentListOverrides = { claude: { capabilities: { effortLevels, supportsModelOverride: true, models } } };
          await window.__zustandStores.config.getState().loadAgentList(true);
        }",
        sample_names(),
    );
    set_window_height(&page, LOW_WINDOW);
    open_tab(&page, "Agent");
    let input = input_of(&page, MODEL);
    expect(&input).timeout(3_000).to_be_visible();
    scroll_to_top(&input);
    let field = field_of(&page, MODEL);
    shorten_window_under(&page, &field, 100.0);

    open_menu(&field);
    let menu = menu_of(&page, MODEL);
    expect(&menu).timeout(3_000).to_be_visible();
    expect(&menu.locator("[data-model-option]")).to_have_count(ROWS);
    wait_for_entrance(&menu);
    expect_menu_capped_to_room(&read_geometry_of(&page, MODEL), 256.0);
}

fn font_menu_in_low_window() {
    let page = launch("FontShortWindow");
    // Before the settings open. They ask for the fonts once.
    page.evaluate_with(
        "(names) => { window.electronAPI.font.getAvailable = async () => names.map((name) => `Font ${name}`); }",
        sample_names(),
    );
    set_window_height(&page, LOW_WINDOW);
    open_tab(&page, "Terminal");
    let input = input_of(&page, FONT);
    expect(&input).timeout(3_000).to_be_visible();
    scroll_to_top(&input);
    let field = field_of(&page, FONT);
    shorten_window_under(&page, &field, 100.0);

    open_menu(&field);
    let menu = menu_of(&page, FONT);
    expect(&menu).timeout(3_000).to_be_visible();
    expect(&menu.locator("[data-font-option]")).to_have_count(ROWS);
    wait_for_entrance(&menu);
    expect_menu_capped_to_room(&read_geometry_of(&page, FONT), 192.0);
}

/// The commands come only after the menu has opened, so it grows then.
fn palette_in_low_window() {
    let session = "palette-short-window-session";
    let setup = Setup::new("palette-short-window", "Palette Short Window", session);
    let page = launch_with_transient(&usual_window(), &setup);
    page.evaluate_with(
        "(names) => {
          window.electronAPI.agent.listCommands = async () => names.map((name) => ({
            name, displayName: `/${name}`, description: `Sample command ${name}`, argumentHint: '', source: 'command',
          }));
        }",
        sample_names(),
    );
    let window = open_transient(&page, session);
    // Over the whole page, so that its head stays where it is when the page gets lower.
    page.get_by_test_id("command-terminal-panel-maximize")
        .click();
    expect(&page.get_by_test_id("command-terminal-panel"))
        .to_have_attribute("data-maximized", "true");
    let actions = window.locator(r#"button[aria-label="Actions"]"#);
    // The menu goes by the place of what is around the button.
    let around = r#"div:has(> div > button[aria-label="Actions"])"#;
    expect(&actions).timeout(3_000).to_be_visible();
    shorten_window_under(&page, &window.locator(around), 150.0);

    actions.click();
    page.get_by_role(&Role::exactly("button", "Commands"))
        .click();
    let menu_selector = r#"[data-testid="command-palette-popover"]"#;
    let palette = page.locator(menu_selector);
    expect(&palette).timeout(3_000).to_be_visible();
    expect(&palette.locator("[data-command-item]")).to_have_count(ROWS);
    wait_for_entrance(&palette);

    let trigger = format!(r#"[data-testid="command-terminal-window"] {around}"#);
    let geometry = read_geometry(&page, &trigger, menu_selector, Some(".overflow-y-auto"));
    assert!(geometry.menu.top >= geometry.trigger.bottom - TOLERANCE);
    expect_menu_capped_to_room(&geometry, 300.0);
}

fn projects_in_low_window() {
    let page = launch("ProjectsShortWindow");
    page.evaluate_with(
        include_str!("seeds/popover_first_open_alignment_projects.js").trim_end(),
        ROWS,
    );
    page.locator(r#"[data-testid="knowledge-graph-button"]"#)
        .click();
    let trigger_selector = r#"[data-testid="knowledge-graph-projects"]"#;
    let trigger = page.locator(trigger_selector);
    expect(&trigger).timeout(10_000).to_be_visible();
    shorten_window_under(&page, &trigger, 160.0);

    trigger.click();
    let menu_selector = r#"[data-testid="knowledge-graph-projects-menu"]"#;
    let menu = page.locator(menu_selector);
    expect(&menu).timeout(3_000).to_be_visible();
    expect(&menu.locator(r#"[data-testid="knowledge-graph-projects-row"]"#)).to_have_count(ROWS);
    wait_for_entrance(&menu);

    let geometry = read_geometry(
        &page,
        trigger_selector,
        menu_selector,
        Some(r#"[role="listbox"]"#),
    );
    expect_menu_capped_to_room(&geometry, 416.0);
}
