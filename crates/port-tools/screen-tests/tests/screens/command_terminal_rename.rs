//! A Command Terminal gets a name: by the pencil beside its title, by the first item of its menu, and by a right click on its row in the
//! rail, which opens the same menu.
//!
//! A saved name also tells the app to leave this terminal alone when it makes up names by itself. So what is sent is looked at as well.
use serde_json::{Value, json};

use super::command_terminal_rail::{WIDE, frame_of, launch_project, open_terminals, terminal_of};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "Renaming a Command Terminal > the pencil opens the field with the name selected, nothing shifts, and Enter saves and returns to the terminal",
        by_the_pencil,
    ),
    (
        "Renaming a Command Terminal > Escape puts the old name back and sends nothing",
        escape_sends_nothing,
    ),
    (
        "Renaming a Command Terminal > an empty name returns the title to Command Terminal N",
        empty_name,
    ),
    (
        "Renaming a Command Terminal > an input method's Enter and Escape belong to its composition: the field neither saves nor cancels",
        input_method,
    ),
    (
        "Renaming a Command Terminal > Enter on a terminal nobody named saves its number as the user's choice, once; a click away with nothing changed sends nothing",
        enter_without_a_change,
    ),
    (
        "Renaming a Command Terminal > a click elsewhere with nothing changed closes the field and sends nothing, and still saves a changed name",
        click_elsewhere,
    ),
    (
        "Renaming a Command Terminal > Rename is first in the ... menu and opens the same field",
        first_in_the_menu,
    ),
    (
        "Renaming a Command Terminal > Rename is off with its reason while the terminal is still starting",
        while_it_starts,
    ),
    (
        "Renaming a Command Terminal > a Running row's right-click is the terminal's whole ... menu, and its Rename edits the row in place",
        menu_of_a_row,
    ),
    (
        "Renaming a Command Terminal > Show changes from a Running row brings that terminal up with its Changes open",
        changes_from_a_row,
    ),
    (
        "Renaming a Command Terminal > Escape closes the row menu and nothing under it",
        escape_closes_the_menu,
    ),
    (
        "Renaming a Command Terminal > a click outside the row menu closes it and runs none of its items",
        click_outside_the_menu,
    ),
]);

const STEP: u64 = 3_000;
/// The title of a terminal without a name.
const UNNAMED: &str = "Command Terminal 1";
const NAME: &str = "Auth refactor";

/// The panel, with the header of its first terminal.
struct App {
    page: Page,
    terminal: Locator,
    pencil: Locator,
    field: Locator,
    title: Locator,
}

impl App {
    #[track_caller]
    fn launch(scripts: &[&str]) -> Self {
        let how = Open {
            size: Some(WIDE),
            ..Open::default()
        };
        let page = launch_project(&how, scripts);
        let terminal = terminal_of(&page, "slot-1");
        Self {
            page,
            pencil: terminal.get_by_test_id("command-bar-rename"),
            field: terminal.get_by_test_id("command-bar-name-field"),
            title: terminal.get_by_test_id("command-bar-label"),
            terminal,
        }
    }

    #[track_caller]
    fn open(terminals: usize) -> Self {
        let app = Self::launch(&[]);
        open_terminals(&app.page, terminals);
        app
    }

    /// Two terminals, with the first one over the other.
    #[track_caller]
    fn open_expanded() -> Self {
        let app = Self::open(2);
        app.terminal.get_by_test_id("command-bar-expand").click();
        app
    }

    #[track_caller]
    fn expect_expanded(&self, slot: &str) {
        expect(&frame_of(&self.page, slot)).to_have_attribute("data-expanded", "true");
    }

    /// Types into whatever has the keyboard.
    #[track_caller]
    fn type_and_save(&self, name: &str) {
        self.page.type_text(name);
        self.page.press("Enter");
    }

    /// Each name that was sent, in order. `null` takes a name away.
    #[track_caller]
    fn sent_names(&self) -> Value {
        self.page
            .evaluate("() => (window.__mockRenameTransientCalls ?? []).map((call) => call.name)")
    }

