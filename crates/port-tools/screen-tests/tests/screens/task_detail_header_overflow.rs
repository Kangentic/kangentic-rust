//! The header of a task's window has more buttons than a narrow window has room for. Those without room go into the menu, the least important
//! first, and the title keeps about 50 characters. Without these a button is cut off, or the title is gone.
use serde_json::{Value, json};

use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Task detail header pill overflow (title floor) > a long title at a narrow window folds every quick action into the kebab",
        narrow_window,
    ),
    (
        "Task detail header pill overflow (title floor) > a long title at a wide window shows the quick actions and still truncates to the floor",
        wide_window,
    ),
    (
        "Task detail header pill overflow (title floor) > custom shortcuts fold before the built-in defaults",
        shortcuts_fold_first,
    ),
    (
        "Task detail header pill overflow (title floor) > the Artifacts pill folds last while a Designer runs, and in its usual place otherwise",
        artifacts_while_a_designer_runs,
    ),
    (
        "Task detail header pill overflow (title floor) > a labeled shortcut pill keeps Pill's wider default padding (HeaderActionButton's icon-only override is label-gated)",
        padding_of_a_shortcut,
    ),
]);

/// No window has room for all of it.
const LONG_TITLE: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore \
    magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute \
    irure dolor in reprehenderit";
/// Leaves room for some of the shortcuts.
const SHORT_TITLE: &str = "Quick task";
/// How many the seed has.
const SHORTCUTS: usize = 6;

struct Window {
    page: Page,
    /// The button of the folder, which stays the longest.
    folder: Locator,
    title: Locator,
}

impl Window {
    #[track_caller]
    fn open(title: &str) -> Self {
        let page = OneAgent {
            lane: Some("Code Review"),
            task: json!({
                "title": title,
                "worktree_path": "/mock/worktrees/header-overflow",
                "branch_name": "feature/header-overflow",
                "base_branch": "main",
            }),
            after: include_str!("seeds/task_detail_header_overflow.js").to_owned(),
            ..OneAgent::default()
        }
        .launch();
        let start: String = title.chars().take(26).collect();
        page.locator(r#"[data-swimlane-name="Code Review"]"#)
            .locator(&format!("text={start}"))
            .first()
            .click();
        page.get_by_test_id("task-detail-dialog")
            .wait_visible(5_000);
        Self {
            folder: page.get_by_test_id("branch-pill"),
            title: page.get_by_test_id("task-title-text"),
            page,
        }
    }

    /// Gives the window this place, in parts of the whole area. `null` makes it fill all of it.
    #[track_caller]
    fn place(&self, place: &Value) {
        self.page.evaluate_with(
            "([task, place]) => {
              const state = window.__zustandStores.window.getState();
              const found = Object.values(state.windows).find((one) => one.anchor === task);
              if (!found) throw new Error('the task has no window');
              if (place) state.setGeometry(found.id, place);
              else state.maximizeWindow(found.id);
            }",
            json!([TASK, place]),
        );
    }

    #[track_caller]
    fn maximize(&self) {
        self.place(&Value::Null);
    }

    #[track_caller]
    fn set_width(&self, width: f64) {
        self.place(&json!({ "x": 0.02, "y": 0.15, "w": width, "h": 0.6 }));
    }

    /// Starts or ends an agent that draws for this task.
    #[track_caller]
    fn set_designer(&self, is_running: bool) {
        self.page.evaluate_with(
            "([task, project, isRunning]) => {
              const designer = {
                id: 'session-designer', taskId: 'design-agent-1', projectId: project, pid: 9300, status: 'running', shell: 'bash',
                cwd: '/mock/sample-app', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
                transient: true, designAgentFor: task,
              };
              window.__zustandStores.session.setState((state) => {
                const others = state.sessions.filter((session) => session.id !== designer.id);
                return { sessions: isRunning ? [...others, designer] : others };
              });
            }",
            json!([TASK, PROJECT, is_running]),
        );
    }

    fn shortcuts(&self) -> Locator {
        self.page.locator(r#"[data-testid^="shortcut-pill-"]"#)
    }
}

