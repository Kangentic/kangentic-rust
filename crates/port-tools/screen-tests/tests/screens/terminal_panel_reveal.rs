//! The terminal panel below the board: whenever it is open it shows its terminal, however it came to be open, and it keeps the size
//! that the user gave it. Without this the panel stands open and empty, or jumps back to an old size.
//!
//! The panel takes its terminal out once it is closed, and puts it in again when it has slid open. So each way to open it without a
//! slide, or with one that breaks off, has a case.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{load_app, mock_page, page_now};
use crate::board::saved_window_count;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::gestures::sidebar_style_width;
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, PROJECT};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::workflows_page::{close_workflows_page, open_workflows_page};

pub const FILE: File = File::free(&[
    (
        "terminal panel reveal > Board -> Workflows page -> Board shows the terminal again",
        back_from_workflows,
    ),
    (
        "terminal panel reveal > a detail-window restore that releases after the snap window shows the terminal",
        late_windows,
    ),
    (
        "terminal panel reveal > leaving the board in the middle of an expand shows the terminal on return",
        leaves_while_it_opens,
    ),
    (
        "terminal panel reveal > a collapse that lands during an expand never mounts the terminal",
        closes_while_it_opens,
    ),
    (
        "terminal panel reveal > a panel opened, closed and opened again inside one slide builds one terminal and keeps it",
        opens_twice,
    ),
    (
        "terminal panel reveal > an animated expand mounts the terminal only after its height transition has settled",
        waits_for_the_slide,
    ),
    (
        "terminal panel reveal > a second project switch inside the snap window restarts the window",
        two_switches,
    ),
    (
        "terminal panel reveal > a panel whose every session is detached takes no height, and comes back when the window closes",
        nothing_left_to_show,
    ),
    (
        "terminal panel reveal > a user collapse keeps its strip and its expand control",
        keeps_its_strip,
    ),
    (
        "terminal panel reveal > closing the window brings the panel back at the height the user dragged it to",
        height_after_a_window,
    ),
    (
        "terminal panel reveal > a warm switch back to the project keeps the sizes dragged since it was left",
        sizes_after_a_switch,
    ),
    (
        "terminal panel reveal > a collapse and expand keeps the height the user dragged the panel to",
        height_after_a_collapse,
    ),
    (
        "terminal panel reveal > a drag release does not write back a stale collapsed state",
        drag_saves_the_height_alone,
    ),
    (
        "terminal panel reveal > a collapse saved in config is the panel's state after boot: the strip, not the saved height",
        starts_collapsed,
    ),
    (
        "terminal panel reveal > a panel held collapsed for a detail-window restore keeps its strip",
        strip_while_it_waits,
    ),
]);

const SEED: &str = include_str!("seeds/terminal_panel_reveal.js");
const OTHER_PROJECT: &str = "project-two";
const TITLE: &str = "Panel Reveal Task";
const TERMINAL: &str = r#"[data-testid="terminal-session-pane"]"#;
const RESIZE_PANEL: &str = r#"[data-testid="terminal-resize-handle"]"#;
const RESIZE_SIDEBAR: &str = r#"[data-testid="sidebar-resize-handle"]"#;
/// How high the panel is when it is closed: `COLLAPSED_HEIGHT` of the app.
const STRIP: f64 = 36.0;

/// What the core has saved.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    height: f64,
    is_collapsed: bool,
    sidebar_width: f64,
}

/// The page's own copy of the settings. It can be older than what is saved, because a drag and a click on the panel tell only the core.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Known {
    /// With what the shown project changes.
    height: f64,
    /// The same for all projects.
    global_height: f64,
    is_collapsed: bool,
}

/// What the page keeps of a project that is not shown.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kept {
    /// The project comes back from this, without asking the core.
    is_warm: bool,
    height: Option<f64>,
}

/// A task with a running agent in Executing, and its terminal in the panel.
struct Panel {
    page: Page,
}

fn agent(after: String) -> OneAgent {
    OneAgent {
        lane: Some("Executing"),
        activity: Some("thinking"),
        task: json!({ "title": TITLE }),
        size: Some((1600, 1000)),
        after,
        ..OneAgent::default()
    }
}