    /// Whether the user has decided on the name of the first terminal, by what the page heard from the core.
    #[track_caller]
    fn is_named_by_user(&self) -> bool {
        self.page.read(
            "() => window.__zustandStores.session.getState().sessions.some((session) => (
              session.commandTerminalSlot === 'slot-1' && session.commandTerminalNamedByUser === true
            ))",
            (),
        )
    }

    /// The heading above the rows of the terminals. It is no button, so a click on it only takes the keyboard away.
    #[track_caller]
    fn heading(&self) -> Locator {
        let heading = self
            .page
            .get_by_test_id("command-terminal-running")
            .locator("xpath=preceding-sibling::div[1]");
        expect(&heading).to_have_text("Running");
        heading
    }

    /// The row of a terminal in the rail.
    fn row(&self, slot: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="command-terminal-running-row"][data-command-slot="{slot}"]"#
        ))
    }

    fn row_menu(&self) -> Locator {
        self.page.get_by_test_id("command-terminal-row-menu")
    }

    fn windows(&self) -> Locator {
        self.page.get_by_test_id("command-terminal-window")
    }
}

/// Both are the same, but for one pixel.
#[track_caller]
fn expect_same(seen: f64, wanted: f64) {
    assert!((seen - wanted).abs() <= 1.0, "{seen} and not {wanted}");
}

fn by_the_pencil() {
    let app = App::open(1);
    expect(&app.pencil).to_be_enabled();
    expect(&app.pencil).to_have_accessible_name("Rename terminal");
    expect(&app.title).to_have_text(UNNAMED);
    let header = app.terminal.get_by_test_id("command-bar-header");
    let folder = app.terminal.get_by_test_id("command-bar-folder-button");
    let changes = app.terminal.get_by_test_id("command-bar-changes-toggle");
    let height = header.bounding_box().height;
    let folder_at = folder.bounding_box().x;
    let changes_at = changes.bounding_box().x;
    let title_at = app.title.bounding_box().x;

    app.pencil.click();
    expect(&app.field).to_be_focused();
    expect(&app.field).to_have_value(UNNAMED);
    let selection = app
        .field
        .evaluate("(input) => [input.selectionStart, input.selectionEnd, input.value.length]");
    assert_eq!(selection[0], 0);
    assert_eq!(selection[1], selection[2]);

    // The field takes the place of the title, and nothing moves.
    expect_same(header.bounding_box().height, height);
    expect_same(folder.bounding_box().x, folder_at);
    expect_same(changes.bounding_box().x, changes_at);
    let text_at = app.field.evaluate(
        "(input) => input.getBoundingClientRect().left + parseFloat(getComputedStyle(input).paddingLeft)",
    );
    expect_same(text_at.as_f64().expect("a place"), title_at);

    // The old name is selected, so the first letter takes it away.
    app.type_and_save(NAME);
    expect(&app.field).to_have_count(0);
    expect(&app.title).to_have_text(NAME);
    assert_eq!(app.sent_names(), json!([NAME]));
    let has_keyboard = || {
        app.page.evaluate(
            r#"() => {
              const active = document.activeElement;
              return !!active?.classList.contains('xterm-helper-textarea')
                && !!active.closest('[data-testid="command-terminal-window"][data-command-slot="slot-1"]');
            }"#,
        )
    };
    poll(has_keyboard).timeout(STEP).to_be(true);
}

fn escape_sends_nothing() {
    let app = App::open(1);
    app.pencil.click();
    app.page.type_text("Something else");
    app.page.press("Escape");

    expect(&app.field).to_have_count(0);
    expect(&app.title).to_have_text(UNNAMED);
    assert_eq!(app.sent_names(), json!([]));
    // The key was for the field, and not for the panel.
    expect(&app.windows()).to_have_count(1);
}

