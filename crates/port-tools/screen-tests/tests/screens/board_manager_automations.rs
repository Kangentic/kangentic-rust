//! The automations of a column in the Column Manager, and its built-in first message. Without these a column runs other steps, or in
//! another order, than the user set, a cancelled edit is kept, or a new task's agent is told something else than the row says.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id, settle_frames};
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::gestures::click_past_drag_swallow;
use crate::locator::{Find, Locator, Role, Text, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::free(&[
    (
        "Column automations > adds through the picker and the dialog, and the group decides the trigger",
        adds_through_the_picker,
    ),
    (
        "Column automations > changing When in the dialog moves the row between groups and renumbers both",
        changes_the_trigger,
    ),
    (
        "Column automations > the row switch is the last control, flips the row state, and persists",
        row_switch,
    ),
    (
        "Column automations > clicking the row opens the editor, and its own controls do not",
        row_click,
    ),
    (
        "Column automations > a message is a row with its delivery mode, and the Conversation card has no message field",
        message_row,
    ),
    (
        "Column automations > turning the agent off disables the message row and its picker option, leaving a script alone",
        agent_off,
    ),
    (
        "Column automations > To Do offers On enter with the refused types disabled, and no turn-end group",
        offers_in_to_do,
    ),
    (
        "Column automations > Done offers Run script on enter, which To Do refuses",
        offers_in_done,
    ),
    (
        "Column automations > a Send message row on enter in Done stays listed with its switch off, and its dialog disables On enter",
        message_in_done,
    ),
    (
        "Column automations > the trash removes the row on save, and Cancel puts it back",
        trash,
    ),
    (
        "Column automations > the header tip counts runnable rows, and says nothing when none are left",
        header_tip,
    ),
    (
        "Column automations > the header tip counts a row that an agent added",
        header_tip_after_an_agent,
    ),
    (
        "Column automations > copying a row from another column leaves the original alone",
        copy_is_independent,
    ),
    (
        "Column automations > the picker copies one row twice under two names, and offers no copies on a board without rows",
        copies_twice,
    ),
    (
        "Column automations > a column whose agent reports no turn end offers nothing to add at a turn end",
        no_turn_end,
    ),
    (
        "Column automations > a copy row carries the same marks as the row in its own column",
        marks_of_a_copy,
    ),
    (
        "Column automations > Save with an unnamed automation asks for its name and writes nothing",
        unnamed,
    ),
    (
        "Column automations > a duplicate name blocks Done, and the same name on another column is fine",
        duplicate_name,
    ),
    (
        "Column automations > Cancel discards the dialog edit, and a cancelled NEW row leaves nothing behind",
        cancelled_edit,
    ),
    (
        "Column automations > Escape while editing an existing automation closes only the editor",
        escape_in_the_editor,
    ),
    (
        "Column automations > switching Type away and back keeps the fields, and Done saves only the chosen type",
        switches_type,
    ),
    (
        "Column automations > Trigger is a three-option radiogroup its arrow keys drive",
        trigger_by_keys,
    ),
    (
        "Column automations > All columns prints the real value and says only whether anyone changed it",
        all_columns,
    ),
    (
        "Column automations > the rail glyph, the overview count and the board header tip share one predicate",
        one_count_everywhere,
    ),
    (
        "Column automations > the whole row is the drag target: no grip, the row carries the sortable",
        whole_row_drags,
    ),
    (
        "Column automations > a lone row in a group is no sortable, and still lines up with the group above",
        lone_row,
    ),
    (
        "Column automations > the exit budget is stated before it bites, and only where it can",
        exit_budget,
    ),
    (
        "Column automations > a dragged row stops at the bottom of its own group",
        drag_stops_at_the_group,
    ),
    (
        "Column automations > dragging a row down cannot scroll the pane into empty space",
        drag_scrolls_nothing,
    ),
    (
        "Column automations > dragging a row above another persists the new order",
        drag_reorders,
    ),
    (
        "Column automations > the template-variable picker portals out of the nested dialog and inserts at the caret",
        variable_picker,
    ),
    (
        "Column automations > the picker offers the automation context variables and says which are usually empty",
        automation_variables,
    ),
    (
        "The built-in Send first message row > sits first under On task enter, numbered 1, with the column's own rows from 2, and no delete",
        sits_first,
    ),
    (
        "The built-in Send first message row > is not shown where no agent starts: To Do",
        no_first_message_in_to_do,
    ),
    (
        "The built-in Send first message row > is not shown where no agent starts: Done",
        no_first_message_in_done,
    ),
    (
        "The built-in Send first message row > is shown only while Start an agent here is on",
        follows_the_agent_switch,
    ),
    (
        "The built-in Send first message row > shows the unsaved dot once toggled, and not before",
        unsaved_dot,
    ),
    (
        "The built-in Send first message row > Cancel in its dialog leaves the row's message unchanged",
        cancelled_message,
    ),
    (
        "The built-in Send first message row > is read-only under a Board Profile: switch disabled, no edit or reset",
        read_only_in_a_profile,
    ),
    (
        "The built-in Send first message row > Reset and Save leave no message of its own on the column",
        reset_and_save,
    ),
    (
        "The built-in Send first message row > rewords in its own dialog, resets from its row, and saves on the column",
        rewords,
    ),
    (
        "The built-in Send first message row > takes a Labels Without Condition, shows its mark between the name and the Built-in pill, and saves it on the column",
        labels_condition,
    ),
    (
        "The built-in Send first message row > an Evaluation-only Condition marks the row unsaved and saves on the column",
        evaluation_condition,
    ),
]);

const WAITS_FOR_THE_TURN: &str = "Delivery: waits for the current turn to end.";
const USUAL_MESSAGE: &str = "Sends the task's title, description and attachments";
/// The fields of a column that hold its first message, and those that hold the condition of it.
const MESSAGE: &[&str] = &["first_message_enabled", "first_message"];
const CONDITION: &[&str] = &["first_message_filter", "first_message_condition"];

/// What the tip of a column's header says when anything runs there.
fn runs_here() -> Text {
    pattern("run here|runs here", "")
}

/// An automation that is on.
fn automation(name: &str, kind: &str, trigger: &str, config: &Value) -> Value {
    json!({ "name": name, "type": kind, "trigger": trigger, "config": config })
}

fn script(name: &str, trigger: &str) -> Value {
    let config = json!({ "script": format!("echo {name}") });
    automation(name, "run_script", trigger, &config)
}

fn message(name: &str, text: &str, mode: &str) -> Value {
    let config = json!({ "message": text, "mode": mode });
    automation(name, "send_message", "enter", &config)
}

fn off(mut automation: Value) -> Value {
    automation["enabled"] = json!(false);
    automation
}

/// A page with a project of its own, whose columns have no automations yet.
struct Board {
    page: Page,
}

impl Board {
    #[track_caller]
    fn open() -> Self {
        let page = launch_page();
        create_project(&page, &format!("BoardMgrAuto Test {}", run_id()));
        Self { page }
    }

    /// The same, with the Column Manager open on this column.
    #[track_caller]
    fn at(column: &str) -> Self {
        Self::with(column, &[])
    }

    /// The same, where the column has these automations.
    #[track_caller]
    fn with(column: &str, rows: &[Value]) -> Self {
        let board = Self::open();
        board.seed(column, rows);
        board.open_column(column);
        board
    }

    /// Gives a column these automations without the Column Manager.
    #[track_caller]
    fn seed(&self, column: &str, rows: &[Value]) {
        self.page.evaluate_with(
            "async ({ column, rows }) => {
              const lane = (await window.electronAPI.swimlanes.list()).find((one) => one.name === column);
              await window.electronAPI.automations.replaceForColumn(lane.id, rows, lane.id);
            }",
            json!({ "column": column, "rows": rows }),
        );
    }

    /// These fields of each saved automation of a column, in their order. A field can be one of its settings, such as `script`.
    #[track_caller]
    fn stored(&self, column: &str, fields: &[&str]) -> Value {
        self.page.evaluate_with(
            "async ({ column, fields }) => {
              const lane = (await window.electronAPI.swimlanes.list()).find((one) => one.name === column);
              return (await window.electronAPI.automations.list())
                .filter((row) => row.swimlane_id === lane.id)
                .map((row) => ({ ...row.config, ...row }))
                .map((row) => fields.map((field) => (row[field] === undefined ? 'missing' : row[field])));
            }",
            json!({ "column": column, "fields": fields }),
        )
    }

    /// The names of the saved automations of a column, in their order.
    #[track_caller]
    fn names(&self, column: &str) -> Vec<String> {
        let rows: Vec<(String,)> = serde_json::from_value(self.stored(column, &["name"]))
            .expect("each automation has a name");
        rows.into_iter().map(|(name,)| name).collect()
    }

    /// These fields of the saved column Executing.
    #[track_caller]
    fn lane(&self, fields: &[&str]) -> Value {
        self.page.evaluate_with(
            "async (fields) => {
              const lane = (await window.electronAPI.swimlanes.list()).find((one) => one.name === 'Executing');
              return fields.map((field) => (lane[field] === undefined ? 'missing' : lane[field]));
            }",
            fields,
        )
    }

    fn header(&self, column: &str) -> Locator {
        self.page
            .locator(&format!("[data-swimlane-name=\"{column}\"]"))
            .get_by_test_id("swimlane-header")
    }

    fn manager(&self) -> Locator {
        self.page.get_by_test_id("board-manager-dialog")
    }

    fn part(&self, id: &str) -> Locator {
        self.manager().get_by_test_id(id)
    }

    fn tab(&self, column: &str) -> Locator {
        self.manager().locator(&format!(
            "[data-testid=\"board-manager-tab\"][data-tab-name=\"{column}\"]"
        ))
    }

    #[track_caller]
    fn open_column(&self, column: &str) {
        self.page
            .locator(&format!("[data-swimlane-name=\"{column}\"]"))
            .locator(&format!("text={column}"))
            .click();
        expect(&self.manager()).timeout(3_000).to_be_visible();
        expect(&self.tab(column)).to_have_attribute("aria-selected", "true");
    }

    fn agent_switch(&self) -> Locator {
        self.manager()
            .locator(r#"[role="switch"][aria-label="Start an agent here"]"#)
    }

    #[track_caller]
    fn open_overview(&self) {
        self.part("board-manager-tab-all").click();
        expect(&self.part("board-manager-overview-row").first()).to_be_visible();
    }

    fn overview_row(&self, column: &str) -> Locator {
        self.part("board-manager-overview-row").having_text(column)
    }

    #[track_caller]
    fn save(&self) {
        let save = self.part("board-manager-save");
        // The change that turns it on can come a moment after the click that made it.
        expect(&save).to_be_enabled();
        click_past_drag_swallow(&save, &self.manager(), "detached");
        self.manager().wait_detached(10_000);
    }

    /// Closes the Column Manager with nothing changed, so it asks no question.
    #[track_caller]
    fn cancel(&self) {
        self.press_cancel();
        self.manager().wait_detached(3_000);
    }

    #[track_caller]
    fn press_cancel(&self) {
        self.manager()
            .get_by_role(&Role::named("button", "Cancel"))
            .click();
    }

    /// Opens the Column Manager and closes it. That is when the board reads the automations again.
    #[track_caller]
    fn refresh(&self) {
        self.open_column("Merge");
        self.cancel();
    }

    fn rows(&self) -> Locator {
        self.part("column-automation-row")
    }

    fn row(&self, name: &str) -> Locator {
        self.manager().locator(&format!(
            "[data-testid=\"column-automation-row\"][data-name=\"{name}\"]"
        ))
    }

    /// A control or a text of a row.
    fn of_row(&self, name: &str, part: &str) -> Locator {
        self.row(name)
            .get_by_test_id(&format!("column-automation-{part}"))
    }

    fn group(&self, trigger: &str) -> Locator {
        self.manager().locator(&format!(
            "[data-testid=\"column-automation-group\"][data-trigger=\"{trigger}\"]"
        ))
    }

    fn add(&self, trigger: &str) -> Locator {
        self.group(trigger).get_by_test_id("column-automation-add")
    }

    fn picker(&self) -> Locator {
        self.page.get_by_test_id("column-automation-picker")
    }

    /// A type that the picker offers.
    fn offer(&self, kind: &str) -> Locator {
        self.picker().locator(&format!(
            "[data-testid=\"column-automation-picker-type\"][data-type=\"{kind}\"]"
        ))
    }

    /// An automation of another column that the picker offers to copy.
    fn copy_of(&self, name: &str) -> Locator {
        self.picker().locator(&format!(
            "[data-testid=\"column-automation-picker-copy\"][data-name=\"{name}\"]"
        ))
    }

    #[track_caller]
    fn close_picker(&self) {
        self.picker()
            .get_by_test_id("column-automation-picker-filter")
            .press("Escape");
        expect(&self.picker()).to_have_count(0);
    }

    #[track_caller]
    fn add_through_picker(&self, trigger: &str, kind: &str) {
        self.add(trigger).click();
        expect(&self.picker()).to_be_visible();
        self.offer(kind).click();
        expect(&self.editor()).to_be_visible();
    }

    /// The dialog for one automation, which lies over the Column Manager.
    fn editor(&self) -> Locator {
        self.page.get_by_test_id("edit-automation-dialog")
    }

    fn edit(&self, part: &str) -> Locator {
        self.editor()
            .get_by_test_id(&format!("edit-automation-{part}"))
    }

    /// A field that only this type of automation has.
    fn config(&self, field: &str) -> Locator {
        self.editor()
            .get_by_test_id(&format!("automation-config-{field}"))
    }

    #[track_caller]
    fn pick_type(&self, kind: &str) {
        self.edit("type").click();
        let option = self.page.locator(&format!(
            "[data-testid=\"edit-automation-type-option\"][data-type=\"{kind}\"]"
        ));
        expect(&option).to_be_visible();
        option.click();
        expect(&self.edit("type")).to_have_attribute("data-value", kind);
    }

    /// The section is closed when the dialog opens.
    #[track_caller]
    fn open_trigger_section(&self) {
        let section = self.edit("card-trigger");
        if section.get_attribute("data-open").as_deref() != Some("true") {
            self.edit("card-trigger-header").click();
        }
        expect(&section).to_have_attribute("data-open", "true");
        expect(&self.edit("card-trigger-body")).to_be_visible();
    }

    /// Opens the list of variables for a message.
    #[track_caller]
    fn open_variables(&self) -> Locator {
        self.config("message-variable-trigger").click();
        self.page
            .get_by_test_id("automation-config-message-variable-menu")
    }

    /// Takes a row by its number, which is no control, and moves it to this height without letting go. Gives back where it took it.
    #[track_caller]
    fn drag(&self, name: &str, y: f64) -> (f64, f64) {
        let from = self.row(name).bounding_box();
        let (x, middle) = (from.x + 20.0, from.middle().1);
        self.page.mouse_move(x, middle);
        self.page.mouse_down();
        // A drag begins after 4 pixels.
        self.page.mouse_move_in(x, middle + 8.0, 3);
        self.page.mouse_move_in(x, y, 20);
        (x, middle)
    }

    /// The row Send first message, which each column with an agent has.
    fn built_in(&self) -> Locator {
        self.part("column-first-message-row")
    }

    fn of_built_in(&self, part: &str) -> Locator {
        self.built_in()
            .get_by_test_id(&format!("column-first-message-{part}"))
    }

    fn unsaved(&self) -> Locator {
        self.built_in().locator(r#"[aria-description="Unsaved"]"#)
    }

    /// The dialog of that row.
    fn first(&self) -> Locator {
        self.page.get_by_test_id("first-message-dialog")
    }

    fn of_first(&self, part: &str) -> Locator {
        self.first()
            .get_by_test_id(&format!("first-message-{part}"))
    }

    #[track_caller]
    fn reword(&self, text: &str) {
        self.of_first("message").click();
        self.page.press("ControlOrMeta+a");
        self.page.type_text(text);
    }
}

fn adds_through_the_picker() {
    let board = Board::at("Executing");
    board.add_through_picker("enter", "run_script");
    let name = board.edit("name");
    expect(&name).to_be_focused();
    name.fill("Install deps");
    board.config("script").fill("npm ci");
    board.edit("done").click();
    expect(&board.editor()).to_be_hidden();

    board.add_through_picker("enter", "webhook");
    name.fill("Ping the channel");
    board.config("url").fill("https://hooks.example.com/abc");
    board.edit("done").click();

    // The group it is added in is all that says when it runs.
    board.add_through_picker("exit", "notify");
    name.fill("Tell me");
    board.edit("done").click();
    board.save();

    let fields = ["name", "trigger", "position", "enabled"];
    poll(|| board.stored("Executing", &fields)).to_be(json!([
        ["Install deps", "enter", 0, true],
        ["Ping the channel", "enter", 1, true],
        ["Tell me", "exit", 0, true],
    ]));
    assert_eq!(board.stored("Executing", &["script"])[0][0], "npm ci");
}

fn changes_the_trigger() {
    let board = Board::with(
        "Executing",
        &[script("First", "enter"), script("Second", "enter")],
    );
    board.of_row("First", "edit").click();
    board.open_trigger_section();
    board.edit("trigger-exit").click();
    board.edit("done").click();
    expect(&board.row("First")).to_have_attribute("data-trigger", "exit");
    expect(&board.row("Second")).to_have_attribute("data-index", "0");

    board.save();
    let rows = board.stored("Executing", &["name", "trigger"]);
    assert_eq!(rows[1], json!(["First", "exit"]));
    assert_eq!(rows[0], json!(["Second", "enter"]));

    board.open_column("Executing");
    board.open_overview();
    let overview = board.overview_row("Executing");
    expect(&overview.locator("[data-enter]")).to_have_attribute("data-enter", "1");
    expect(&overview.locator("[data-exit]")).to_have_attribute("data-exit", "1");
}

fn row_switch() {
    let board = Board::with("Executing", &[script("Off me", "enter")]);
    let row = board.row("Off me");
    expect(&row).to_have_attribute("data-enabled", "true");
    board.of_row("Off me", "enabled").click();
    expect(&row).to_have_attribute("data-enabled", "false");
    board.save();
    assert_eq!(board.stored("Executing", &["enabled"])[0][0], false);
}

fn row_click() {
    // Only a row that is not alone in its group can be dragged.
    let board = Board::with(
        "Executing",
        &[script("Row click", "enter"), script("Other", "enter")],
    );
    board.of_row("Row click", "row-label").click();
    expect(&board.editor()).to_be_visible();
    board.edit("cancel").click();
    expect(&board.editor()).to_have_count(0);

    board.of_row("Row click", "enabled").click();
    expect(&board.row("Row click")).to_have_attribute("data-enabled", "false");
    expect(&board.editor()).to_have_count(0);
    // The whole row is what drags, so no part of it is a grip that a click has to leave alone.
    expect(&board.row("Row click").locator("[data-drag-handle]")).to_have_count(0);
}

fn message_row() {
    let board = Board::with(
        "Code Review",
        &[message("Review", "/code-review", "deferred")],
    );
    expect(&board.row("Review")).to_be_visible();
    expect(&board.of_row("Review", "delivery-mark")).to_have_accessible_name(WAITS_FOR_THE_TURN);
    expect(&board.of_row("Review", "row-sentence")).to_have_text(r#"Sends "/code-review""#);
    // The conversation of the column has no message field of its own beside it.
    expect(&board.part("auto-command-input")).to_have_count(0);
    expect(&board.part("auto-command-mode")).to_have_count(0);

    board.of_row("Review", "edit").click();
    board.config("message").fill("/code-review main");
    board
        .editor()
        .get_by_test_id("auto-command-mode-immediate")
        .click();
    board.edit("done").click();
    board.save();
    let rows = board.stored("Code Review", &["message", "mode"]);
    assert_eq!(rows[0][0], "/code-review main");
    assert_eq!(rows[0][1], "immediate");
}

fn agent_off() {
    let review = json!({ "message": "/code-review" });
    let board = Board::with(
        "Code Review",
        &[
            automation("Review", "send_message", "enter", &review),
            script("Archive", "enter"),
        ],
    );
    board.agent_switch().click();
    let row = board.row("Review");
    expect(&row).to_have_attribute("data-can-run", "false");
    // It is kept as on, so that it comes back by itself with the agent.
    expect(&row).to_have_attribute("data-enabled", "true");
    let toggle = board.of_row("Review", "enabled");
    expect(&toggle).to_be_disabled();
    expect(&toggle).to_have_attribute("aria-checked", "false");
    expect(&toggle).to_have_accessible_description(pattern("Start an agent here", ""));
    expect(&board.row("Archive")).to_have_attribute("data-can-run", "true");

    board.add("enter").click();
    let offer = board.offer("send_message");
    expect(&offer).to_have_attribute("aria-disabled", "true");
    expect(&offer).to_contain_text("Start an agent here is off.");
    board.page.press("Escape");
    expect(&board.picker()).to_be_hidden();

    board.agent_switch().click();
    expect(&row).to_have_attribute("data-can-run", "true");
    expect(&toggle).to_have_attribute("aria-checked", "true");
}

fn offers_in_to_do() {
    let board = Board::at("To Do");
    expect(&board.part("column-automation-group")).to_have_count(3);
    expect(&board.group("turn_end")).to_contain_text("Nothing runs at a turn end in To Do.");
    expect(&board.add("turn_end")).to_have_count(0);

    board.add("enter").click();
    expect(&board.picker()).to_be_visible();
    let message = board.offer("send_message");
    expect(&message).to_have_attribute("aria-disabled", "true");
    expect(&message).to_contain_text("No agent runs in To Do.");
    let script = board.offer("run_script");
    expect(&script).to_have_attribute("aria-disabled", "true");
    expect(&script).to_contain_text("A task in To Do has no worktree to run in.");
    board.offer("notify").click();
    expect(&board.editor()).to_be_visible();
    board.edit("name").fill("Back to To Do");
    board.open_trigger_section();
    expect(&board.edit("trigger-enter")).to_have_attribute("aria-checked", "true");
    expect(&board.edit("trigger-turn_end")).to_be_disabled();
    board.edit("done").click();
    board.save();
    assert_eq!(
        board.stored("To Do", &["name", "trigger"]),
        json!([["Back to To Do", "enter"]])
    );
}

/// Done runs a script in the project's own folder once the worktree is gone.
fn offers_in_done() {
    let board = Board::at("Done");
    board.add("enter").click();
    expect(&board.picker()).to_be_visible();
    let script = board.offer("run_script");
    expect(&script)
        .not()
        .to_have_attribute("aria-disabled", "true");
    expect(&board.offer("send_message")).to_have_attribute("aria-disabled", "true");
    script.click();
    expect(&board.editor()).to_be_visible();
    board.edit("name").fill("Fast-forward");
    board.config("script").fill("git merge --ff-only");
    board.edit("done").click();
    board.save();
    assert_eq!(
        board.stored("Done", &["name", "trigger"]),
        json!([["Fast-forward", "enter"]])
    );
}

fn message_in_done() {
    let name = "Ask for a summary";
    let board = Board::with("Done", &[message(name, "Summarize", "immediate")]);
    expect(&board.row(name)).to_have_attribute("data-can-run", "false");
    expect(&board.of_row(name, "enabled")).to_have_attribute("aria-checked", "false");

    board.of_row(name, "edit").click();
    expect(&board.editor()).to_be_visible();
    board.open_trigger_section();
    expect(&board.edit("trigger-enter")).to_be_disabled();
    expect(&board.edit("trigger-enter")).to_have_accessible_description("No agent runs in Done.");
    // So the row can be moved to where it runs.
    expect(&board.edit("trigger-exit")).to_be_enabled();
    board
        .editor()
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    board.cancel();
}

fn trash() {
    let board = Board::with("Testing", &[script("Doomed", "enter")]);
    board.of_row("Doomed", "delete").click();
    expect(&board.row("Doomed")).to_have_count(0);
    board.press_cancel();
    board.page.locator("button").having_text("Discard").click();
    board.manager().wait_detached(3_000);
    assert_eq!(board.names("Testing"), ["Doomed"]);

    board.open_column("Testing");
    board.of_row("Doomed", "delete").click();
    board.save();
    assert_eq!(board.names("Testing"), Vec::<String>::new());
}

fn header_tip() {
    let board = Board::open();
    board.seed("Merge", &[script("One", "enter"), script("Two", "exit")]);
    board.refresh();
    let header = board.header("Merge");
    expect(&header).to_have_accessible_description(pattern(
        "2 automations run here: 1 on enter, 1 on exit",
        "",
    ));

    // It says what happens to a task that comes, and not what the column has.
    board.open_column("Merge");
    board.of_row("One", "enabled").click();
    board.of_row("Two", "enabled").click();
    board.save();
    expect(&header)
        .not()
        .to_have_accessible_description(runs_here());
}

fn header_tip_after_an_agent() {
    let board = Board::open();
    board.refresh();
    let header = board.header("Merge");
    expect(&header)
        .not()
        .to_have_accessible_description(runs_here());

    board.seed("Merge", &[script("From an agent", "enter")]);
    board.page.evaluate(
        "async () => {
          const lane = (await window.electronAPI.swimlanes.list()).find((one) => one.name === 'Merge');
          const project = window.__zustandStores.project.getState().currentProject;
          window.__mockFireSwimlaneUpdatedByAgent(lane.id, 'Merge', project.id);
        }",
    );
    expect(&header)
        .to_have_accessible_description(pattern("1 automation runs here: 1 on enter", ""));
}

fn copy_is_independent() {
    let board = Board::open();
    board.seed("Code Review", &[script("Shared step", "enter")]);
    board.open_column("Executing");
    board.add("enter").click();
    board.copy_of("Shared step").click();
    // A copy has a name and all it needs, so no dialog opens for it.
    expect(&board.editor()).to_have_count(0);
    expect(&board.row("Shared step")).to_have_attribute("data-trigger", "enter");

    board.of_row("Shared step", "edit").click();
    board.edit("name").fill("My own step");
    board.edit("done").click();
    board.save();
    assert_eq!(board.names("Executing"), ["My own step"]);
    assert_eq!(board.names("Code Review"), ["Shared step"]);
    assert_eq!(
        board.stored("Code Review", &["script"])[0][0],
        "echo Shared step"
    );
}

fn copies_twice() {
    let board = Board::at("Executing");
    let picker = board.picker();
    board.add("enter").click();
    expect(
        &picker
            .get_by_test_id("column-automation-picker-type")
            .first(),
    )
    .to_be_visible();
    expect(&picker.get_by_text("New automation")).to_be_visible();
    expect(&picker.get_by_text("Copy existing")).to_have_count(0);
    board.close_picker();
    board.cancel();

    board.seed("Code Review", &[script("Shared step", "enter")]);
    board.open_column("Executing");
    for count in [1, 2] {
        board.add("enter").click();
        board.copy_of("Shared step").click();
        expect(&board.rows()).to_have_count(count);
    }
    expect(&board.row("Shared step")).to_have_count(1);
    board.save();
    let names = board.names("Executing");
    assert_eq!(names[0], "Shared step");
    assert_eq!(names[1], "Shared step (2)");
}

fn no_turn_end() {
    let board = Board::at("Executing");
    expect(&board.add("turn_end")).to_be_visible();
    board.cancel();
    board.page.evaluate(
        "async () => {
          window.__mockAgentListOverrides = { claude: { reportsTurnEnd: false } };
          await window.__zustandStores.config.getState().loadAgentList();
        }",
    );
    board.open_column("Executing");
    expect(&board.add("enter")).to_be_visible();
    let blocked = board
        .group("turn_end")
        .get_by_test_id("column-automation-group-blocked");
    expect(&blocked).to_be_visible();
    expect(&board.add("turn_end")).to_have_count(0);
}

