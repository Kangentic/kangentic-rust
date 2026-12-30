//! Which branch the Command Terminal names. Its Changes panel compares with the base branch of the project, and the branch in its header is
//! the one that is checked out now, also after an agent has switched it.
use serde::Deserialize;
use serde_json::{Value, json};

use super::command_terminal_rail::launch_project;
use crate::app::WINDOW;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "Command Terminal: Changes panel base > measures against the effective default base branch, never \"HEAD\", and the badge names it",
        compares_with_the_base,
    ),
    (
        "Command Terminal: branch pill follows live HEAD > reopening the layer re-derives the pill from HEAD and mirrors the change to main",
        reopened,
    ),
    (
        "Command Terminal: branch pill follows live HEAD > a diff-changed push names the new branch in the open Changes panel too",
        in_the_changes_panel,
    ),
    (
        "Command Terminal: branch pill follows live HEAD > a diff-changed push while the layer is open updates the pill without a reopen",
        while_open,
    ),
]);

/// What a git command may take until the screen shows it.
const STEP: u64 = 8_000;

/// A terminal as the page's list has it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Entry {
    slot: String,
    session_id: String,
    branch: Option<String>,
}

struct App {
    page: Page,
    /// The branch in the header.
    pill: Locator,
}

impl App {
    #[track_caller]
    fn open() -> Self {
        let how = Open {
            size: Some(WINDOW),
            ..Open::default()
        };
        let page = launch_project(&how, &[include_str!("seeds/command_terminal_branch.js")]);
        let app = Self {
            pill: page.get_by_test_id("branch-picker-chip"),
            page,
        };
        app.open_panel();
        app
    }

    fn window(&self) -> Locator {
        self.page.get_by_test_id("command-terminal-window")
    }

    /// Opens the panel, and waits until its terminal has a branch.
    #[track_caller]
    fn open_panel(&self) {
        open_command_terminal(&self.page);
        expect(&self.window()).to_be_visible();
        poll(|| self.entry().and_then(|entry| entry.branch))
            .timeout(STEP)
            .until(|branch| branch.as_ref().is_some_and(|branch| !branch.is_empty()));
    }

    #[track_caller]
    fn open_changes(&self) {
        self.page
            .get_by_test_id("command-bar-changes-toggle")
            .click();
    }

    /// The first terminal. No case has more.
    #[track_caller]
    fn entry(&self) -> Option<Entry> {
        self.page.read(
            "() => {
              const entry = Object.values(window.__zustandStores.session.getState().transientSessions)[0];
              return entry ? { slot: entry.slot, sessionId: entry.sessionId, branch: entry.branch } : null;
            }",
            (),
        )
    }

    /// The base of each comparison that the page has asked for.
    #[track_caller]
    fn asked_bases(&self) -> Vec<Option<String>> {
        self.page.read(
            "() => (window.__mockBranchSummaryCalls ?? []).map((call) => call.baseBranch)",
            (),
        )
    }

    /// What git says is checked out from now on. Without a branch the page has only the commit.
    #[track_caller]
    fn check_out(&self, branch: Option<&str>, commit: Option<&str>) {
        self.page.evaluate_with(
            "(head) => { window.__mockWorktreeHead = head; }",
            json!({ "branch": branch, "sha": commit }),
        );
    }

    /// Tells the page that something in the folder has changed.
    #[track_caller]
    fn fire_changed(&self) {
        self.page
            .evaluate("() => { window.__mockFireDiffChanged(); }");
    }
}

fn compares_with_the_base() {
    let app = App::open();
    app.open_changes();
    poll(|| app.asked_bases().len())
        .timeout(STEP)
        .until(|count| *count > 0);
    let bases = app.asked_bases();
    let is = |base: &Option<String>, name: &str| base.as_deref() == Some(name);
    assert!(bases.iter().all(|base| is(base, "develop")), "{bases:?}");
    // Measured from there, it would be the default branch of the remote.
    assert!(!bases.iter().any(|base| is(base, "HEAD")), "{bases:?}");

    let badge = app.page.get_by_test_id("changes-base-label");
    expect(&badge).timeout(STEP).to_have_text("develop");
    // A Command Terminal has no task that could name another base.
    expect(&badge).to_have_accessible_description("Based on develop, the project default");
}

fn reopened() {
    let app = App::open();
    let entry = app.entry().expect("the terminal is there");
    assert_eq!(entry.branch.as_deref(), Some("main"));
    expect(&app.pill).to_contain_text("main");
    app.check_out(Some("feature/pill"), Some("abc1234def"));

    // The terminal goes on while the panel is hidden, so nothing starts anew when it comes back.
    app.page.press("Control+Shift+P");
    expect(&app.window()).to_be_hidden();
    app.open_panel();
    expect(&app.window()).to_be_visible();

    expect(&app.pill)
        .timeout(STEP)
        .to_contain_text("feature/pill");
    let session = entry.session_id.clone();
    poll(|| app.entry()).timeout(STEP).to_be(Some(Entry {
        branch: Some("feature/pill".to_owned()),
        ..entry
    }));
    let told = || -> Value {
        app.page
            .evaluate("() => window.__mockSetTransientBranchCalls ?? []")
    };
    poll(told)
        .timeout(STEP)
        .to_be(json!([{ "sessionId": session, "branch": "feature/pill" }]));
}

fn in_the_changes_panel() {
    let app = App::open();
    app.open_changes();
    let branch = app.page.get_by_test_id("changes-branch-name");
    expect(&branch).timeout(STEP).to_have_text("feature/pill");

    // As when an agent in the terminal checks out another one.
    app.page.evaluate(
        "() => { window.__mockBranchSummary = { ...window.__mockBranchSummary, currentBranch: 'release/2.0' }; }",
    );
    app.fire_changed();
    expect(&branch).timeout(STEP).to_have_text("release/2.0");
}

fn while_open() {
    let app = App::open();
    expect(&app.pill).to_contain_text("main");

    app.check_out(Some("release/2.0"), Some("def5678abc"));
    app.fire_changed();
    expect(&app.pill)
        .timeout(STEP)
        .to_contain_text("release/2.0");

    // Without a branch it is the start of the commit, and never the branch from before.
    app.check_out(None, Some("0123456789abcdef"));
    app.fire_changed();
    expect(&app.pill).timeout(STEP).to_contain_text("0123456");

    // When git gives no answer, the last one stays.
    app.check_out(None, None);
    app.fire_changed();
    expect(&app.pill).to_contain_text("0123456");
}