impl Panel {
    #[track_caller]
    fn open() -> Self {
        Self::shown(agent(SEED.to_owned()).launch())
    }

    /// The same with a clock for the test to stop. It goes as time does until then.
    #[track_caller]
    fn open_with_a_clock() -> Self {
        let agent = agent(String::new());
        let how = Open {
            size: agent.size,
            ..Open::default()
        };
        let page = mock_page(&how, &[], &[&agent.seed(), SEED]);
        page.install_clock(None);
        load_app(&page);
        Self::shown(page)
    }

    #[track_caller]
    fn shown(page: Page) -> Self {
        page.locator(r#"[data-swimlane-name="Executing"]"#)
            .wait_visible(15_000);
        page.locator(TERMINAL).wait_visible(10_000);
        Self { page }
    }

    fn container(&self) -> Locator {
        self.page.get_by_test_id("terminal-panel-container")
    }

    fn button(&self, does: &str) -> Locator {
        self.page
            .locator(&format!(r#"button[aria-label="{does} terminal panel"]"#))
    }

    #[track_caller]
    fn expect_collapsed(&self, is_collapsed: bool) {
        expect(&self.container()).to_have_attribute("data-collapsed", is_collapsed.to_string());
    }

    #[track_caller]
    fn expect_terminal(&self) {
        expect(&self.page.locator(TERMINAL)).to_be_attached();
    }

    /// Its height slides when it changes. For a moment after a switch of the project it jumps.
    #[track_caller]
    fn expect_slides(&self) {
        expect(&self.container()).to_have_class(pattern(r"transition-\[height\]", ""));
    }

    #[track_caller]
    fn expect_still(&self) {
        poll(|| self.page.evaluate("() => window.__panel.slide() !== null")).to_be(false);
    }

    #[track_caller]
    fn height(&self) -> f64 {
        self.page.read(
            "() => window.__panel.element().getBoundingClientRect().height",
            (),
        )
    }

    #[track_caller]
    fn expect_height(&self, wanted: f64) {
        poll(|| self.height()).until(|height| (height - wanted).abs() <= 2.0);
    }

    /// Closes it, and waits until its terminal is gone.
    #[track_caller]
    fn collapse(&self) {
        self.button("Collapse").click();
        self.page.locator(TERMINAL).wait_detached(5_000);
    }

    /// The panel is held closed while the windows of this project are about to come back. `None` is that they are there.
    #[track_caller]
    fn wait_for_windows_of(&self, project: Option<&str>) {
        self.page.evaluate_with(
            "(id) => { window.__zustandStores.session.getState().setPendingDetailWindowsProjectId(id); }",
            project,
        );
    }

    /// Counts the terminals that come into the panel from now on.
    #[track_caller]
    fn count_terminals(&self) {
        self.page.evaluate(
            "() => {
              window.__terminalCount = 0;
              window.__panel.onTerminal(() => { window.__terminalCount += 1; });
            }",
        );
    }

    #[track_caller]
    fn terminal_count(&self) -> u32 {
        self.page.read("() => window.__terminalCount", ())
    }

    /// Waits until a panel that is closing has taken out its terminal. It does that by a timer of 200 ms, and one that
    /// is set later and is longer rings after it.
    #[track_caller]
    fn outlast_its_timer(&self) {
        self.page
            .evaluate("() => new Promise((resolve) => { setTimeout(resolve, 300); })");
    }

    #[track_caller]
    fn saved(&self) -> Saved {
        self.page.read(
            "async () => {
              const { terminal, sidebar } = await window.electronAPI.config.getGlobal();
              return {
                height: terminal.panelHeight, isCollapsed: terminal.panelCollapsed ?? false, sidebarWidth: sidebar.width,
              };
            }",
            (),
        )
    }

    #[track_caller]
    fn known(&self) -> Known {
        self.page.read(
            "() => {
              const { config, globalConfig } = window.__zustandStores.config.getState();
              return {
                height: config.terminal.panelHeight,
                globalHeight: globalConfig.terminal.panelHeight,
                isCollapsed: globalConfig.terminal.panelCollapsed ?? false,
              };
            }",
            (),
        )
    }

