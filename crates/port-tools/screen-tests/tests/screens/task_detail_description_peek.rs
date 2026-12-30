//! While an agent works, the window of its task shows the terminal, and the description opens beside it by the menu or by Ctrl+Shift+K. Without
//! these it cannot be read there, or opening it starts the terminal anew.
use serde_json::json;

use crate::app::mark_first_output;
use crate::board::{open_also, wait_for_sessions};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Task Detail description peek > kebab menu item toggles description strip",
        by_the_menu,
    ),
    (
        "Task Detail description peek > kebab item is absent when there is no description content",
        absent_without_a_description,
    ),
    (
        "Task Detail description peek > Mod+Shift+K toggles the description strip",
        by_the_key,
    ),
    (
        "Task Detail description peek > kebab item is absent when the session is suspended",
        absent_while_paused,
    ),
    (
        "Task Detail description peek > kebab item is absent when the session is queued",
        absent_while_queued,
    ),
    (
        "Task Detail description peek > toggling the peek does not remount the terminal",
        terminal_stays,
    ),
    (
        "Task Detail description peek > preparing state peek is available and opens as a side panel beside the launch overlay",
        beside_the_cover_of_a_start,
    ),
    (
        "Task Detail description peek > description peek renders as a resizable side panel beside the terminal during an active session",
        beside_the_terminal,
    ),
    (
        "Task Detail description peek > description-only view has no height cap when there is no session at all",
        whole_without_an_agent,
    ),
    (
        "Task Detail description peek > kebab item appears when hasDescriptionContent is satisfied by priority alone",
        only_a_priority,
    ),
    (
        "Task Detail description peek > description peek and the Changes panel are mutually exclusive",
        one_panel_at_a_time,
    ),
]);

const DESCRIPTION: &str = "Implement the OAuth login flow with PKCE";
const SHOW: &str = "text=Show description";
const HIDE: &str = "text=Hide description";

/// A task in Executing whose agent runs.
fn running(description: &str) -> OneAgent {
    OneAgent {
        lane: Some("Executing"),
        task: json!({
            "description": description,
            "worktree_path": "/mock/worktrees/description-peek",
            "branch_name": "feature/description-peek",
            "base_branch": "main",
        }),
        ..OneAgent::default()
    }
}

/// The same without an agent.
fn without_agent() -> OneAgent {
    OneAgent {
        lane: Some("Executing"),
        task: json!({ "description": DESCRIPTION, "base_branch": "main" }),
        without_session: true,
        ..OneAgent::default()
    }
}

/// The window of the task.
struct Window {
    page: Page,
    dialog: Locator,
    menu_button: Locator,
    /// The words of the description, wherever the window shows them.
    description: Locator,
    /// The panel that has the description beside the terminal.
    panel: Locator,
    /// What stands between the terminal and a panel.
    divider: Locator,
}

impl Window {
    /// Opens the app and clicks the card.
    #[track_caller]
    fn open(app: &OneAgent) -> Self {
        let page = app.launch();
        wait_for_sessions(&page);
        Self::open_in(page)
    }

    #[track_caller]
    fn open_in(page: Page) -> Self {
        card(&page).click();
        Self::of(page)
    }

