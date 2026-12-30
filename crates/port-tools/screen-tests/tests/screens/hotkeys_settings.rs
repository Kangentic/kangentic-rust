//! The Hotkeys tab of the settings: which shortcuts it lists, how a row takes another one, and what it says of two that clash or of one
//! that another program has.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Hotkeys settings tab > appears below the separator with the OS warning banner and group headers",
        banner_and_groups,
    ),
    (
        "Hotkeys settings tab > lists the header-click close binding with its default mouse button",
        close_by_mouse_button,
    ),
    (
        "Hotkeys settings tab > terminal (non-rebindable) rows are read-only with no capture input",
        row_that_only_reads,
    ),
    (
        "Hotkeys settings tab > rebinding a shortcut shows a Custom pill and enables reset; reset restores default",
        rebind_and_reset,
    ),
    (
        "Hotkeys settings tab > Escape cancels capture without changing the binding",
        escape_cancels,
    ),
    (
        "Hotkeys settings tab > lists no row for opening a link, since a click on a link is a setting and not a hotkey",
        no_row_for_links,
    ),
    (
        "Hotkeys settings tab > binding two same-scope actions to one combo flags a conflict on both",
        conflict_of_two,
    ),
    (
        "Hotkeys settings tab > flags a combo already in use by another app (probe)",
        taken_by_another_program,
    ),
    (
        "Hotkeys settings tab > Reset all to defaults clears every override",
        reset_all,
    ),
    (
        "Hotkeys settings tab > the previous-terminal rows ship unbound, read Not set, and can be bound",
        rows_without_a_shortcut,
    ),
    (
        "Hotkeys settings tab > a rebind pressed as Ctrl+Tab clashes with the Ctrl+Tab cycle default",
        conflict_over_ctrl_tab,
    ),
    (
        "Hotkeys settings tab: an override for an action that is gone > is not a customisation: Reset to default stays disabled until a real hotkey is rebound",
        override_of_nothing,
    ),
]);

const SIDEBAR: &str = "view.toggleSidebar";

/// The settings with the Hotkeys tab open.
struct Hotkeys {
    page: Page,
    tab: Locator,
}

impl Hotkeys {
    #[track_caller]
    fn open() -> Self {
        Self::open_in(Self::board())
    }

    /// The app with a project.
    #[track_caller]
    fn board() -> Page {
        let page = launch_page();
        create_project(&page, &format!("Hotkeys Test {}", run_id()));
        page
    }

