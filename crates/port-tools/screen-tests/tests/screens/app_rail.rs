//! The narrow column at the left edge of the window, with one button for each part of the app. Without these tests a button can open the
//! wrong page, lie under something else where no click reaches it, or say that it is on while its page is closed.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, WINDOW_FLOOR, fill, launch_page, launch_seeded};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "with no project registered Projects is disabled until a page shows, where it is the way back",
        without_projects,
    ),
    (
        "the project panel header is the toolbar row's height with and without a project open",
        height_of_header,
    ),
    (
        "the app rail names every feature, opens each, stays in reach, and goes back to the board",
        whole_rail,
    ),
]);

const PROJECTS: &str = "app-rail-projects";
const MONITOR: &str = "agent-monitor-button";
const GRAPH: &str = "knowledge-graph-button";
const USAGE: &str = "usage-stats-button";
const WORKFLOWS: &str = "app-rail-workflows";
const FIND: &str = "open-search-button";
const TERMINAL: &str = "app-rail-command-terminal";
const UPDATE: &str = "update-available-button";
const NEWS: &str = "announcements-button";
const SETTINGS: &str = "settings-button";
/// The button of the toolbar that does the same as `TERMINAL`.
const TOOLBAR_TERMINAL: &str = "board-command-terminal";

/// Each button that is always there, with the word it shows.
const NAMED_ITEMS: [(&str, &str); 10] = [
    (PROJECTS, "Projects"),
    (MONITOR, "Monitor"),
    (GRAPH, "Graph"),
    (USAGE, "Usage"),
    (WORKFLOWS, "Workflows"),
    (FIND, "Find"),
    (TERMINAL, "Terminal"),
    (UPDATE, "Update"),
    (NEWS, "News"),
    (SETTINGS, "Settings"),
];

/// A page that can also open in a window of its own.
struct View {
    button: &'static str,
    page: &'static str,
    header: &'static str,
    pop_out: &'static str,
}

const VIEWS: [View; 4] = [
    View {
        button: MONITOR,
        page: "monitor-page",
        header: "surface-header-monitor",
        pop_out: "pop-out-button-monitor",
    },
    View {
        button: GRAPH,
        page: "knowledge-graph-page",
        header: "surface-header-knowledge-graph",
        pop_out: "pop-out-button-knowledge-graph",
    },
    View {
        button: USAGE,
        page: "stats-page",
        header: "surface-header-stats",
        pop_out: "pop-out-button-stats",
    },
    View {
        button: WORKFLOWS,
        page: "workflows-page",
        header: "surface-header-workflows",
        pop_out: "pop-out-button-workflows",
    },
];

/// Where an element lies in the window, from top to bottom.
#[derive(Debug, Deserialize)]
struct Edges {
    top: f64,
    bottom: f64,
    height: f64,
}

/// How far the settings lie from the rail and from the right edge of the window.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Room {
    gap: f64,
    right_room: f64,
}

/// One project with a running task. `open_project` is a text of JavaScript: the id of the open project, or null.
#[track_caller]
fn launch(open_project: &str) -> Page {
    launch_seeded(&fill(
        include_str!("seeds/app_rail.js"),
        &[("OPEN_PROJECT", open_project)],
    ))
}

/// Whether nothing covers the middle of the element.
#[track_caller]
fn is_reachable(page: &Page, id: &str) -> bool {
    page.read(
        r#"(id) => {
          const element = document.querySelector(`[data-testid="${id}"]`);
          if (!element) return false;
          const rect = element.getBoundingClientRect();
          const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
          return hit !== null && element.contains(hit);
        }"#,
        id,
    )
}

/// Reads the edges right now, without a wait for the element.
#[track_caller]
fn edges(page: &Page, id: &str) -> Edges {
    let found: Option<Edges> = page.read(
        r#"(id) => {
          const rect = document.querySelector(`[data-testid="${id}"]`)?.getBoundingClientRect();
          return rect ? { top: rect.top, bottom: rect.bottom, height: rect.height } : null;
        }"#,
        id,
    );
    let Some(found) = found else {
        panic!("{id} is not on the page");
    };
    found
}