fn empty_name() {
    let app = App::open(1);
    app.pencil.click();
    app.type_and_save(NAME);
    expect(&app.title).to_have_text(NAME);

    app.pencil.click();
    app.page.press("Delete");
    expect(&app.field).to_have_value("");
    // The empty field shows what the title goes back to.
    expect(&app.field).to_have_attribute("placeholder", UNNAMED);
    app.page.press("Enter");
    expect(&app.title).to_have_text(UNNAMED);
    assert_eq!(app.sent_names(), json!([NAME, null]));
}

fn input_method() {
    let app = App::open(1);
    app.pencil.click();
    expect(&app.field).to_be_focused();
    // With a changed name, Enter would have something to save.
    app.page.type_text(NAME);
    expect(&app.field).to_have_value(NAME);

    // Enter takes a word that the input method offers, and Escape gives up what is being written.
    for key in ["Enter", "Escape"] {
        app.field.evaluate_with(
            "(input, key) => {
              input.dispatchEvent(new KeyboardEvent('keydown', { key, isComposing: true, bubbles: true, cancelable: true }));
            }",
            key,
        );
        expect(&app.field).to_be_visible();
        expect(&app.field).to_have_value(NAME);
        assert_eq!(app.sent_names(), json!([]));
    }

    // Without an input method at work the same key saves, so the field did not just ignore it.
    app.page.press("Enter");
    expect(&app.field).to_have_count(0);
    expect(&app.title).to_have_text(NAME);
    assert_eq!(app.sent_names(), json!([NAME]));
}

fn enter_without_a_change() {
    let app = App::open(1);
    expect(&app.pencil).to_be_enabled();
    assert!(!app.is_named_by_user());

    app.pencil.click();
    expect(&app.field).to_have_value(UNNAMED);
    app.page.press("Enter");
    expect(&app.field).to_have_count(0);
    // The user has chosen the number as its name, so the app gives it no other.
    let sent: Vec<Value> = app
        .page
        .read("() => window.__mockRenameTransientCalls ?? []", ());
    let is_cleared_once = matches!(
        &sent[..],
        [one] if one["sessionId"].is_string() && one["name"].is_null()
    );
    assert!(is_cleared_once, "{sent:?}");
    expect(&app.title).to_have_text(UNNAMED);

    // After that there is nothing left to save.
    poll(|| app.is_named_by_user()).timeout(STEP).to_be(true);
    app.pencil.click();
    expect(&app.field).to_have_value(UNNAMED);
    app.page.press("Enter");
    expect(&app.field).to_have_count(0);
    assert_eq!(app.sent_names().as_array().map(Vec::len), Some(1));
    expect(&app.title).to_have_text(UNNAMED);
}

fn click_elsewhere() {
    let app = App::open(1);
    expect(&app.pencil).to_be_enabled();
    let heading = app.heading();

    app.pencil.click();
    expect(&app.field).to_have_value(UNNAMED);
    heading.click();
    expect(&app.field).to_have_count(0);
    assert_eq!(app.sent_names(), json!([]));
    expect(&app.title).to_have_text(UNNAMED);
    assert!(!app.is_named_by_user());

    // The same click saves a name that was typed, so the field did hear it before.
    app.pencil.click();
    expect(&app.field).to_be_focused();
    app.page.type_text(NAME);
    heading.click();
    expect(&app.field).to_have_count(0);
    expect(&app.title).to_have_text(NAME);
    assert_eq!(app.sent_names(), json!([NAME]));
}