    #[track_caller]
    fn open_in(page: Page) -> Self {
        page.get_by_test_id("settings-button").click();
        page.locator(r#"h2:has-text("Settings")"#)
            .wait_visible(3_000);
        page.get_by_role(&Role::exactly("button", "Hotkeys"))
            .click();
        let tab = page.get_by_test_id("hotkeys-tab");
        tab.wait_visible(5_000);
        Self { page, tab }
    }

    /// The row of an action.
    fn row(&self, action: &str) -> Locator {
        self.page.get_by_test_id(&format!("hotkey-row-{action}"))
    }

    /// The button in a row that takes another shortcut.
    fn capture(&self, action: &str) -> Locator {
        self.row(action).get_by_test_id("key-capture-input")
    }

    /// The word on a row that no longer has its usual shortcut.
    fn custom(&self, action: &str) -> Locator {
        self.row(action).get_by_text("Custom")
    }

    /// The shortcut that a row shows.
    fn combo(&self, action: &str) -> Locator {
        self.row(action).get_by_test_id("key-combo")
    }

    fn reset(&self, action: &str) -> Locator {
        self.page.get_by_test_id(&format!("hotkey-reset-{action}"))
    }

    fn conflict(&self, action: &str) -> Locator {
        self.page
            .get_by_test_id(&format!("hotkey-conflict-{action}"))
    }

    /// Opens the box of a row that waits for keys.
    #[track_caller]
    fn start_capture(&self, action: &str) -> Locator {
        self.capture(action).click();
        let keys = self.page.get_by_test_id("key-capture-box");
        keys.wait_visible(2_000);
        keys
    }

    /// Gives an action another shortcut by pressing it.
    #[track_caller]
    fn rebind(&self, action: &str, keys: &str) {
        self.start_capture(action).focus();
        self.page.press(keys);
    }
}

fn banner_and_groups() {
    let hotkeys = Hotkeys::open();
    let heading = |name: &str| hotkeys.tab.get_by_role(&Role::exactly("heading", name));
    expect(&hotkeys.page.get_by_test_id("os-hotkey-banner")).to_be_visible();
    for group in ["General", "Task detail", "Terminal"] {
        expect(&heading(group)).to_be_visible();
    }
    // The shortcuts of the browser are there, and this tab does not list them.
    expect(&heading("Browser")).to_have_count(0);
}

fn close_by_mouse_button() {
    let hotkeys = Hotkeys::open();
    let action = "panel.closeViaHeaderClick";
    let row = hotkeys.row(action);
    expect(&row).to_be_visible();
    expect(&row.get_by_text("Middle Click")).to_be_visible();
    expect(&hotkeys.capture(action)).to_be_visible();
}

fn row_that_only_reads() {
    let hotkeys = Hotkeys::open();
    expect(&hotkeys.row("terminal.copy")).to_be_visible();
    expect(&hotkeys.capture("terminal.copy")).to_have_count(0);
}

fn rebind_and_reset() {
    let hotkeys = Hotkeys::open();
    let reset = hotkeys.reset(SIDEBAR);
    let custom = hotkeys.custom(SIDEBAR);
    expect(&reset).to_be_disabled();
    hotkeys.rebind(SIDEBAR, "Control+Shift+G");
    expect(&custom).to_be_visible();
    expect(&reset).to_be_enabled();

    reset.click();
    expect(&custom).to_have_count(0);
    expect(&reset).to_be_disabled();
}

fn escape_cancels() {
    let hotkeys = Hotkeys::open();
    hotkeys.start_capture(SIDEBAR);
    hotkeys.page.press("Escape");
    // The button is back, and the row has what it had.
    expect(&hotkeys.capture(SIDEBAR)).to_be_visible();
    expect(&hotkeys.custom(SIDEBAR)).to_have_count(0);
}

fn no_row_for_links() {
    let hotkeys = Hotkeys::open();
    let tab = &hotkeys.tab;
    // This row has a click of the mouse too, so the tab is not just empty.
    expect(&tab.get_by_test_id("hotkey-row-panel.closeViaHeaderClick")).to_be_visible();
    expect(&tab.get_by_text("Open link in")).to_have_count(0);
    expect(&tab.locator(r#"[data-testid^="hotkey-row-terminal.openLink"]"#)).to_have_count(0);
}

fn conflict_of_two() {
    let hotkeys = Hotkeys::open();
    // The Command Terminal has this one, and both work everywhere in the app.
    hotkeys.rebind(SIDEBAR, "Control+Shift+P");
    expect(&hotkeys.conflict(SIDEBAR)).to_be_visible();
    expect(&hotkeys.conflict("commandBar.toggle")).to_be_visible();
    // Two rows share one shortcut, which is one conflict.
    let summary = hotkeys.page.get_by_test_id("hotkey-conflict-summary");
    expect(&summary).to_be_visible();
    expect(&summary).to_contain_text("Conflict detected");
    expect(&summary).not().to_contain_text("Conflicts detected");
    expect(&summary.get_by_test_id("hotkey-conflict-count")).to_have_text("1");

    hotkeys.reset(SIDEBAR).click();
    expect(&hotkeys.conflict(SIDEBAR)).to_have_count(0);
}

fn taken_by_another_program() {
    let page = Hotkeys::board();
    page.evaluate("() => { window.__mockProbeGlobal = { 'Mod+Shift+P': 'taken' }; }");
    let hotkeys = Hotkeys::open_in(page);
    let taken = hotkeys
        .page
        .get_by_test_id("hotkey-taken-commandBar.toggle");
    expect(&taken).to_be_visible();
}

fn reset_all() {
    let hotkeys = Hotkeys::open();
    hotkeys.rebind(SIDEBAR, "Control+Shift+G");
    expect(&hotkeys.custom(SIDEBAR)).to_be_visible();
    hotkeys.page.get_by_test_id("hotkeys-reset-all").click();
    // It asks first.
    hotkeys
        .page
        .get_by_role(&Role::exactly("button", "Reset all"))
        .click();
    expect(&hotkeys.custom(SIDEBAR)).to_have_count(0);
}

fn rows_without_a_shortcut() {
    let hotkeys = Hotkeys::open();
    let previous = "session.cyclePrev";
    for action in [previous, "session.cycleAllPrev"] {
        let combo = hotkeys.combo(action);
        expect(&combo).to_have_text("Not set");
        expect(&combo).to_have_attribute("data-unbound", "true");
    }
    // One that has a shortcut shows its keys, and this key as what it types.
    expect(&hotkeys.combo("project.cycleNext")).to_have_attribute("aria-label", "Ctrl+`");

    hotkeys.rebind(previous, "Control+Shift+Y");
    expect(&hotkeys.custom(previous)).to_be_visible();
    expect(&hotkeys.combo(previous)).to_have_attribute("aria-label", "Ctrl+Shift+Y");
    hotkeys.reset(previous).click();
    expect(&hotkeys.combo(previous)).to_have_text("Not set");
}

/// The box takes these keys as Mod and Tab, and the usual shortcut is written with Ctrl. Off macOS both are the same.
fn conflict_over_ctrl_tab() {
    let hotkeys = Hotkeys::open();
    hotkeys.rebind(SIDEBAR, "Control+Tab");
    expect(&hotkeys.conflict(SIDEBAR)).to_be_visible();
    expect(&hotkeys.conflict("session.cycleNext")).to_be_visible();

    hotkeys.reset(SIDEBAR).click();
    expect(&hotkeys.conflict(SIDEBAR)).to_have_count(0);
}

/// A config that an older version saved can name an action the app no longer has. It does nothing, so there is nothing to reset.
fn override_of_nothing() {
    let overrides = json!({ "terminal.openLinkInDefaultBrowser": "Mod+Shift+Mouse:Left" });
    let board = OneAgent {
        config: json!({ "hotkeyOverrides": overrides }),
        without_session: true,
        ..OneAgent::default()
    };
    let hotkeys = Hotkeys::open_in(board.launch());
    let stored: Value = hotkeys
        .page
        .evaluate("async () => (await window.electronAPI.config.getGlobal()).hotkeyOverrides");
    assert_eq!(stored, overrides);

    let reset_all = hotkeys.page.get_by_test_id("hotkeys-reset-all");
    expect(&reset_all).to_be_disabled();
    expect(&hotkeys.tab.get_by_text("Custom")).to_have_count(0);
    hotkeys.rebind(SIDEBAR, "Control+Shift+G");
    expect(&hotkeys.custom(SIDEBAR)).to_be_visible();
    expect(&reset_all).to_be_enabled();
}