/// These rows are whole pixels on every system. With one pixel of room, a doubled line would pass.
#[track_caller]
fn assert_same_line(one: f64, other: f64, what: &str) {
    assert!((one - other).abs() <= 0.5, "{what}: {one} and {other}");
}

#[track_caller]
fn expect_lit(page: &Page, id: &str, is_lit: bool) {
    let wanted = if is_lit { "true" } else { "false" };
    expect(&page.get_by_test_id(id)).to_have_attribute("data-active", wanted);
}

#[track_caller]
fn expect_described(page: &Page, id: &str, description: &str) {
    expect(&page.get_by_test_id(id)).to_have_accessible_description(pattern(description, ""));
}

#[track_caller]
fn expect_shown(page: &Page, id: &str) {
    expect(&page.get_by_test_id(id)).to_be_visible();
}

#[track_caller]
fn expect_gone(page: &Page, id: &str) {
    expect(&page.get_by_test_id(id)).to_have_count(0);
}

#[track_caller]
fn click(page: &Page, id: &str) {
    page.get_by_test_id(id).click();
}

#[track_caller]
fn open_settings_panel(page: &Page) {
    click(page, SETTINGS);
    expect_shown(page, "settings-panel");
}

fn without_projects() {
    let page = launch_page();
    let projects = page.get_by_test_id(PROJECTS);
    expect(&projects).to_be_visible();
    expect(&projects).to_be_disabled();

    click(&page, MONITOR);
    expect_shown(&page, "monitor-page");
    expect(&projects).to_be_enabled();
    expect_described(&page, PROJECTS, "^Back to the board");

    projects.click();
    expect_gone(&page, "monitor-page");
    expect(&projects).to_be_disabled();
}

/// Each is held to the same number, 51 pixels, and not only to the other one. So a change of both is seen too.
fn height_of_header() {
    let page = launch("null");
    let toolbar = page.get_by_test_id("view-toggle");
    expect_shown(&page, "project-sidebar-header");
    expect(&toolbar).to_have_count(0);
    let alone = edges(&page, "project-sidebar-header");
    assert!(
        (alone.height - 51.0).abs() <= 1.0,
        "the header without a board: {alone:?}"
    );

    click(&page, "project-row-rail-proj");
    expect(&toolbar).to_be_visible();
    let header = edges(&page, "project-sidebar-header");
    let toolbar = edges(&page, "view-toggle");
    assert!(
        (toolbar.height - 51.0).abs() <= 1.0,
        "the toolbar: {toolbar:?}"
    );
    assert!(
        (header.height - alone.height).abs() <= 1.0,
        "opening a project changes the header: {alone:?}, {header:?}"
    );
    assert!(
        (header.bottom - toolbar.bottom).abs() <= 1.0,
        "the header and the toolbar end on two lines: {header:?}, {toolbar:?}"
    );
}

/// The parts follow each other on one page. Each leaves the board as the next one needs it.
fn whole_rail() {
    set_timeout(60_000);
    let page = launch("'rail-proj'");
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);

    names_and_looks(&page);
    lines_beside_the_rail(&page);
    fits_the_smallest_window(&page);
    projects_and_its_panel(&page);
    from_page_to_page(&page);
    back_to_the_board(&page);
    news(&page);
    one_page_at_a_time(&page);
    find_and_settings(&page);
    rail_beside_settings(&page);
    rail_beside_a_maximized_window(&page);
    running_terminals(&page);
    rail_beside_the_terminal(&page);
    terminal_closes_settings(&page);
    updates(&page);
    gap_of_a_low_window(&page);
    very_low_window(&page);
}

/// The colors of a button.
#[track_caller]
fn look(page: &Page, id: &str) -> Value {
    page.get_by_test_id(id).evaluate(
        "(element) => {
          const style = getComputedStyle(element);
          return `${style.backgroundColor} ${style.color}`;
        }",
    )
}