    /// Has the page ask the core for its settings again, as it does when the settings close.
    #[track_caller]
    fn reload_settings(&self) {
        self.page.evaluate(
            "async () => { await window.__zustandStores.config.getState().loadConfig(); }",
        );
    }

    #[track_caller]
    fn drag(&self, handle: &str, by: (f64, f64)) {
        let area = self.page.locator(handle).bounding_box();
        if area.width <= 0.0 || area.height <= 0.0 {
            panic!("{handle} has no size: {area:?}");
        }
        let (x, y) = area.middle();
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        self.page.mouse_move_in(x + by.0, y + by.1, 10);
        self.page.mouse_up();
    }

    /// Drags the panel higher, and gives the height that was saved.
    #[track_caller]
    fn drag_higher(&self) -> f64 {
        let before = self.saved().height;
        self.drag(RESIZE_PANEL, (0.0, -120.0));
        self.expect_saved_above(before);
        self.saved().height
    }

    #[track_caller]
    fn expect_saved_above(&self, before: f64) {
        poll(|| self.saved().height).until(|height| *height > before + 60.0);
    }

    #[track_caller]
    fn switch_to(&self, project: &str) {
        self.page.evaluate_with(
            "(id) => {
              const { project } = window.__zustandStores;
              const target = project.getState().projects.find((one) => one.id === id);
              if (!target) throw new Error(`there is no project ${id}`);
              project.setState({ currentProject: target });
            }",
            project,
        );
    }

    #[track_caller]
    fn kept(&self, project: &str) -> Kept {
        self.page.read(
            "(id) => {
              const { projectCache } = window.__kangenticTestModules;
              return {
                isWarm: projectCache.isWarmProject(id),
                height: projectCache.getProjectSnapshot(id)?.config.terminal.panelHeight ?? null,
              };
            }",
            project,
        )
    }

    /// Opens the window of the task. It takes the terminal, so the panel has none left.
    #[track_caller]
    fn open_window(&self) -> Locator {
        self.page
            .locator(r#"[data-swimlane-name="Executing"]"#)
            .locator(&format!("text={TITLE}"))
            .first()
            .click();
        let window = self.page.get_by_test_id("task-detail-dialog");
        window.wait_visible(5_000);
        window
    }
}

#[track_caller]
fn close_window(window: &Locator) {
    window.get_by_test_id("task-detail-close").click();
    window.wait_hidden(5_000);
}

fn back_from_workflows() {
    let panel = Panel::open();
    open_workflows_page(&panel.page);
    panel.outlast_its_timer();
    close_workflows_page(&panel.page);
    panel.expect_collapsed(false);
    panel.expect_terminal();
}

fn late_windows() {
    let panel = Panel::open();
    panel.expect_slides();
    panel.wait_for_windows_of(Some(PROJECT));
    panel.expect_collapsed(true);
    panel.page.locator(TERMINAL).wait_detached(5_000);
    // Until the switch of the project is over, the panel opens in one jump, which is another way.
    panel.expect_slides();

    panel.page.evaluate(
        "() => {
          window.__panel.watchSlide();
          window.__zustandStores.session.getState().setPendingDetailWindowsProjectId(null);
        }",
    );
    panel.expect_collapsed(false);
    panel.expect_terminal();
    // What comes back is there at once. The page says that a slide runs in the frame after its start.
    let has_slid = panel.page.evaluate(
        "async () => {
          await new Promise((resolve) => requestAnimationFrame(resolve));
          await new Promise((resolve) => requestAnimationFrame(resolve));
          return window.__hasSlid;
        }",
    );
    assert_eq!(has_slid, false);
}

fn leaves_while_it_opens() {
    let panel = Panel::open();
    panel.expect_slides();
    panel.collapse();
    // All in one go, because a slide moves on only between two frames.
    let opening = panel.page.evaluate(
        r#"async () => {
          const panel = window.__panel;
          await panel.press('Expand');
          const seen = { isOpen: !panel.isCollapsed(), isSliding: panel.slide() !== null };
          document.querySelector('[data-testid="view-toggle-backlog"]').click();
          return seen;
        }"#,
    );
    assert_eq!(opening, json!({ "isOpen": true, "isSliding": true }));

    panel.page.get_by_test_id("view-toggle-board").click();
    panel.expect_collapsed(false);
    panel.expect_terminal();
}