fn first_in_the_menu() {
    let app = App::open(1);
    app.terminal
        .get_by_role(&Role::named("button", "Actions"))
        .click();
    let first = app.page.locator(r#"[role="menu"] button"#).first();
    expect(&first).to_have_attribute("data-testid", "command-bar-kebab-rename");
    first.click();
    expect(&app.field).to_be_focused();
    app.type_and_save("From the menu");
    expect(&app.title).to_have_text("From the menu");
}

fn while_it_starts() {
    let app = App::launch(&[include_str!("seeds/command_terminal_rename.js")]);
    open_command_terminal(&app.page);
    expect(&app.pencil).to_be_disabled();
    expect(&app.pencil).to_have_accessible_description("Available once the terminal starts");
    // Its mark in the folded rail rests. Nothing works yet, and nothing waits for the user.
    app.page
        .get_by_test_id("command-terminal-rail-toggle")
        .click();
    let mark = app
        .page
        .locator(r#"[data-testid="command-terminal-running-chip"][data-command-slot="slot-1"]"#);
    expect(&mark).to_have_attribute("data-activity", "starting");
    expect(&mark.locator("[data-mark]")).to_have_attribute("data-mark", "agent-idle");

    app.page
        .evaluate("() => { window.__releaseTerminalStart(); }");
    expect(&app.pencil).to_be_enabled();
}

fn menu_of_a_row() {
    let app = App::open_expanded();
    app.expect_expanded("slot-1");
    app.row("slot-2").right_click();
    let menu = app.row_menu();
    expect(&menu).to_be_visible();
    let items = menu
        .locator("button")
        .evaluate_all("(all) => all.map((item) => item.getAttribute('data-testid'))");
    let wanted = [
        "rename",
        "open-folder",
        "commands",
        "prompts",
        "switch-branch",
        "toggle-changes",
        "toggle-shell",
        "toggle-browser",
        "stop",
    ]
    .map(|item| format!("command-terminal-row-menu-{item}"));
    assert_eq!(items, json!(wanted));

    menu.get_by_test_id("command-terminal-row-menu-rename")
        .click();
    expect(&menu).to_have_count(0);
    let row = app.row("slot-2");
    let field = row.get_by_test_id("command-terminal-running-name-field");
    expect(&field).to_be_focused();
    expect(&field).to_have_value("Command Terminal 2");
    app.type_and_save("DB migration review");

    expect(&row.get_by_test_id("command-terminal-running-expand"))
        .to_have_text("DB migration review");
    // Only the row was used. The first terminal is still in front, and the header of the second has the name too.
    app.expect_expanded("slot-1");
    expect(&terminal_of(&app.page, "slot-2").get_by_test_id("command-bar-label"))
        .to_have_text("DB migration review");
}

fn changes_from_a_row() {
    let app = App::open_expanded();
    app.expect_expanded("slot-1");
    let item = app
        .page
        .get_by_test_id("command-terminal-row-menu-toggle-changes");
    app.row("slot-2").right_click();
    item.click();

    app.expect_expanded("slot-2");
    let with_changes = || -> Vec<String> {
        app.page.read(
            "() => [...window.__zustandStores.session.getState().changesOpenTasks]",
            (),
        )
    };
    poll(with_changes)
        .timeout(STEP)
        .until(|owners| owners.iter().any(|owner| owner.contains("slot-2")));
    expect(&app.row("slot-2")).to_have_attribute("data-front", "true");
    expect(&app.row("slot-1")).to_have_attribute("data-front", "false");

    // The menu knows of it, and offers the way back.
    app.row("slot-2").right_click();
    expect(&item).to_have_text("Hide changes");
    app.page.press("Escape");
    expect(&app.row_menu()).to_have_count(0);
}

fn escape_closes_the_menu() {
    let app = App::open_expanded();
    app.row("slot-2").right_click();
    expect(&app.row_menu()).to_be_visible();
    app.page.press("Escape");
    expect(&app.row_menu()).to_have_count(0);
    expect(&app.windows()).to_have_count(2);
    app.expect_expanded("slot-1");
}

fn click_outside_the_menu() {
    let app = App::open_expanded();
    app.row("slot-2").right_click();
    expect(&app.row_menu()).to_be_visible();
    app.heading().click();
    expect(&app.row_menu()).to_have_count(0);
    expect(&app.windows()).to_have_count(2);
    app.expect_expanded("slot-1");
    let field = app
        .row("slot-2")
        .get_by_test_id("command-terminal-running-name-field");
    expect(&field).to_have_count(0);
    assert_eq!(app.sent_names(), json!([]));
}