fn names_and_looks(page: &Page) {
    expect_shown(page, "app-rail");
    for (id, name) in NAMED_ITEMS {
        expect(&page.get_by_test_id(id)).to_contain_text(name);
    }
    // Without the slow change of the colors, each look is the final one.
    page.evaluate(
        r#"() => {
          const style = document.createElement('style');
          style.id = 'no-transition';
          style.textContent = '[data-testid="app-rail"] button { transition: none !important; }';
          document.head.append(style);
        }"#,
    );
    let resting = look(page, MONITOR);
    page.get_by_test_id(MONITOR).hover();
    let hovered = look(page, MONITOR);
    assert_ne!(hovered, resting, "the mouse does not change the button");
    assert_ne!(
        hovered,
        look(page, PROJECTS),
        "a button under the mouse looks like the lit one"
    );
    shape_of_the_lit_button(page);
    tip_beside_the_rail(page);

    page.mouse_move(600.0, 400.0);
    page.evaluate("() => { document.getElementById('no-transition').remove(); }");
    // The Command Terminal has its button in the toolbar. The title bar has none for it, and none of the rail.
    expect(&page.get_by_test_id(TOOLBAR_TERMINAL)).to_contain_text("Command Terminal");
    let title_bar = page.get_by_test_id("titlebar-actions");
    expect(&title_bar.get_by_role(&Role::named("button", "Command Terminal"))).to_have_count(0);
    expect(&title_bar.get_by_test_id(SETTINGS)).to_have_count(0);
}

fn shape_of_the_lit_button(page: &Page) {
    let shape = page.evaluate(
        r#"() => {
          const rail = document.querySelector('[data-testid="app-rail"]');
          const lit = document.querySelector('[data-testid="app-rail-projects"]');
          if (rail === null || lit === null) return null;
          return {
            difference: Math.abs(lit.getBoundingClientRect().width - rail.clientWidth),
            radius: getComputedStyle(lit).borderTopLeftRadius,
          };
        }"#,
    );
    assert_ne!(shape, Value::Null);
    assert!(
        shape["difference"]
            .as_f64()
            .is_some_and(|difference| difference <= 1.0),
        "the lit button is not as wide as the rail: {shape}"
    );
    assert_eq!(shape["radius"], "0px", "the lit button has round corners");
}

/// Above its button, a tip would cover the next one.
fn tip_beside_the_rail(page: &Page) {
    let tip = page.locator("[data-tooltip]");
    expect(&tip).to_be_visible();
    expect(&tip).to_have_attribute("data-side", "right");
    let covers = page.evaluate(
        r#"() => {
          const tip = document.querySelector('[data-tooltip]')?.getBoundingClientRect();
          const rail = document.querySelector('[data-testid="app-rail"]')?.getBoundingClientRect();
          return tip === undefined || rail === undefined || tip.left < rail.right - 8;
        }"#,
    );
    assert_eq!(covers, false, "the tip lies over the rail");
}

fn lines_beside_the_rail(page: &Page) {
    let rail = edges(page, "app-rail");
    let projects = edges(page, PROJECTS);
    let settings = edges(page, SETTINGS);
    let header = edges(page, "project-sidebar-header");
    let toolbar = edges(page, "view-toggle");
    let footer = edges(page, "sidebar-footer");
    assert_same_line(projects.top, rail.top, "Projects and the title bar");
    assert_same_line(projects.bottom, header.bottom, "Projects and the header");
    assert_same_line(projects.bottom, toolbar.bottom, "Projects and the toolbar");
    assert_same_line(settings.top, footer.top, "Settings and the footer");
    assert_same_line(settings.bottom, rail.bottom, "Settings and the rail's end");

    let pages = VIEWS
        .iter()
        .map(|view| (view.button, view.page, view.header))
        .chain([
            (NEWS, "announcements-page", "announcements-header"),
            (UPDATE, "updates-page", "updates-header"),
        ]);
    for (button, shown, header) in pages {
        click(page, button);
        expect_shown(page, shown);
        let line = edges(page, header);
        assert_same_line(line.top, rail.top, &format!("the top of {header}"));
        assert_same_line(
            line.bottom,
            projects.bottom,
            &format!("the end of {header}"),
        );
    }
    click(page, PROJECTS);
    expect_gone(page, "updates-page");
}

/// A button below the end of the rail would be cut off.
fn fits_the_smallest_window(page: &Page) {
    page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
    let rail = page.get_by_test_id("app-rail").bounding_box();
    for (id, _) in NAMED_ITEMS {
        let button = page.get_by_test_id(id).bounding_box();
        assert!(
            button.bottom() <= rail.bottom() + 1.0,
            "{id} ends below the rail"
        );
        assert!(is_reachable(page, id), "{id} is covered in a small window");
    }
    page.set_viewport_size(WINDOW.0, WINDOW.1);
}