    /// The window that the page has opened.
    #[track_caller]
    fn of(page: Page) -> Self {
        let dialog = page.get_by_test_id("task-detail-dialog");
        dialog.wait_visible(5_000);
        Self {
            menu_button: dialog.locator(r#"[aria-label="Actions"]"#),
            description: dialog.locator(&format!("text={DESCRIPTION}")),
            panel: dialog.get_by_test_id("task-detail-description-panel"),
            divider: dialog.get_by_test_id("task-detail-split-divider"),
            page,
            dialog,
        }
    }

    #[track_caller]
    fn choose(&self, item: &str) {
        self.menu_button.click();
        self.page.locator(item).click();
    }

    /// The same, for a case that also claims that the menu has it.
    #[track_caller]
    fn expect_and_choose(&self, item: &str) {
        self.menu_button.click();
        let item = self.page.locator(item);
        expect(&item).to_be_visible();
        item.click();
    }

    /// Closes the window by the key that a terminal does not take.
    #[track_caller]
    fn close(&self) {
        self.page.press("Control+Shift+W");
        self.expect_gone();
    }

    #[track_caller]
    fn expect_gone(&self) {
        expect(&self.dialog).not().timeout(8_000).to_be_visible();
    }
}

fn card(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .locator("text=The one task")
        .first()
}

fn by_the_menu() {
    let window = Window::open(&running(DESCRIPTION));
    expect(&window.description).not().to_be_visible();
    window.choose(SHOW);
    expect(&window.description).timeout(8_000).to_be_visible();
    window.expect_and_choose(HIDE);
    expect(&window.description)
        .not()
        .timeout(8_000)
        .to_be_visible();
    window.close();
}

fn by_the_key() {
    let window = Window::open(&running(DESCRIPTION));
    expect(&window.description).not().to_be_visible();
    window.page.press("Control+Shift+K");
    expect(&window.description).timeout(8_000).to_be_visible();
    window.page.press("Control+Shift+K");
    expect(&window.description)
        .not()
        .timeout(8_000)
        .to_be_visible();
    window.close();
}

/// The menu of this task does not offer to show the description.
#[track_caller]
fn expect_no_item(app: &OneAgent) {
    let window = Window::open(app);
    expect(&window.menu_button).timeout(8_000).to_be_visible();
    window.menu_button.click();
    // Before the menu is open, no item is there for any task.
    window
        .page
        .locator(r#"[role="menu"]"#)
        .first()
        .wait_visible(5_000);
    expect(&window.page.locator(SHOW)).to_have_count(0);
    window.close();
}

fn absent_without_a_description() {
    expect_no_item(&running(""));
}

fn absent_while_paused() {
    expect_no_item(&OneAgent {
        session: json!({ "status": "suspended", "pid": null }),
        ..running(DESCRIPTION)
    });
}

fn absent_while_queued() {
    expect_no_item(&OneAgent {
        session: json!({ "status": "queued", "pid": null }),
        ..running(DESCRIPTION)
    });
}

fn terminal_stays() {
    let window = Window::open(&running(DESCRIPTION));
    mark_first_output(&window.page, SESSION);
    let terminal = window.dialog.locator(".xterm-helper-textarea").first();
    terminal.wait_attached(8_000);
    // A terminal that was made anew would not have the mark.
    terminal.evaluate("(element) => { element.setAttribute('data-remount-probe', 'same'); }");
    let marked = window
        .dialog
        .locator(r#".xterm-helper-textarea[data-remount-probe="same"]"#);

    window.choose(SHOW);
    expect(&window.description).timeout(8_000).to_be_visible();
    expect(&marked).to_have_count(1);
    window.choose(HIDE);
    expect(&window.description)
        .not()
        .timeout(8_000)
        .to_be_visible();
    expect(&marked).to_have_count(1);
    window.close();
}

fn beside_the_cover_of_a_start() {
    // The agent of another task has its terminal in the panel below, which takes keys too.
    let app = OneAgent {
        after: include_str!("seeds/task_detail_description_peek.js").to_owned(),
        ..without_agent()
    };
    let page = app.launch();
    // The answer of the core would take the progress away again.
    wait_for_sessions(&page);
    page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setSpawnProgress(id, 'Creating worktree...'); }",
        TASK,
    );
    let window = Window::open_in(page);
    // The header has a spinner of its own, so this one is found by the box it is in.
    let spinner = window
        .dialog
        .locator("div.min-h-0.relative.overflow-hidden .animate-spin");
    expect(&spinner).to_be_visible();
    expect(&window.dialog.locator("text=Creating worktree...")).to_be_visible();
    expect(&window.description).not().to_be_visible();
    expect(&window.panel).not().to_be_visible();

    window.expect_and_choose(SHOW);
    expect(&window.panel).timeout(8_000).to_be_visible();
    expect(&window.panel.locator(&format!("text={DESCRIPTION}"))).to_be_visible();
    expect(&window.divider).to_be_visible();
    expect(&spinner).to_be_visible();

    window.expect_and_choose(HIDE);
    expect(&window.panel).not().timeout(8_000).to_be_visible();
    expect(&window.divider).not().to_be_visible();
    // No terminal is there that could take this key.
    window.page.press("Escape");
    window.expect_gone();
}

fn beside_the_terminal() {
    let window = Window::open(&running(DESCRIPTION));
    window.choose(SHOW);
    expect(&window.panel).timeout(8_000).to_be_visible();
    expect(&window.divider).to_be_visible();
    expect(&window.panel.locator(&format!("text={DESCRIPTION}"))).to_be_visible();
    window.close();
}

fn whole_without_an_agent() {
    let page = without_agent().launch();
    wait_for_sessions(&page);
    card(&page).wait_visible(5_000);
    // A click on the card of such a task opens its form.
    open_also(&page, TASK);
    let window = Window::of(page);
    expect(&window.description).timeout(8_000).to_be_visible();
    let classes = window
        .dialog
        .locator("div.px-4.py-3.border-b.border-edge.flex-shrink-0.space-y-2")
        .get_attribute("class")
        .expect("it was found by its classes");
    assert!(!classes.contains("max-h-[25vh]"), "{classes}");
    assert!(!classes.contains("overflow-y-auto"), "{classes}");
    // A window that opened this way does not have the keyboard.
    window.dialog.get_by_test_id("task-detail-close").click();
    window.expect_gone();
}

fn only_a_priority() {
    let window = Window::open(&OneAgent {
        task: json!({
            "description": "",
            "priority": 3,
            "worktree_path": "/mock/worktrees/description-peek",
            "branch_name": "feature/description-peek",
            "base_branch": "main",
        }),
        ..running("")
    });
    expect(&window.menu_button).timeout(8_000).to_be_visible();
    window.expect_and_choose(SHOW);
    // The card behind the window shows the priority too.
    let priority = window
        .panel
        .get_by_role(&Role::exactly("img", "Priority: High"));
    expect(&priority).timeout(8_000).to_be_visible();
    window.close();
}

fn one_panel_at_a_time() {
    let window = Window::open(&running(DESCRIPTION));
    let changes = window.dialog.get_by_test_id("changes-toggle");
    // Only the Changes panel has this button, and both panels have the divider.
    let changes_panel = window.dialog.get_by_test_id("changes-expand");
    expect(&changes).timeout(8_000).to_be_visible();
    changes.click();
    expect(&changes_panel).timeout(8_000).to_be_visible();
    expect(&window.divider).to_be_visible();

    window.expect_and_choose(SHOW);
    expect(&window.panel).timeout(8_000).to_be_visible();
    expect(&changes_panel).not().to_be_visible();
    expect(&window.divider).to_be_visible();

    changes.click();
    expect(&changes_panel).timeout(8_000).to_be_visible();
    expect(&window.panel).not().to_be_visible();

    changes.click();
    expect(&window.divider).not().to_be_visible();
    window.close();
}