fn closes_while_it_opens() {
    let panel = Panel::open();
    panel.expect_slides();
    panel.collapse();
    panel.expect_still();
    panel.count_terminals();

    // The slide has not moved when the panel closes again, so the browser calls it off. Its end is asked for before that: a slide that was
    // called off has a new end, which never comes.
    let steps = panel.page.evaluate(
        "async () => {
          const panel = window.__panel;
          await panel.press('Expand');
          const isOpen = !panel.isCollapsed();
          const slide = panel.slide();
          const end = slide ? slide.finished.then(() => 'finished', () => 'called off') : Promise.resolve('none');
          await panel.press('Collapse');
          const isClosed = panel.isCollapsed();
          // To ask is what makes the browser look.
          panel.element().getAnimations();
          return { isOpen, isSliding: slide !== null, isClosed, end: await end };
        }",
    );
    assert_eq!(
        steps,
        json!({ "isOpen": true, "isSliding": true, "isClosed": true, "end": "called off" })
    );

    // By then a terminal that came by mistake has been counted.
    panel.outlast_its_timer();
    panel.expect_collapsed(true);
    expect(&panel.page.locator(TERMINAL)).to_have_count(0);
    assert_eq!(panel.terminal_count(), 0);

    // It still opens, and the count works.
    panel.button("Expand").click();
    panel.expect_terminal();
    let count = panel.terminal_count();
    assert!(count >= 1, "{count}");
}

/// The timers stand still while the slides go on. So the timer that the closing set can ring only after the last opening has built its
/// terminal, and must not take that one out.
fn opens_twice() {
    let panel = Panel::open_with_a_clock();
    panel.expect_slides();
    panel.collapse();
    panel.expect_still();
    panel.page.pause_clock_at(page_now() + 1_000);
    panel.count_terminals();

    let steps = panel.page.evaluate(
        "async () => {
          const panel = window.__panel;
          const seen = [];
          for (const name of ['Expand', 'Collapse', 'Expand']) {
            await panel.press(name);
            seen.push({ isCollapsed: panel.isCollapsed(), isSliding: panel.slide() !== null });
          }
          return seen;
        }",
    );
    // It has not moved when it closes, so there is no way back to slide.
    assert_eq!(
        steps,
        json!([
            { "isCollapsed": false, "isSliding": true },
            { "isCollapsed": true, "isSliding": false },
            { "isCollapsed": false, "isSliding": true },
        ])
    );

    panel.expect_terminal();
    panel.expect_still();
    panel.page.run_for(1_000);
    expect(&panel.page.locator(&format!("{TERMINAL} .xterm"))).to_have_count(1);
    panel.expect_collapsed(false);
    assert_eq!(panel.terminal_count(), 1);
}

/// A terminal that comes while the panel still slides takes the size of a panel that is not open yet.
fn waits_for_the_slide() {
    let panel = Panel::open();
    panel.expect_slides();
    panel.collapse();
    panel.expect_still();

    let opening = panel.page.evaluate(
        "async () => {
          const panel = window.__panel;
          let slide = null;
          panel.onTerminal(() => {
            window.__atTerminal ??= { slide: slide?.playState ?? 'none', isSliding: panel.slide() !== null };
          });
          await panel.press('Expand');
          slide = panel.slide();
          return { isOpen: !panel.isCollapsed(), isSliding: slide !== null };
        }",
    );
    assert_eq!(opening, json!({ "isOpen": true, "isSliding": true }));

    panel.expect_terminal();
    let at_terminal = panel.page.evaluate("() => window.__atTerminal ?? null");
    assert_eq!(
        at_terminal,
        json!({ "slide": "finished", "isSliding": false })
    );
}