fn projects_and_its_panel(page: &Page) {
    let sidebar = page.get_by_test_id("sidebar-area");
    let inside = page
        .locator(r#"[data-testid="sidebar-area"] > div"#)
        .first();
    let handle = page.get_by_test_id("sidebar-resize-handle");
    let width =
        || sidebar.evaluate("(element) => Math.round(element.getBoundingClientRect().width)");
    expect(&sidebar).to_have_attribute("data-open", "true");
    expect_lit(page, PROJECTS, true);
    expect_described(page, PROJECTS, "^Hide projects");
    expect(&handle).to_have_count(1);
    expect(&inside).not().to_have_some_attribute("inert");
    let open_width = width();

    click(page, PROJECTS);
    expect(&sidebar).to_have_attribute("data-open", "false");
    poll(width).to_be(0);
    expect_described(page, PROJECTS, "^Show projects");
    // Tab must not reach what nobody sees, and there is no edge to drag.
    expect(&inside).to_have_attribute("inert", "");
    expect(&handle).to_have_count(0);

    click(page, PROJECTS);
    expect(&sidebar).to_have_attribute("data-open", "true");
    expect(&inside).not().to_have_some_attribute("inert");
    expect(&handle).to_have_count(1);
    // While the panel gets wider, its own button can move away under the click.
    poll(width).to_be(open_width);
    click(page, "sidebar-collapse-button");
    expect(&sidebar).to_have_attribute("data-open", "false");
    click(page, PROJECTS);
    expect(&sidebar).to_have_attribute("data-open", "true");
}

fn from_page_to_page(page: &Page) {
    click(page, MONITOR);
    expect_shown(page, "monitor-page");
    expect_lit(page, MONITOR, true);
    expect_lit(page, PROJECTS, false);
    expect_described(page, PROJECTS, "^Back to the board");
    assert!(is_reachable(page, GRAPH), "the Monitor covers Graph");

    click(page, GRAPH);
    expect_shown(page, "knowledge-graph-page");
    expect_gone(page, "monitor-page");
    expect_lit(page, GRAPH, true);
    expect_lit(page, MONITOR, false);
}

fn back_to_the_board(page: &Page) {
    click(page, USAGE);
    expect_shown(page, "stats-page");
    expect_lit(page, USAGE, true);
    expect_gone(page, "knowledge-graph-page");
    expect(&page.get_by_test_id("pop-out-button-stats")).to_have_text("Open in new window");

    click(page, PROJECTS);
    expect_gone(page, "stats-page");
    expect_lit(page, USAGE, false);
    expect_lit(page, PROJECTS, true);
    // The way back leaves the list of projects open.
    expect(&page.get_by_test_id("sidebar-area")).to_have_attribute("data-open", "true");
}

fn news(page: &Page) {
    click(page, NEWS);
    expect_shown(page, "announcements-page");
    expect_lit(page, NEWS, true);
    click(page, PROJECTS);
    expect_gone(page, "announcements-page");
    expect_lit(page, NEWS, false);
}

/// Clicks on a button, and reads the animation of its page as soon as it is there. That has to be within a few turns of the page, so
/// that a page that slides in is seen while it does.
#[track_caller]
fn animation_on_open(page: &Page, button: &str, opened: &str) -> Value {
    page.evaluate_with(
        r#"async ([button, opened]) => {
          document.querySelector(`[data-testid="${button}"]`)?.click();
          let content = null;
          for (let turn = 0; turn < 10 && content === null; turn += 1) {
            await new Promise((resolve) => setTimeout(resolve, 0));
            content = document.querySelector(`[data-testid="${opened}"]`)?.firstElementChild ?? null;
          }
          return content ? getComputedStyle(content).animationName : 'not mounted';
        }"#,
        [button, opened],
    )
}