fn marks_of_a_copy() {
    let board = Board::open();
    board.seed(
        "Code Review",
        &[
            message("Waits", "/code-review", "deferred"),
            message("Right away", "/code-review", "immediate"),
        ],
    );
    board.open_column("Executing");
    board.add("enter").click();
    let mark = "column-automation-delivery-mark";
    let waits = board
        .copy_of("Waits")
        .get_by_test_id("column-automation-picker-copy-title")
        .get_by_test_id(mark);
    expect(&waits).to_have_accessible_name(WAITS_FOR_THE_TURN);
    expect(&waits).to_have_attribute("aria-label", WAITS_FOR_THE_TURN);
    expect(&board.copy_of("Right away").get_by_test_id(mark)).to_have_count(0);
    board.close_picker();
}

fn unnamed() {
    // The dialog takes no empty name, so the row comes without it.
    let board = Board::with(
        "Executing",
        &[script("", "enter"), script("Named", "enter")],
    );
    let toggle = board.of_row("Named", "enabled");
    toggle.click();
    expect(&toggle).to_have_attribute("aria-checked", "false");
    board.part("board-manager-save").click();

    let toast = board
        .page
        .get_by_test_id("toast")
        .having_text("Automation needs a name");
    expect(&toast).to_contain_text("Name it before saving.");
    expect(&board.edit("name")).to_have_value("");
    settle_frames(&board.page, 2);
    expect(&board.manager()).to_be_visible();
    assert_eq!(
        board.stored("Executing", &["name", "enabled"]),
        json!([["", true], ["Named", true]])
    );
}