fn narrow_window() {
    let window = Window::open(LONG_TITLE);
    // Narrower than a user can drag it, so that no button fits with any font.
    window.place(&json!({ "x": 0.3, "y": 0.15, "w": 0.31, "h": 0.6 }));
    // The folder goes last, so all the others have gone too.
    expect(&window.folder).to_be_hidden();
    expect(&window.page.get_by_test_id("browser-toggle")).to_be_hidden();
    let is_cut = || {
        window
            .title
            .evaluate("(title) => title.scrollWidth > title.clientWidth")
    };
    poll(is_cut).to_be(true);
}

fn wide_window() {
    let window = Window::open(LONG_TITLE);
    window.maximize();
    expect(&window.folder).to_be_visible();
    // It is cut, and shows its 50 characters. The difference to 45 is for rounding.
    let is_cut_late = || {
        window.title.evaluate(
            "(title) => {
              const widthOfOne = title.scrollWidth / (title.textContent.length || 1);
              return title.scrollWidth > title.clientWidth && title.clientWidth / widthOfOne >= 45;
            }",
        )
    };
    poll(is_cut_late).to_be(true);
}

fn shortcuts_fold_first() {
    let window = Window::open(SHORT_TITLE);
    expect(&window.folder).to_be_visible();
    for button in ["changes-toggle", "browser-toggle", "conversation-pill"] {
        expect(&window.page.get_by_test_id(button)).to_be_visible();
    }
    poll(|| window.shortcuts().count()).until(|count| *count < SHORTCUTS);
}

fn artifacts_while_a_designer_runs() {
    set_timeout(30_000);
    let window = Window::open(LONG_TITLE);
    let artifacts = window.page.get_by_test_id("artifacts-view-toggle");
    window.maximize();
    expect(&artifacts).to_be_visible();

    // Step by step, because the width at which it goes depends on the font. Several buttons go between it and the folder, so one step
    // too many does no harm.
    let mut width = 0.96;
    let artifacts_are_gone = || {
        if !artifacts.is_visible() {
            return true;
        }
        width -= 0.02;
        window.set_width(width);
        false
    };
    poll(artifacts_are_gone)
        .timeout(15_000)
        .pauses(&[100])
        .to_be(true);
    expect(&window.folder).to_be_visible();

    window.set_designer(true);
    expect(&artifacts).to_be_visible();
    expect(&window.page.get_by_test_id("artifacts-designer-state")).to_be_visible();
    window.set_designer(false);
    expect(&artifacts).to_be_hidden();
    expect(&window.folder).to_be_visible();

    // Now it stays even longer than the folder. A step is smaller than one button, so none jumps over the widths where only one of
    // the two fits.
    window.set_designer(true);
    expect(&artifacts).to_be_visible();
    let first_gone = || {
        if !artifacts.is_visible() {
            return "the artifacts";
        }
        if !window.folder.is_visible() {
            return "the folder";
        }
        width -= 0.01;
        window.set_width(width);
        "none"
    };
    poll(first_gone)
        .timeout(15_000)
        .pauses(&[100])
        .to_be("the folder");
}

fn padding_of_a_shortcut() {
    let window = Window::open(SHORT_TITLE);
    let shortcut = window.shortcuts().first();
    expect(&shortcut).to_be_visible();
    // Only a button without words is a small square.
    let classes = shortcut
        .evaluate("(element) => element.className")
        .to_string();
    for of_a_square in ["!min-w-0", "!px-[9px]", "!px-[5px]"] {
        assert!(!classes.contains(of_a_square), "{classes}");
    }
    let area = present(shortcut.try_bounding_box(), "place of the shortcut");
    assert!(area.width > 44.0, "{} pixels", area.width);
}