/// Closes a page with Escape or with Projects, and counts what is left of it a few turns later.
#[track_caller]
fn left_after_close(page: &Page, how: &str, closed: &str) -> Value {
    page.evaluate_with(
        r#"async ([how, closed]) => {
          if (how === 'escape') {
            document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
          } else {
            document.querySelector('[data-testid="app-rail-projects"]')?.click();
          }
          let left = 1;
          for (let turn = 0; turn < 5 && left > 0; turn += 1) {
            await new Promise((resolve) => setTimeout(resolve, 0));
            left = document.querySelectorAll(`[data-testid="${closed}"]`).length;
          }
          return left;
        }"#,
        [how, closed],
    )
}

fn one_page_at_a_time(page: &Page) {
    let news = page.get_by_test_id("announcements-page");
    let news_header = page.get_by_test_id("announcements-header");
    for view in &VIEWS {
        let shown = page.get_by_test_id(view.page);
        let header = page.get_by_test_id(view.header);
        assert_eq!(animation_on_open(page, NEWS, "announcements-page"), "none");
        expect(&news).to_be_visible();
        // No page has a button that closes it.
        expect(&news_header.locator("button")).to_have_count(0);
        assert_eq!(animation_on_open(page, view.button, view.page), "none");
        expect(&shown).to_be_visible();
        expect(&header.locator("button")).to_have_count(1);
        expect(&page.get_by_test_id(view.pop_out)).to_have_text("Open in new window");
        assert_eq!(left_after_close(page, "escape", view.page), 0);

        click(page, view.button);
        expect(&shown).to_be_visible();
        expect(&news).to_have_count(0);
        expect_lit(page, NEWS, false);
        let line = header.bounding_box().bottom();
        click(page, NEWS);
        expect(&news).to_be_visible();
        expect(&shown).to_have_count(0);
        let news_line = news_header.bounding_box().bottom();
        assert!(
            (news_line - line).abs() <= 1.0,
            "the header moves from {} to News: {line} and {news_line}",
            view.page
        );
        expect_lit(page, view.button, false);
        assert_eq!(left_after_close(page, "projects", "announcements-page"), 0);
    }
}

fn find_and_settings(page: &Page) {
    click(page, FIND);
    expect_shown(page, "search-palette");
    expect_lit(page, FIND, true);
    page.press("Escape");
    expect_gone(page, "search-palette");
    expect_lit(page, FIND, false);
    // Below the line, each button opens a page.
    let order = page.get_by_test_id("app-rail").evaluate(
        "(rail) => [...rail.children].slice(0, 5).map((child) => child.getAttribute('data-testid') ?? 'rule')",
    );
    assert_eq!(order, json!([PROJECTS, FIND, TERMINAL, "rule", MONITOR]));

    expect_described(page, SETTINGS, "^Open settings");
    click(page, SETTINGS);
    expect(&page.get_by_test_id("settings-panel").first()).to_be_visible();
    expect_lit(page, SETTINGS, true);
    expect_described(page, SETTINGS, "^Close settings");
    click(page, SETTINGS);
    expect_gone(page, "settings-panel");
    expect_lit(page, SETTINGS, false);
}

#[track_caller]
fn room_of_settings(page: &Page) -> Room {
    page.read(
        r#"() => {
          const rail = document.querySelector('[data-testid="app-rail"]').getBoundingClientRect();
          const panel = document.querySelector('[data-testid="settings-panel"]').getBoundingClientRect();
          return { gap: panel.left - rail.right, rightRoom: window.innerWidth - panel.right };
        }"#,
        (),
    )
}