fn duplicate_name() {
    let board = Board::with("Executing", &[script("Taken", "enter")]);
    board.add_through_picker("enter", "run_script");
    let name = board.edit("name");
    let error = board.edit("name-error");
    let done = board.edit("done");
    name.fill("Taken");
    expect(&error).to_have_text("Already used on this column.");
    expect(&done).to_be_disabled();
    name.fill("  taken  ");
    expect(&done).to_be_disabled();
    name.fill("");
    expect(&done).to_be_disabled();
    name.fill("Not taken");
    expect(&error).to_have_count(0);
    expect(&done).to_be_enabled();
    board.config("script").fill("echo ok");
    done.click();

    board.tab("Testing").click();
    expect(&board.part("board-manager-section-automations")).to_be_visible();
    board.add_through_picker("enter", "run_script");
    name.fill("Taken");
    expect(&error).to_have_count(0);
    board.config("script").fill("echo elsewhere");
    done.click();
    board.save();
    assert_eq!(board.names("Executing"), ["Taken", "Not taken"]);
    assert_eq!(board.names("Testing"), ["Taken"]);
}

fn cancelled_edit() {
    let board = Board::with("Executing", &[script("Keep me", "enter")]);
    board.of_row("Keep me", "edit").click();
    board.config("script").fill("echo replaced");
    board.edit("cancel").click();
    expect(&board.editor()).to_be_hidden();
    expect(&board.part("board-manager-save")).to_be_disabled();

    // A new row is there before it has a name, so Cancel has to take it away again.
    board.add_through_picker("enter", "webhook");
    board.edit("cancel").click();
    expect(&board.rows()).to_have_count(1);
    expect(&board.part("board-manager-save")).to_be_disabled();
}