/// For 250 ms after a switch the panel jumps. A second switch in that time starts it anew.
fn two_switches() {
    let panel = Panel::open_with_a_clock();
    panel.expect_slides();
    panel.page.pause_clock_at(page_now() + 1_000);

    // Runs the change, and reads the panel when all that this starts is drawn. A message waits behind
    // the one by which the app draws, and no clock holds it.
    let settled = |change: &str| {
        let script = format!(
            "async () => {{
              {change}
              await new Promise((resolve) => {{
                const channel = new MessageChannel();
                channel.port1.onmessage = () => resolve();
                channel.port2.postMessage(null);
              }});
              const panel = window.__panel;
              const slides = panel.element().classList.contains('transition-[height]');
              return {{ isCollapsed: panel.isCollapsed(), slides }};
            }}"
        );
        panel.page.evaluate(&script)
    };
    let wait_for = |project: Value| {
        settled(&format!(
            "window.__zustandStores.session.getState().setPendingDetailWindowsProjectId({project});"
        ))
    };

    let first = wait_for(json!(PROJECT));
    assert_eq!(first, json!({ "isCollapsed": true, "slides": false }));
    panel.page.run_for(200);
    let second = wait_for(Value::Null);
    assert_eq!(second["slides"], false);

    // 300 ms after the first one, and 100 ms after the second.
    panel.page.run_for(100);
    assert_eq!(settled("")["slides"], false);
    panel.page.run_for(200);
    panel.expect_slides();
}

fn nothing_left_to_show() {
    let panel = Panel::open();
    let page = &panel.page;
    panel.expect_slides();
    page.evaluate("() => { window.__firstContainer = window.__panel.element(); }");

    let window = panel.open_window();
    panel.expect_collapsed(true);
    expect(&page.locator(r#"[data-testid="terminal-panel-empty"][data-state="detached"]"#))
        .to_be_attached();
    poll(|| panel.height()).until(|height| *height <= 1.0);
    panel.expect_still();

    page.evaluate(
        "() => {
          const panel = window.__panel;
          panel.watchSlide();
          panel.onTerminal(() => { window.__heightAtTerminal ??= panel.element().getBoundingClientRect().height; });
        }",
    );
    close_window(&window);
    panel.expect_collapsed(false);
    panel.expect_terminal();
    poll(|| panel.height()).until(|height| *height > 100.0);

    // The terminal comes when the panel has its whole height, and not at the start of the way.
    panel.expect_still();
    let height = panel.height();
    let at_terminal: Option<f64> = page.read("() => window.__heightAtTerminal ?? null", ());
    let at_terminal = present(at_terminal, "terminal that came back");
    assert!(
        (at_terminal - height).abs() <= 2.0,
        "{at_terminal} of {height}"
    );

    // A new panel in place of the first one would show the terminal too, and would not slide.
    let round_trip = page.evaluate(
        "() => {
          const first = window.__firstContainer;
          return { isTheSame: window.__panel.element() === first, isInPage: first.isConnected, hasSlid: window.__hasSlid };
        }",
    );
    assert_eq!(
        round_trip,
        json!({ "isTheSame": true, "isInPage": true, "hasSlid": true })
    );
}

/// The strip has the tabs, and the only button that opens the panel again.
fn keeps_its_strip() {
    let panel = Panel::open();
    panel.button("Collapse").click();
    panel.expect_collapsed(true);
    panel.expect_height(STRIP);
    expect(&panel.button("Expand")).to_be_visible();
}

fn height_after_a_window() {
    set_timeout(45_000);
    let panel = Panel::open();
    panel.expect_slides();
    let dragged = panel.drag_higher();

    // Opening and closing a window each save the places of the windows, and with that the page makes its settings anew.
    let windows = || saved_window_count(&panel.page, PROJECT);
    let window = panel.open_window();
    poll(windows).to_be(1);
    close_window(&window);
    poll(windows).to_be(0);

    panel.expect_collapsed(false);
    panel.expect_height(dragged);
    panel.expect_terminal();
}