fn rail_beside_settings(page: &Page) {
    open_settings_panel(page);
    for (id, _) in NAMED_ITEMS {
        assert!(is_reachable(page, id), "Settings covers {id}");
    }
    assert!(
        is_reachable(page, "app-status-bar"),
        "Settings covers the status bar"
    );
    // It slides out of the rail, and stops beside it.
    poll(|| room_of_settings(page).gap).until(|gap| *gap > 4.0);
    let room = room_of_settings(page);
    assert!(room.gap < 16.0, "too far from the rail: {room:?}");
    assert!(room.right_room > 100.0, "at the right edge: {room:?}");
    expect_lit(page, SETTINGS, true);
    expect_lit(page, PROJECTS, false);
    expect_described(page, PROJECTS, "^Back to the board");
    tip_over_the_dim(page);

    click(page, WORKFLOWS);
    expect_gone(page, "settings-panel");
    expect_shown(page, "workflows-page");
    expect_lit(page, WORKFLOWS, true);

    // With Settings over a page, the button of the page shows it again and does not close it.
    open_settings_panel(page);
    expect_lit(page, WORKFLOWS, false);
    click(page, WORKFLOWS);
    expect_gone(page, "settings-panel");
    expect_shown(page, "workflows-page");

    open_settings_panel(page);
    click(page, PROJECTS);
    expect_gone(page, "settings-panel");
    expect_gone(page, "workflows-page");
    expect_lit(page, PROJECTS, true);

    // The keys of a page do what its button does.
    open_settings_panel(page);
    page.press("ControlOrMeta+Shift+M");
    expect_gone(page, "settings-panel");
    expect_shown(page, "monitor-page");
    click(page, PROJECTS);
    expect_gone(page, "monitor-page");
}

/// The tip of a button is drawn over the dark layer of the settings.
fn tip_over_the_dim(page: &Page) {
    page.get_by_test_id(WORKFLOWS).hover();
    let tip = page.get_by_role(&Role::of("tooltip"));
    expect(&tip).to_be_visible();
    // The mouse passes through a tip. For this look alone it does not, so that the page says which of the two is on top.
    let is_on_top = || {
        tip.evaluate(
            "(tip) => {
              const previous = tip.style.pointerEvents;
              tip.style.pointerEvents = 'auto';
              const rect = tip.getBoundingClientRect();
              const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
              tip.style.pointerEvents = previous;
              return hit !== null && tip.contains(hit);
            }",
        )
    };
    poll(is_on_top).to_be(true);
}

fn rail_beside_a_maximized_window(page: &Page) {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Rail Task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(10_000);
    click(page, "task-detail-maximize");
    for (id, _) in NAMED_ITEMS {
        assert!(is_reachable(page, id), "the maximized window covers {id}");
    }
    click(page, MONITOR);
    expect_shown(page, "monitor-page");
    click(page, PROJECTS);
    expect_gone(page, "monitor-page");
}

fn running_terminals(page: &Page) {
    let toolbar = page.get_by_test_id(TOOLBAR_TERMINAL);
    let mark = page.get_by_test_id("app-rail-command-terminal-icon");
    expect(&toolbar).to_have_attribute("data-count", "0");
    expect_described(page, TOOLBAR_TERMINAL, "^No terminals running");
    expect_described(page, TERMINAL, "^No terminals running");
    expect(&mark).to_have_attribute("data-activity", "rest");

    // One works and one waits. Both buttons then say that work goes on.
    page.evaluate(
        "() => {
          const { session } = window.__zustandStores;
          const state = session.getState();
          const terminal = (id) => ({
            id, taskId: `task-${id}`, projectId: 'rail-proj', pid: 2001, status: 'running', shell: 'bash',
            cwd: '/mock/rail-project', startedAt: new Date().toISOString(), exitCode: null, transient: true,
          });
          session.setState({
            sessions: [...state.sessions, terminal('rail-ct-1'), terminal('rail-ct-2')],
            sessionActivity: { ...state.sessionActivity, 'rail-ct-1': 'thinking', 'rail-ct-2': 'idle' },
          });
        }",
    );
    let working = r"2 Command Terminals running \(working\)";
    expect(&toolbar).to_have_attribute("data-count", "2");
    expect(&toolbar).to_have_attribute("data-activity", "thinking");
    expect_described(page, TOOLBAR_TERMINAL, working);
    expect(&mark).to_have_attribute("data-activity", "thinking");
    expect_described(page, TERMINAL, working);
    // The rail shows no number. A mark there means news.
    assert_eq!(
        page.get_by_test_id(TERMINAL).inner_text().trim(),
        "Terminal"
    );

    page.evaluate(
        "() => {
          const { session } = window.__zustandStores;
          const { sessions } = session.getState();
          session.setState({ sessions: sessions.filter((one) => one.id !== 'rail-ct-1') });
        }",
    );
    expect(&toolbar).to_have_attribute("data-count", "1");
    expect(&toolbar).to_have_attribute("data-activity", "idle");
    expect_described(
        page,
        TOOLBAR_TERMINAL,
        r"1 Command Terminal running \(needs you\)",
    );
}