/// Both dialogs listen for keys. The one below once closed too, and asked nothing.
fn escape_in_the_editor() {
    let board = Board::with("Executing", &[script("Existing row", "enter")]);
    board.of_row("Existing row", "edit").click();
    expect(&board.editor()).to_be_visible();
    board.page.press("Escape");
    expect(&board.editor()).to_be_hidden();
    expect(&board.manager()).to_be_visible();
    let question = board
        .page
        .locator("h3")
        .having_text("Discard unsaved changes?");
    expect(&question).to_have_count(0);

    // The key that goes to the next column does nothing below the editor either.
    board.of_row("Existing row", "edit").click();
    expect(&board.editor()).to_be_visible();
    expect(&board.tab("Executing")).to_have_attribute("aria-selected", "true");
    board.page.press("ControlOrMeta+PageDown");
    expect(&board.tab("Executing")).to_have_attribute("aria-selected", "true");
    board.edit("cancel").click();
}

fn switches_type() {
    let board = Board::at("Executing");
    board.add_through_picker("enter", "run_script");
    board.edit("name").fill("Shape shifter");
    board.config("script").fill("npm run build");
    board.pick_type("webhook");
    expect(&board.config("script")).to_have_count(0);
    board.config("url").fill("https://example.com/hook");
    board.pick_type("run_script");
    expect(&board.config("script")).to_have_value("npm run build");
    board.edit("done").click();
    board.save();

    let rows = board.stored("Executing", &["type", "script", "url"]);
    assert_eq!(rows[0][0], "run_script");
    assert_eq!(rows[0][1], "npm run build");
    assert_eq!(rows[0][2], "missing", "the other type's field was saved");
}