/// The page keeps the settings of a project that it leaves, with the sizes from before the drags.
fn sizes_after_a_switch() {
    set_timeout(45_000);
    let panel = Panel::open();
    panel.expect_slides();
    let before = panel.saved();

    // A project has to be loaded and left once until the page keeps it.
    panel.switch_to(OTHER_PROJECT);
    panel.switch_to(PROJECT);
    panel.page.locator(TERMINAL).wait_visible(10_000);
    poll(|| panel.kept(OTHER_PROJECT).is_warm).to_be(true);

    panel.drag(RESIZE_PANEL, (0.0, -120.0));
    panel.drag(RESIZE_SIDEBAR, (80.0, 0.0));
    panel.expect_saved_above(before.height);
    poll(|| panel.saved().sidebar_width).until(|width| *width > before.sidebar_width + 30.0);
    let dragged = panel.saved();

    // The page has to have kept the old sizes before it hears of the new ones.
    panel.switch_to(OTHER_PROJECT);
    poll(|| panel.kept(PROJECT).is_warm).to_be(true);
    panel.reload_settings();
    assert_eq!(panel.known().height, dragged.height);
    let kept = panel.kept(PROJECT);
    assert!(kept.is_warm, "the project would load anew");
    assert_ne!(kept.height, Some(dragged.height), "nothing old was kept");

    panel.switch_to(PROJECT);
    poll(|| Some(panel.known().height)).to_be(kept.height);
    panel.expect_height(dragged.height);
    let width = sidebar_style_width(&panel.page);
    assert!(
        (width - dragged.sidebar_width).abs() <= 1.0,
        "{width} of {}",
        dragged.sidebar_width
    );
}

fn height_after_a_collapse() {
    let panel = Panel::open();
    panel.expect_slides();
    let before = panel.saved().height;
    let dragged = panel.drag_higher();
    // The page still has the old height, so it must not save all that it knows of the panel.
    assert_eq!(panel.known().global_height, before);

    panel.button("Collapse").click();
    panel.expect_collapsed(true);
    panel.button("Expand").click();
    panel.expect_collapsed(false);
    assert_eq!(panel.saved().height, dragged);
    panel.expect_height(dragged);
}

fn drag_saves_the_height_alone() {
    let panel = Panel::open();
    panel.expect_slides();
    let before = panel.saved().height;

    // The page hears that the panel is closed, and not that it was opened again.
    panel.button("Collapse").click();
    panel.expect_collapsed(true);
    panel.reload_settings();
    panel.button("Expand").click();
    panel.expect_collapsed(false);
    panel.expect_still();
    assert!(panel.known().is_collapsed, "the page knows better");
    assert!(!panel.saved().is_collapsed, "the opening was not saved");

    panel.drag(RESIZE_PANEL, (0.0, -120.0));
    panel.expect_saved_above(before);
    assert!(!panel.saved().is_collapsed, "the drag saved it as closed");
}

fn starts_collapsed() {
    let collapsed = include_str!("seeds/terminal_panel_reveal_collapsed.js");
    let page = agent(format!("{SEED}\n{collapsed}")).launch();
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(15_000);
    let panel = Panel { page };
    // The panel is drawn before the settings arrive.
    expect(&panel.container())
        .timeout(10_000)
        .to_have_attribute("data-collapsed", "true");
    panel.expect_height(STRIP);
    expect(&panel.button("Expand")).to_be_visible();
    // It takes over what is saved, and saves nothing itself.
    let writes = panel.page.evaluate(
        "() => window.__configSetCalls.filter(({ terminal }) => (
          terminal && ('panelCollapsed' in terminal || 'panelHeight' in terminal)
        ))",
    );
    assert_eq!(writes, json!([]));
    assert!(panel.saved().is_collapsed, "it was saved as open");
}

fn strip_while_it_waits() {
    let panel = Panel::open();
    panel.expect_slides();
    panel.wait_for_windows_of(Some(PROJECT));
    panel.expect_collapsed(true);
    // What the strip cuts off still counts as visible, so its height is looked at too.
    panel.expect_height(STRIP);
    expect(&panel.button("Expand")).to_be_visible();
    // It was not the user who closed it.
    panel.wait_for_windows_of(None);
    panel.expect_collapsed(false);
}