fn terminal_panel(page: &Page) -> Locator {
    page.get_by_test_id("command-terminal-panel")
}

/// The maximized window still covers the toolbar, so the rail is the only way in.
fn rail_beside_the_terminal(page: &Page) {
    expect_lit(page, TERMINAL, false);
    click(page, TERMINAL);
    expect(&terminal_panel(page)).to_be_visible();
    expect_lit(page, TERMINAL, true);
    expect(&page.get_by_test_id(TERMINAL)).to_have_accessible_description("Hide Command Terminal");
    expect_lit(page, PROJECTS, true);
    for (id, _) in NAMED_ITEMS {
        assert!(is_reachable(page, id), "the Command Terminal covers {id}");
    }
    click(page, NEWS);
    expect_shown(page, "announcements-page");
    expect(&terminal_panel(page)).to_have_count(0);
    expect_lit(page, TERMINAL, false);
    click(page, PROJECTS);
    expect_gone(page, "announcements-page");
}

fn terminal_closes_settings(page: &Page) {
    let terminal = terminal_panel(page);
    open_settings_panel(page);
    click(page, TERMINAL);
    expect_gone(page, "settings-panel");
    expect(&terminal).to_be_visible();
    // With Settings over the terminal, the button shows the terminal again and does not hide it.
    open_settings_panel(page);
    expect_lit(page, TERMINAL, false);
    click(page, TERMINAL);
    expect_gone(page, "settings-panel");
    expect(&terminal).to_be_visible();
    click(page, TERMINAL);
    expect(&terminal).to_have_count(0);

    open_settings_panel(page);
    page.press("Control+Shift+P");
    expect_gone(page, "settings-panel");
    expect(&terminal).to_be_visible();
    click(page, TERMINAL);
    expect(&terminal).to_have_count(0);
}

fn updates(page: &Page) {
    let icon = page.get_by_test_id("update-state-icon");
    expect_shown(page, UPDATE);
    expect(&icon).to_have_attribute("data-phase", "up-to-date");
    page.evaluate(
        r"() => {
          window.__mockFireUpdateStatus({
            phase: 'ready', version: '9.9.9', releaseNotes: '## Fixes\n- Some notes', passwordRequired: false,
            supported: true,
          });
        }",
    );
    expect(&icon).to_have_attribute("data-phase", "ready");
    expect_described(page, UPDATE, r"Version 9\.9\.9 is ready to install");
    click(page, UPDATE);
    expect_shown(page, "updates-page");
    expect_lit(page, UPDATE, true);
    click(page, PROJECTS);
    expect_gone(page, "updates-page");
}

fn gap_of_a_low_window(page: &Page) {
    let rail = page.get_by_test_id("app-rail");
    let layout = || {
        rail.evaluate(
            "(rail) => ({ overflow: rail.scrollHeight - rail.clientHeight, gap: getComputedStyle(rail).rowGap })",
        )
    };
    page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
    poll(layout).to_be(json!({ "overflow": 0, "gap": "2px" }));
    page.set_viewport_size(WINDOW_FLOOR.0, 640);
    poll(layout).to_be(json!({ "overflow": 0, "gap": "6px" }));
}

/// Lower than the app lets a window be. If the whole app scrolled here, a click near the end would push the title bar out of sight.
fn very_low_window(page: &Page) {
    page.set_viewport_size(1280, 320);
    let seen = page.get_by_test_id("app-rail").evaluate(
        "(rail) => {
          const scrollable = [];
          for (let above = rail.parentElement; above; above = above.parentElement) {
            if (above.scrollHeight > above.clientHeight + 1) {
              scrollable.push(`${above.tagName} ${above.getAttribute('data-testid') ?? ''}`);
            }
          }
          return {
            scrollable,
            railScrolls: rail.scrollHeight > rail.clientHeight,
            railFits: rail.getBoundingClientRect().bottom <= window.innerHeight,
          };
        }",
    );
    assert_eq!(seen["scrollable"], json!([]), "more than the rail scrolls");
    assert_eq!(seen["railScrolls"], true, "the rail does not scroll");
    assert_eq!(seen["railFits"], true, "the rail ends below the window");
}
