//! The Shortcuts tab: a list whose rows open into an editor. Each shortcut is in the file of the team or in the personal one, and an edit
//! must land in the right file, on the right shortcut, and only when it is complete.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{create_project, launch_seeded, open_settings, run_id, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Duplicate puts the copy under its source, Scope moves a shortcut between the board files, and Command stays one line",
        copied_moved_and_edited,
    ),
    (
        "Typing in Command right after Label saves keeps every character once the reload lands",
        typed_over_a_reload,
    ),
    (
        "A shortcut added and removed before the list reloads leaves the Team file empty",
        added_and_removed,
    ),
    (
        "A new shortcut writes nothing until it has a label and a command",
        new_one_is_complete_first,
    ),
    (
        "Clearing a saved command is refused, and a blank shortcut already in the file survives other saves",
        cleared_command,
    ),
    (
        "Hand-written entries (a repeated id, no id, no command) each save as their own row",
        written_by_hand,
    ),
    (
        "A refused move to Personal keeps the shortcut in the Team file, and leaving a field sends it again",
        refused_move,
    ),
]);

#[derive(Deserialize)]
struct Shortcut {
    id: Option<String>,
    label: String,
    command: Option<String>,
}

#[derive(Deserialize)]
struct Files {
    team: Vec<Shortcut>,
    local: Vec<Shortcut>,
}

fn labels(shortcuts: &[Shortcut]) -> Vec<&str> {
    shortcuts
        .iter()
        .map(|shortcut| shortcut.label.as_str())
        .collect()
}

struct Tab {
    page: Page,
    label: Locator,
    command: Locator,
    error: Locator,
    /// All rows, whatever their id is.
    rows: Locator,
}