fn trigger_by_keys() {
    let board = Board::at("Executing");
    board.add_through_picker("enter", "notify");
    board.open_trigger_section();
    expect(&board.edit("trigger")).to_have_attribute("role", "radiogroup");
    let enter = board.edit("trigger-enter");
    let turn_end = board.edit("trigger-turn_end");
    expect(&enter).to_have_attribute("aria-checked", "true");

    enter.focus();
    board.page.press("ArrowRight");
    expect(&turn_end).to_have_attribute("aria-checked", "true");
    board.page.press("ArrowRight");
    expect(&board.edit("trigger-exit")).to_have_attribute("aria-checked", "true");
    board.page.press("ArrowLeft");
    expect(&turn_end).to_have_attribute("aria-checked", "true");
}

fn all_columns() {
    let board = Board::open();
    board.seed(
        "Executing",
        &[
            script("A", "enter"),
            script("B", "enter"),
            off(script("C", "enter")),
        ],
    );
    let reopen = json!({ "url": "https://tracker.example.com/reopen" });
    board.seed(
        "To Do",
        &[
            automation("Reopen", "webhook", "enter", &reopen),
            script("Script", "enter"),
        ],
    );
    board.open_column("Executing");
    board.open_overview();

    let executing = board.overview_row("Executing");
    let heads = board.manager().locator("thead tr").first().locator("th");
    assert!(heads.count() > 0, "the table has no head");
    assert_eq!(executing.locator("td").count(), 12);

    // A column nobody touched shows the value it has.
    let untouched = board
        .overview_row("Testing")
        .locator(r#"[data-state="unchanged"]"#)
        .having_text("Default");
    expect(&untouched.first()).to_be_visible();
    expect(&executing.locator("[data-enter]")).to_have_attribute("data-enter", "2");

    // To Do counts what will run there: the webhook, and not the script, which has no worktree.
    let to_do = board.overview_row("To Do");
    let turn_end = to_do.locator(r#"[data-turn-end] [data-state="not-applicable"]"#);
    expect(&turn_end).to_be_visible();
    expect(&turn_end).to_have_accessible_description(pattern(".+", ""));
    expect(&to_do.locator("[data-enter]")).to_have_attribute("data-enter", "1");
    expect(&to_do.locator(r#"[data-exit] [data-state="unchanged"]"#)).to_have_text("0");

    let start = executing.locator(r#"[role="switch"]"#).first();
    expect(&start).to_be_disabled();
    expect(&start).to_have_attribute("aria-checked", "true");

    executing.click();
    expect(&board.tab("Executing")).to_have_attribute("aria-selected", "true");
}

fn one_count_everywhere() {
    let board = Board::open();
    board.seed(
        "Merge",
        &[script("Runs", "enter"), off(script("Off", "enter"))],
    );
    // This column has a row, and nothing runs there.
    board.seed("Testing", &[off(script("Dormant", "enter"))]);
    board.refresh();
    expect(&board.header("Merge"))
        .to_have_accessible_description(pattern("1 automation runs here: 1 on enter", ""));
    expect(&board.header("Testing"))
        .not()
        .to_have_accessible_description(runs_here());

    board.open_column("Merge");
    let glyph = |column: &str| {
        board
            .tab(column)
            .get_by_test_id("board-manager-tab-automation")
    };
    let merge = glyph("Merge");
    expect(&merge).to_be_visible();
    expect(&merge).to_have_text("");
    expect(&merge).to_have_accessible_description("1 automation runs here");
    expect(&merge.locator("svg.lucide-columns-3-cog")).to_have_count(1);
    expect(&glyph("Testing")).to_have_count(0);

    board.open_overview();
    let count = board.overview_row("Merge").locator("[data-enter]");
    expect(&count).to_have_attribute("data-enter", "1");
}

fn whole_row_drags() {
    // One row alone would have nothing to be dragged past.
    let board = Board::with(
        "Executing",
        &[script("First", "enter"), script("Second", "enter")],
    );
    let row = board.row("First");
    expect(&row.locator("[data-drag-handle]")).to_have_count(0);
    expect(&row).to_have_attribute("aria-roledescription", "sortable");
    expect(&row).to_have_attribute("data-no-dismiss", "true");
    // It holds real controls, so it is no button itself.
    expect(&row).not().to_have_attribute("role", "button");
    let cursor = row.evaluate("(node) => getComputedStyle(node).cursor");
    assert_eq!(cursor, "grab");

    let hits = row.evaluate(
        r#"(node) => {
          const box = node.getBoundingClientRect();
          const isInside = (x, y) => node.contains(document.elementFromPoint(x, y));
          return {
            leftEdge: isInside(box.left + 8, box.top + box.height / 2),
            topEdge: isInside(box.left + box.width / 2, box.top + 3),
            badge: node.querySelector('[data-testid="column-automation-row-position"]') !== null,
          };
        }"#,
    );
    assert_eq!(
        hits,
        json!({ "leftEdge": true, "topEdge": true, "badge": true })
    );
    // The built-in first message is number 1.
    expect(&board.of_row("First", "row-position")).to_have_text("2");
    expect(&board.of_row("Second", "row-position")).to_have_text("3");
}

fn lone_row() {
    let board = Board::with(
        "Executing",
        &[
            script("First", "enter"),
            script("Second", "enter"),
            script("Only", "exit"),
        ],
    );
    let sortable = r#"[aria-roledescription="sortable"]"#;
    let rows = format!("[data-testid=\"column-automation-row\"]{sortable}");
    expect(&board.group("enter").locator(&rows)).to_have_count(2);
    let exit = board.group("exit");
    let only = exit.get_by_test_id("column-automation-row");
    expect(&only).to_have_count(1);
    expect(&exit.locator(sortable)).to_have_count(0);
    expect(&only)
        .not()
        .to_have_attribute("data-no-dismiss", pattern(".*", ""));

    // The names of all rows are read straight down. Both in one look, and each from its own row, because the dialog still grows.
    let lefts = board.manager().evaluate(
        r#"(node) => ['Only', 'First'].map((name) => {
          const row = node.querySelector(`[data-testid="column-automation-row"][data-name="${name}"]`);
          const label = row?.querySelector('[data-testid="column-automation-row-label"]');
          return label ? label.getBoundingClientRect().left - row.getBoundingClientRect().left : null;
        })"#,
    );
    let (only, first) = (lefts[0].as_f64(), lefts[1].as_f64());
    assert!(only.is_some(), "the lone row has no name");
    assert!(first.is_some(), "the first row has no name");
    assert!(
        only.zip(first)
            .is_some_and(|(only, first)| (only - first).abs() < 0.5),
        "the names begin at {lefts}"
    );
}

/// All that runs on exit has 60 seconds together, whatever a script may take elsewhere.
fn exit_budget() {
    let greeting = json!({ "title": "hi", "body": "there" });
    let ping = automation("Ping", "notify", "enter", &greeting);
    let board = Board::with("Executing", &[script("Script", "enter"), ping]);
    let budget = board.edit("exit-budget");
    board.of_row("Script", "row-label").click();
    board.open_trigger_section();
    expect(&budget).to_have_count(0);
    board.edit("trigger-exit").click();
    expect(&budget).to_be_visible();
    expect(&budget).to_contain_text("60 seconds");
    board.edit("cancel").click();

    // A notice never takes that long.
    board.of_row("Ping", "row-label").click();
    board.open_trigger_section();
    board.edit("trigger-exit").click();
    expect(&budget).to_have_count(0);
    board.edit("cancel").click();
}

/// Rows to drag, in a dialog that has stopped growing, because the mouse and the places wait for nothing.
#[track_caller]
fn rows_to_drag(rows: &[Value]) -> Board {
    set_timeout(45_000);
    let board = Board::with("Executing", rows);
    let_any_close_finish(&board.page);
    board
}

fn drag_stops_at_the_group() {
    let board = rows_to_drag(&[
        script("First", "enter"),
        script("Second", "enter"),
        script("Exit one", "exit"),
        script("Exit two", "exit"),
    ]);
    let end_of_group = board.group("enter").locator("ul").bounding_box().bottom();
    let bottom = || board.row("First").bounding_box().bottom();
    let start = bottom();
    // Far into the other group.
    let (x, y) = board.drag("First", board.row("Exit one").bounding_box().y + 400.0);
    poll(bottom).until(|bottom| *bottom > start);
    settle_frames(&board.page, 2);
    let end = bottom();

    // Back where it was, the drop changes nothing. The page takes no notice of the first click after a drop.
    board.page.mouse_move_in(x, y, 10);
    board.page.mouse_up();
    board.page.mouse_move(10.0, 10.0);
    board.manager().locator("h3").first().click();
    assert!(
        end <= end_of_group + 1.0,
        "the row is at {end}, and its group ends at {end_of_group}"
    );
}

/// A row that moves out of the pane makes it longer. The pane then scrolls after the mouse, into the space it has just made.
fn drag_scrolls_nothing() {
    let board = rows_to_drag(&[script("First", "enter"), script("Second", "enter")]);
    let pane = board.part("column-automations-scroller");
    let scrolled = || {
        pane.evaluate(
            "(node) => ({ scrollTop: node.scrollTop, overflow: node.scrollHeight - node.clientHeight })",
        )
    };
    let nothing = json!({ "scrollTop": 0, "overflow": 0 });
    assert_eq!(scrolled(), nothing);
    board.drag("First", pane.bounding_box().bottom() + 300.0);
    // The pane scrolls for as long as the mouse stays there, so this is the time it would have.
    pause(600);
    assert_eq!(scrolled(), nothing);
}

fn drag_reorders() {
    let board = rows_to_drag(&[script("First", "enter"), script("Second", "enter")]);
    let swapped = board
        .group("enter")
        .locator(r#"[data-name="Second"] ~ [data-name="First"]"#);
    // On a busy computer the drag library can miss where the mouse ended.
    let has_swapped = (0..3).any(|_| {
        let target = board.row("Second").bounding_box();
        board.drag("First", target.y + target.height * 0.9);
        settle_frames(&board.page, 2);
        board.page.mouse_up();
        board.page.mouse_move(10.0, 10.0);
        swapped.comes_to_be("attached", 3_000)
    });
    assert!(has_swapped, "the drag never reordered the group");
    board.save();
    assert_eq!(board.names("Executing"), ["Second", "First"]);
}

fn variable_picker() {
    let board = Board::at("Code Review");
    board.add_through_picker("enter", "send_message");
    let message = board.config("message");
    message.fill("/review ");
    let menu = board.open_variables();
    expect(&menu).to_be_visible();
    // A menu inside a dialog would be cut off at its edge, and still count as visible.
    let inside = menu.evaluate(
        r#"(node) => ['edit-automation-dialog', 'board-manager-dialog']
          .map((id) => node.closest(`[data-testid="${id}"]`) !== null)"#,
    );
    assert_eq!(inside[0], false, "it lies in the editor");
    assert_eq!(inside[1], false, "it lies in the Column Manager");

    menu.get_by_text_exactly("{{title}}").click();
    expect(&menu).to_be_hidden();
    // The space at the end comes with it, so that the user can write on.
    expect(&message).to_have_value("/review {{title}} ");
}

fn automation_variables() {
    let board = Board::at("Code Review");
    board.add_through_picker("enter", "send_message");
    let menu = board.open_variables();
    expect(&menu.get_by_text_exactly("{{fromColumn}}")).to_be_visible();
    expect(&menu.get_by_text_exactly("{{toColumn}}")).to_be_visible();
    expect(&menu.get_by_text_exactly("{{trigger}}")).to_be_visible();
    expect(&menu).to_contain_text("Empty until a PR is linked");
    board.page.press("Escape");
    expect(&menu).to_be_hidden();
}

fn sits_first() {
    let name = "Apply the change";
    let own = message(name, "/opsx-apply {{title}}", "immediate");
    let board = Board::with("Executing", &[own]);
    let row = board.built_in();
    let in_group = board
        .group("enter")
        .get_by_test_id("column-first-message-row");
    expect(&in_group).to_be_visible();
    expect(&row).to_contain_text("Send first message");
    expect(&row).to_contain_text("Built-in");
    expect(&row).to_contain_text(USUAL_MESSAGE);
    expect(&board.of_row(name, "row-position")).to_have_text("2");
    expect(&row.locator(r#"button[aria-label^="Delete"]"#)).to_have_count(0);
    expect(&board.of_built_in("reset")).to_have_count(0);
    let (first, second) = (row.bounding_box(), board.row(name).bounding_box());
    assert!(first.y < second.y, "{first:?} is not above {second:?}");
    expect(&row)
        .not()
        .to_have_attribute("aria-roledescription", pattern(".*", ""));
}

fn no_first_message_in_to_do() {
    expect(&Board::at("To Do").built_in()).to_have_count(0);
}

fn no_first_message_in_done() {
    expect(&Board::at("Done").built_in()).to_have_count(0);
}

fn follows_the_agent_switch() {
    let board = Board::at("Executing");
    expect(&board.built_in()).to_be_visible();
    board.agent_switch().click();
    expect(&board.built_in()).to_have_count(0);
    board.agent_switch().click();
    expect(&board.built_in()).to_be_visible();
}

fn unsaved_dot() {
    let board = Board::at("Executing");
    expect(&board.built_in()).to_be_visible();
    expect(&board.unsaved()).to_have_count(0);
    board.of_built_in("enabled").click();
    expect(&board.built_in()).to_have_attribute("data-enabled", "false");
    expect(&board.unsaved()).to_have_count(1);
    board.of_built_in("enabled").click();
    expect(&board.built_in()).to_have_attribute("data-enabled", "true");
    expect(&board.unsaved()).to_have_count(0);
}

fn cancelled_message() {
    let board = Board::at("Executing");
    board.of_built_in("edit").click();
    expect(&board.first()).to_be_visible();
    board.reword("/never-kept ");
    board.of_first("cancel").click();
    expect(&board.first()).to_have_count(0);
    expect(&board.of_built_in("sentence")).to_have_text(USUAL_MESSAGE);
    expect(&board.built_in()).to_have_attribute("data-reworded", "false");
    expect(&board.unsaved()).to_have_count(0);
}

fn read_only_in_a_profile() {
    let board = Board::at("Executing");
    board.part("board-manager-profile-new").click();
    let name = board.page.get_by_test_id("profile-name-input");
    expect(&name).to_be_visible();
    name.fill("Read only check");
    board.page.get_by_test_id("profile-name-confirm").click();
    expect(&name).to_be_hidden();

    expect(&board.built_in()).to_be_visible();
    expect(&board.of_built_in("enabled")).to_be_disabled();
    expect(&board.of_built_in("edit")).to_have_count(0);
    expect(&board.of_built_in("reset")).to_have_count(0);
    board.of_built_in("sentence").click();
    expect(&board.first()).to_have_count(0);
}

fn reset_and_save() {
    let board = Board::at("Executing");
    board.of_built_in("edit").click();
    board.reword("/opsx-apply ");
    board.of_first("done").click();
    board.save();
    poll(|| board.lane(MESSAGE)).to_be(json!([true, "/opsx-apply "]));

    board.open_column("Executing");
    board.of_built_in("reset").click();
    board.save();
    // The usual text saved as the column's own would stay when a later version has another one.
    poll(|| board.lane(MESSAGE)).to_be(json!([true, null]));
}

fn rewords() {
    let board = Board::at("Executing");
    board.of_built_in("edit").click();
    let dialog = board.first();
    expect(&dialog).to_be_visible();
    expect(&board.of_first("name")).to_have_value("Send first message");
    expect(&board.of_first("name")).to_have_attribute("readonly", "");
    expect(&dialog).to_contain_text("On task enter, a task's first agent only");
    expect(&dialog.get_by_test_id("edit-automation-type")).to_have_count(0);
    let condition = board.of_first("card-condition");
    expect(&condition).to_be_visible();
    expect(&condition)
        .not()
        .to_have_attribute("data-open", "true");
    expect(&board.of_first("card-condition-switch")).to_have_attribute("aria-checked", "false");
    expect(&dialog.get_by_test_id("edit-automation-card-frequency")).to_have_count(0);
    expect(&board.of_first("reset")).to_have_count(0);

    board.reword("/opsx-apply ");
    expect(&board.of_first("reset")).to_be_visible();
    board.of_first("done").click();
    expect(&dialog).to_have_count(0);
    let sentence = board.of_built_in("sentence");
    let reset = board.of_built_in("reset");
    expect(&sentence).to_contain_text("/opsx-apply");
    expect(&reset).to_be_visible();
    reset.click();
    expect(&sentence).to_have_text(USUAL_MESSAGE);
    expect(&reset).to_have_count(0);

    board.of_built_in("edit").click();
    board.reword("/opsx-apply ");
    board.of_first("done").click();
    board.of_built_in("enabled").click();
    expect(&board.built_in()).to_have_attribute("data-enabled", "false");
    board.save();
    poll(|| board.lane(MESSAGE)).to_be(json!([false, "/opsx-apply "]));
}

/// With this a bug can open on another message of the column.
fn labels_condition() {
    let board = Board::at("Executing");
    board.of_built_in("edit").click();
    expect(&board.first()).to_be_visible();
    let condition = board.of_first("card-condition");
    board.of_first("card-condition-header").click();
    expect(&condition).to_have_attribute("data-open", "true");
    expect(&condition.get_by_test_id("first-message-condition-hint"))
        .to_have_text("Other tasks open on the column's next message that matches them.");
    condition
        .get_by_test_id("edit-automation-add-condition")
        .click();
    let menu = board
        .page
        .get_by_test_id("edit-automation-add-condition-menu");
    expect(&menu).to_be_visible();
    // Before the first message there is no turn to read.
    expect(&menu.get_by_test_id("edit-automation-add-condition-reply")).to_have_count(0);
    menu.get_by_test_id("edit-automation-add-condition-labels")
        .click();
    condition
        .get_by_test_id("edit-automation-condition-line-labels-mode-without")
        .click();
    let field = condition.get_by_test_id("edit-automation-condition-labels-without");
    field.fill("bug");
    field.press("Enter");
    let label = condition.get_by_text_exactly("bug");
    expect(&label).to_be_visible();
    // The list of labels would lie over Done. A click elsewhere closes it, whenever it opens.
    board.of_first("name").click();
    expect(&board.page.get_by_test_id("label-suggestions")).to_have_count(0);
    expect(&board.first()).to_be_visible();
    board.of_first("done").click();
    expect(&board.first()).to_have_count(0);

    let sentence = r#"Condition: for label without "bug"."#;
    let mark = board
        .built_in()
        .get_by_test_id("column-automation-condition-mark");
    expect(&mark).to_have_attribute("aria-label", sentence);
    let is_between = board.built_in().evaluate(
        r#"(row) => {
          const name = [...row.querySelectorAll('span')].find((span) => span.textContent === 'Send first message');
          const mark = row.querySelector('[data-testid="column-automation-condition-mark"]');
          const pill = row.querySelector('[data-testid="column-first-message-builtin"]');
          if (!name || !mark || !pill) return null;
          const follows = (one, other) => (one.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
          return follows(name, mark) && follows(mark, pill);
        }"#,
    );
    assert_eq!(is_between, true, "the order is not name, mark, pill");
    expect(&board.unsaved()).to_have_count(1);

    // Opened again, the dialog still has it, so a second Done keeps it.
    board.of_built_in("edit").click();
    expect(&condition.get_by_test_id("first-message-card-condition-switch"))
        .to_have_attribute("aria-checked", "true");
    board.of_first("card-condition-header").click();
    let line = condition.get_by_test_id("edit-automation-condition-line-labels-without");
    expect(&line).to_be_visible();
    expect(&label).to_be_visible();
    board.of_first("done").click();
    expect(&board.first()).to_have_count(0);
    expect(&mark).to_have_attribute("aria-label", sentence);

    board.save();
    let filter = json!({
        "priorities": { "with": [], "without": [] },
        "labels": { "with": [], "without": ["bug"] },
    });
    poll(|| board.lane(CONDITION)).to_be(json!([filter, null]));
}

fn evaluation_condition() {
    let board = Board::open();
    // An agent has to be there that can answer.
    board.page.evaluate(
        "async () => {
          const automation = { agent: 'claude', model: 'sonnet' };
          await window.__zustandStores.config.getState().updateConfig({ automation });
        }",
    );
    board.open_column("Executing");
    expect(&board.built_in()).to_be_visible();
    expect(&board.unsaved()).to_have_count(0);
    board.of_built_in("edit").click();
    expect(&board.first()).to_be_visible();
    let condition = board.of_first("card-condition");
    board.of_first("card-condition-header").click();
    condition
        .get_by_test_id("edit-automation-add-condition")
        .click();
    board
        .page
        .get_by_test_id("edit-automation-add-condition-menu")
        .get_by_test_id("edit-automation-add-condition-evaluation")
        .click();
    condition
        .get_by_test_id("edit-automation-condition")
        .fill("The task is a bug report");
    board.of_first("done").click();
    expect(&board.first()).to_have_count(0);
    expect(&board.unsaved()).to_have_count(1);
    board.save();
    poll(|| board.lane(CONDITION)).to_be(json!([null, "The task is a bug report"]));

    // Switched off, the sentence has to go. Kept, it would still hold the first message back.
    board.open_column("Executing");
    board.of_built_in("edit").click();
    let switch = condition.get_by_test_id("first-message-card-condition-switch");
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "false");
    board.of_first("done").click();
    expect(&board.first()).to_have_count(0);
    let mark = board
        .built_in()
        .get_by_test_id("column-automation-condition-mark");
    expect(&mark).to_have_count(0);
    board.save();
    poll(|| board.lane(CONDITION)).to_be(json!([null, null]));
}