impl Tab {
    /// The app with these shortcuts in the file of the team. The settings are still closed.
    #[track_caller]
    fn seeded(team: &Value) -> Self {
        let page = launch_seeded(include_str!("seeds/settings_shortcuts.js"));
        create_project(&page, &format!("Shortcuts {}", run_id()));
        let tab = Self {
            label: page.get_by_test_id("shortcut-label"),
            command: page.get_by_test_id("shortcut-command"),
            error: page.get_by_test_id("shortcut-error"),
            rows: page.locator(r#"[data-testid^="shortcut-row-"]"#),
            page,
        };
        tab.seed(team);
        tab
    }

    #[track_caller]
    fn seed(&self, team: &Value) {
        self.page.evaluate_with(
            "(files) => window.__shortcuts.seed(files)",
            json!({ "team": team, "local": [] }),
        );
    }

    #[track_caller]
    fn open(&self) {
        open_settings(&self.page);
        self.page
            .get_by_role(&Role::exactly("button", "Shortcuts"))
            .click();
    }

    #[track_caller]
    fn files(&self) -> Files {
        self.page
            .read("() => window.__shortcuts.files", Value::Null)
    }

    /// The command of a shortcut in the file of the team.
    #[track_caller]
    fn command_of(&self, label: &str) -> Option<String> {
        let team = self.files().team;
        let found = team.into_iter().find(|shortcut| shortcut.label == label);
        found.and_then(|shortcut| shortcut.command)
    }

    #[track_caller]
    fn expect_team(&self, wanted: &[&str]) {
        poll(|| json!(labels(&self.files().team))).to_be(json!(wanted));
    }

    #[track_caller]
    fn expect_files(&self, team: &[&str], local: &[&str]) {
        poll(|| self.both_files()).to_be(json!({ "team": team, "local": local }));
    }

    #[track_caller]
    fn both_files(&self) -> Value {
        let files = self.files();
        json!({ "team": labels(&files.team), "local": labels(&files.local) })
    }

    /// The label and the command of each shortcut of the team.
    #[track_caller]
    fn expect_entries(&self, wanted: &[[&str; 2]]) {
        poll(|| {
            let team = self.files().team;
            let entries = team
                .iter()
                .map(|shortcut| json!([shortcut.label, shortcut.command]));
            Value::from_iter(entries)
        })
        .to_be(json!(wanted));
    }

    /// How many times the page wrote one of the files.
    #[track_caller]
    fn writes(&self) -> Value {
        self.page.evaluate("() => window.__shortcuts.writes")
    }

    #[track_caller]
    fn assert_nothing_written(&self) {
        settle_frames(&self.page, 2);
        assert_eq!(self.writes(), 0);
    }

    /// The page reads the list again after each write. This holds the answer back.
    #[track_caller]
    fn hold_reads(&self) {
        self.page.evaluate("() => { window.__shortcuts.hold(); }");
    }

    /// Lets the answers through, and waits until more than this many have arrived.
    #[track_caller]
    fn release_reads(&self, more_than: i64) {
        self.page
            .evaluate("() => { window.__shortcuts.release(); }");
        poll(|| {
            self.page
                .read::<i64>("() => window.__shortcuts.reads", Value::Null)
        })
        .until(|reads| *reads > more_than);
    }

    /// A part of the row with this id.
    fn part(&self, part: &str, id: &str) -> Locator {
        self.page.get_by_test_id(&format!("shortcut-{part}-{id}"))
    }

    /// The same part of all rows.
    fn parts(&self, part: &str) -> Locator {
        self.page
            .locator(&format!(r#"[data-testid^="shortcut-{part}-"]"#))
    }

    fn scope(&self, name: &str) -> Locator {
        self.page
            .get_by_test_id("shortcut-scope")
            .get_by_text_exactly(name)
    }

    #[track_caller]
    fn add(&self) {
        self.page.get_by_test_id("add-shortcut").click();
    }

    /// Puts a command into the open editor, and saves it.
    #[track_caller]
    fn save_command(&self, command: &str) {
        self.command.fill(command);
        self.command.press("Enter");
    }
}

fn copied_moved_and_edited() {
    let tab = Tab::seeded(&json!([
        { "id": "editor", "label": "Open editor", "icon": "code", "command": "code ." },
        { "id": "terminal", "label": "Open terminal", "icon": "terminal", "command": "wt" },
    ]));
    tab.open();
    expect(&tab.part("row", "editor")).to_be_visible();

    tab.part("duplicate", "editor").click();
    tab.expect_team(&["Open editor", "Open editor copy", "Open terminal"]);
    let copy = tab.files().team.swap_remove(1);
    assert_eq!(copy.command.as_deref(), Some("code ."));
    assert_ne!(copy.id.as_deref(), Some("editor"));

    tab.part("summary", "terminal").click();
    tab.scope("Personal").click();
    tab.expect_files(&["Open editor", "Open editor copy"], &["Open terminal"]);
    expect(&tab.part("tag", "terminal")).to_have_attribute("data-tag", "personal");

    // Enter saves the command, and puts no new line into it.
    tab.part("summary", "editor").click();
    tab.command.click();
    tab.command.press("End");
    tab.command.press_sequentially(" --wait");
    tab.command.press("Enter");
    poll(|| {
        let team = tab.files().team;
        let editor = team
            .into_iter()
            .find(|shortcut| shortcut.id.as_deref() == Some("editor"));
        editor.and_then(|shortcut| shortcut.command)
    })
    .to_be(Some("code . --wait".to_owned()));
    expect(&tab.command).not().to_be_focused();
}

fn typed_over_a_reload() {
    let tab = Tab::seeded(&json!([{ "id": "alpha", "label": "Alpha", "command": "echo" }]));
    tab.open();
    tab.part("summary", "alpha").click();
    expect(&tab.label).to_be_visible();
    tab.hold_reads();

    // The click takes the focus from the label, which saves it.
    tab.label.fill("Alpha two");
    tab.command.click();
    tab.command.press("End");
    tab.command.press_sequentially(" one two");
    tab.expect_team(&["Alpha two"]);
    tab.release_reads(0);
    settle_frames(&tab.page, 2);

    tab.command.press_sequentially(" three");
    tab.command.press("Enter");
    poll(|| tab.files().team.swap_remove(0).command).to_be(Some("echo one two three".to_owned()));
    assert_eq!(tab.files().team[0].label, "Alpha two");
}

fn added_and_removed() {
    let tab = Tab::seeded(&json!([]));
    tab.open();
    tab.hold_reads();

    tab.add();
    tab.label.fill("Open editor");
    tab.save_command("code .");
    tab.expect_team(&["Open editor"]);
    // The page has not read the list again, so its store knows nothing of the shortcut.
    tab.parts("delete").click();
    tab.expect_team(&[]);

    tab.release_reads(1);
    expect(&tab.rows).to_have_count(0);
    assert!(tab.files().team.is_empty(), "it came back");
}

fn new_one_is_complete_first() {
    let tab = Tab::seeded(&json!([]));
    tab.open();
    tab.add();
    expect(&tab.label).to_be_visible();
    tab.assert_nothing_written();
    expect(&tab.label).to_have_value("");
    expect(&tab.command).to_have_value("");
    expect(&tab.label).to_be_focused();

    // With only a label it is thrown away, when the panel closes and when another tab opens.
    tab.label.fill("Half done");
    tab.page.press("Escape");
    expect(&tab.page.locator(r#"h2:has-text("Settings")"#)).to_be_hidden();
    tab.assert_nothing_written();

    tab.open();
    expect(&tab.rows).to_have_count(0);
    tab.add();
    tab.scope("Personal").click();
    tab.label.fill("Half done");
    tab.page.get_by_test_id("settings-tab-boardPrompts").click();
    expect(&tab.label).to_have_count(0);
    tab.assert_nothing_written();

    add_again_and_remove(&tab);
    saved_to_the_file_of_its_scope(&tab);
}

/// A second click on Add goes back to the row that is not saved yet.
#[track_caller]
fn add_again_and_remove(tab: &Tab) {
    tab.page.get_by_test_id("settings-tab-shortcuts").click();
    expect(&tab.rows).to_have_count(0);
    tab.add();
    expect(&tab.parts("name")).to_have_text("New shortcut");
    expect(&tab.parts("duplicate")).to_be_disabled();

    tab.label.fill("Half done");
    tab.command.click();
    expect(&tab.label).not().to_be_focused();
    tab.add();
    expect(&tab.label).to_be_focused();
    expect(&tab.label).to_have_value("Half done");
    expect(&tab.rows).to_have_count(1);

    tab.parts("delete").click();
    expect(&tab.rows).to_have_count(0);
    tab.assert_nothing_written();
}

#[track_caller]
fn saved_to_the_file_of_its_scope(tab: &Tab) {
    tab.page.get_by_test_id("settings-tab-shortcuts").click();
    tab.add();
    tab.scope("Personal").click();
    tab.label.fill("Mine");
    tab.save_command("wt");
    poll(|| json!(labels(&tab.files().local))).to_be(json!(["Mine"]));

    tab.add();
    expect(&tab.label).to_be_focused();
    tab.label.fill("Ours");
    tab.command.fill("code .");
    press_while_it_saves(tab);
    // The file that gets the shortcut is written first, and only then the other one.
    tab.expect_files(&[], &["Ours", "Mine"]);

    // Those of the team stand first, and the editor stays on its own row.
    tab.scope("Team").click();
    tab.expect_files(&["Ours"], &["Mine"]);
    expect(&tab.parts("name")).to_have_texts(&["Ours", "Mine"]);
    expect(&tab.label).to_have_value("Ours");
}

/// The press on Personal takes the focus from the command, which saves for the team and reads the list again. The button comes up only
/// after that. A row that is made anew in between would lose the click.
#[track_caller]
fn press_while_it_saves(tab: &Tab) {
    let reads = tab.page.evaluate("() => window.__shortcuts.reads");
    tab.scope("Personal").hover();
    tab.page.mouse_down();
    tab.page.wait_for_function(
        "(reads) => window.__shortcuts.files.team.length === 1 && window.__shortcuts.reads > reads",
        reads,
        5_000,
    );
    settle_frames(&tab.page, 2);
    tab.page.mouse_up();
}

fn cleared_command() {
    let tab = Tab::seeded(&json!([
        { "id": "alpha", "label": "Alpha", "command": "echo" },
        { "id": "blank", "label": "New Action", "icon": "hammer", "command": "" },
        { "id": "omega", "label": "Omega", "command": "ls" },
    ]));
    tab.open();
    let alpha = tab.part("summary", "alpha");
    alpha.click();
    tab.save_command("");
    expect(&tab.error).to_be_visible();
    // The row does not close before that is mended.
    alpha.click();
    expect(&tab.error).to_be_visible();
    assert_eq!(tab.writes(), 0);

    // Another row takes its place, and the edit is gone.
    tab.part("summary", "omega").click();
    expect(&tab.error).to_have_count(0);
    tab.save_command("ls -la");
    poll(|| {
        let team = tab.files().team;
        Value::from_iter(team.into_iter().map(|shortcut| shortcut.command))
    })
    .to_be(json!(["echo", "", "ls -la"]));
    alpha.click();
    expect(&tab.command).to_have_value("echo");
}

/// Somebody can write the file by hand, with an id twice, without one, and without a command.
fn written_by_hand() {
    let by_hand = json!([
        { "id": "dup", "label": "First", "command": "echo first" },
        { "id": "dup", "label": "Second", "command": "echo second" },
        { "label": "Loose", "command": "echo loose" },
        { "id": "nocmd", "label": "No command" },
    ]);
    let tab = Tab::seeded(&by_hand);
    tab.open();
    // The ids of the rows are made up by the page, so a row is found by its name.
    let summary = |name: &str| tab.parts("summary").having_text(name);
    let seed_again = || {
        tab.seed(&by_hand);
        expect(&tab.rows).to_have_count(4);
    };
    expect(&tab.rows).to_have_count(4);

    // An edit of one of the two with the same id leaves the other.
    summary("First").click();
    tab.label.fill("First edited");
    tab.label.press("Enter");
    tab.expect_entries(&[
        ["First edited", "echo first"],
        ["Second", "echo second"],
        ["Loose", "echo loose"],
        ["No command", ""],
    ]);
    let mut ids: Vec<_> = tab.files().team.into_iter().map(|row| row.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4, "{ids:?}");

    // So does removing one.
    seed_again();
    let second = tab.rows.having_text("Second");
    second
        .locator(r#"[data-testid^="shortcut-delete-"]"#)
        .click();
    tab.expect_entries(&[
        ["First", "echo first"],
        ["Loose", "echo loose"],
        ["No command", ""],
    ]);
    expect(&tab.rows).to_have_count(3);

    // The one without an id gets one as it is saved, and its row stays open while the list is read again.
    seed_again();
    tab.hold_reads();
    summary("Loose").click();
    tab.save_command("echo loose two");
    poll(|| tab.command_of("Loose")).to_be(Some("echo loose two".to_owned()));
    let team = tab.files().team;
    let has_id = |row: &Shortcut| row.id.as_ref().is_some_and(|id| !id.is_empty());
    assert!(team.iter().all(has_id), "a row has no id");
    tab.release_reads(0);
    settle_frames(&tab.page, 2);
    expect(&tab.command).to_be_visible();
    expect(&tab.command).to_have_value("echo loose two");
    expect(&tab.label).to_have_value("Loose");

    // The one without a command says so, and is saved when it has one.
    seed_again();
    summary("No command").click();
    expect(&tab.command).to_have_value("");
    tab.label.fill("No command two");
    tab.label.press("Enter");
    expect(&tab.error).to_be_visible();
    tab.save_command("echo set");
    poll(|| tab.command_of("No command two")).to_be(Some("echo set".to_owned()));
    expect(&tab.error).to_have_count(0);
}

fn refused_move() {
    let refusal = "kangentic.local.json could not be read, so this change was not saved to it. Fix the file and try again.";
    let tab = Tab::seeded(&json!([{ "id": "alpha", "label": "Alpha", "command": "echo" }]));
    let refuse = |reason: Option<&str>| {
        tab.page.evaluate_with(
            "(reason) => { window.__shortcuts.refusal = reason; }",
            reason,
        );
    };
    refuse(Some(refusal));
    // The row then has only its own copy to compare with.
    tab.hold_reads();
    tab.open();

    tab.part("summary", "alpha").click();
    tab.scope("Personal").click();
    let toast = tab
        .page
        .get_by_test_id("toast")
        .having_text("Couldn't save shortcuts");
    expect(&toast).timeout(5_000).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text(refusal);
    assert_eq!(tab.both_files(), json!({ "team": ["Alpha"], "local": [] }));

    // To leave a field sends the row again, with nothing changed in it.
    refuse(None);
    tab.label.focus();
    tab.label.blur();
    tab.expect_files(&[], &["Alpha"]);
}
