//! The Column Manager with the automations of a column, and the window that edits one of them.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id, settle_frames};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::Page;

// When an automation runs.
pub const ENTER: &str = "enter";
pub const TURN_END: &str = "turn_end";
pub const EXIT: &str = "exit";

/// A board with the usual columns and no automation. The agent that judges conditions is not set up.
pub struct Board {
    pub page: Page,
}

impl Board {
    #[track_caller]
    pub fn open() -> Self {
        let page = launch_page();
        create_project(&page, &format!("edit-automation-{}", run_id()));
        Self { page }
    }

    /// The same, with the Column Manager open on a column.
    #[track_caller]
    pub fn open_on(column: &str) -> Self {
        let board = Self::open();
        board.open_column(column);
        board
    }

    /// The Column Manager.
    pub fn manager(&self) -> Locator {
        self.page.get_by_test_id("board-manager-dialog")
    }

    /// The window for one automation.
    pub fn editor(&self) -> Locator {
        self.page.get_by_test_id("edit-automation-dialog")
    }

    /// A part of that window, by its id without `edit-automation-`.
    pub fn part(&self, id: &str) -> Locator {
        self.editor()
            .get_by_test_id(&format!("edit-automation-{id}"))
    }

    /// One of its sections: `trigger`, `condition`, `action` or `frequency`.
    pub fn section(&self, name: &str) -> Locator {
        self.part(&format!("card-{name}"))
    }

    /// Something in the Condition section, by its id without `edit-automation-`.
    pub fn in_condition(&self, id: &str) -> Locator {
        self.section("condition")
            .get_by_test_id(&format!("edit-automation-{id}"))
    }

    /// A line of the condition, such as `reply`. Its parts have its name before theirs: `reply-remove`.
    pub fn line(&self, name: &str) -> Locator {
        self.in_condition(&format!("condition-line-{name}"))
    }

    /// The switch in the head of a section.
    pub fn switch_of(&self, section: &str) -> Locator {
        self.section(section)
            .get_by_test_id(&format!("edit-automation-card-{section}-switch"))
    }

    /// The menu of Add condition, which lies over the window and not in it.
    pub fn condition_menu(&self) -> Locator {
        self.page
            .get_by_test_id("edit-automation-add-condition-menu")
    }

    /// One of its entries: `priority`, `labels`, `reply`, `prompt` or `evaluation`.
    pub fn menu_item(&self, kind: &str) -> Locator {
        self.condition_menu()
            .get_by_test_id(&format!("edit-automation-add-condition-{kind}"))
    }

    /// A click on the head of a column opens the Column Manager there.
    #[track_caller]
    pub fn open_column(&self, name: &str) {
        self.page
            .locator(&format!("[data-swimlane-name=\"{name}\"]"))
            .locator(&format!("text={name}"))
            .click();
        expect(&self.manager()).timeout(3_000).to_be_visible();
        expect(&self.tab(name)).to_have_attribute("aria-selected", "true");
    }

    /// The tab of a column in the Column Manager.
    pub fn tab(&self, column: &str) -> Locator {
        self.manager().locator(&format!(
            "[data-testid=\"board-manager-tab\"][data-tab-name=\"{column}\"]"
        ))
    }

    /// Saves all, which closes the Column Manager.
    #[track_caller]
    pub fn save(&self) {
        let save = self.manager().get_by_test_id("board-manager-save");
        expect(&save).to_be_enabled();
        save.click();
        self.manager().wait_detached(5_000);
    }

    /// Adds an automation of this kind to a group of the column, which opens its window.
    #[track_caller]
    pub fn add(&self, trigger: &str, kind: &str) {
        self.manager()
            .locator(&format!(
                "[data-testid=\"column-automation-add\"][data-trigger=\"{trigger}\"]"
            ))
            .click();
        let picker = self.page.get_by_test_id("column-automation-picker");
        expect(&picker).to_be_visible();
        picker
            .locator(&format!(
                "[data-testid=\"column-automation-picker-type\"][data-type=\"{kind}\"]"
            ))
            .click();
        expect(&self.editor()).to_be_visible();
    }

    #[track_caller]
    pub fn name_it(&self, name: &str) {
        self.part("name").fill(name);
    }

    /// Takes over what the window has, and goes back to the Column Manager.
    #[track_caller]
    pub fn done(&self) {
        self.part("done").click();
        expect(&self.editor()).to_be_hidden();
    }

    /// An automation in the Column Manager.
    pub fn row(&self, name: &str) -> Locator {
        self.manager().locator(&format!(
            "[data-testid=\"column-automation-row\"][data-name=\"{name}\"]"
        ))
    }

    /// Opens the window of an automation that is there.
    #[track_caller]
    pub fn edit(&self, name: &str) {
        self.row(name)
            .get_by_test_id("column-automation-edit")
            .click();
        expect(&self.editor()).to_be_visible();
    }

    /// The first line of a row: its name, and then its marks.
    pub fn title_line(&self, name: &str) -> Locator {
        self.row(name).get_by_test_id("column-automation-row-title")
    }

    /// A mark beside the name: `condition`, `frequency`, `delivery` or `message`. One that is somewhere else is not found.
    pub fn mark(&self, name: &str, kind: &str) -> Locator {
        self.title_line(name)
            .get_by_test_id(&format!("column-automation-{kind}-mark"))
    }

    /// Chooses the agent that judges conditions. It is set up only when it has a model too.
    #[track_caller]
    pub fn set_agent(&self, model: Option<&str>) {
        self.page.evaluate_with(
            "async (automation) => {
              await window.__zustandStores.config.getState().updateConfig({ automation });
            }",
            json!({ "agent": "claude", "model": model }),
        );
    }

    /// An automation as the core has it.
    #[track_caller]
    pub fn saved(&self, column: &str, name: &str) -> Value {
        self.page.evaluate_with(
            "async ([column, name]) => {
              const lanes = await window.electronAPI.swimlanes.list();
              const lane = lanes.find((one) => one.name === column);
              const rows = await window.electronAPI.automations.list();
              const row = rows.find((one) => one.swimlane_id === lane.id && one.name === name);
              if (!row) throw new Error(`${column} has no automation ${name}`);
              return row;
            }",
            [column, name],
        )
    }
}

impl Board {
    /// Opens a section, which closes the one that was open. Its body can be used only when it is seen.
    #[track_caller]
    pub fn unfold(&self, name: &str) {
        let section = self.section(name);
        if section.get_attribute("data-open").as_deref() != Some("true") {
            self.header_of(name).click();
        }
        expect(&section).to_have_attribute("data-open", "true");
        expect(&self.body_of(name)).to_be_visible();
    }

    pub fn header_of(&self, section: &str) -> Locator {
        self.section(section)
            .get_by_test_id(&format!("edit-automation-card-{section}-header"))
    }

    /// The body of a section. It is there also when the section is closed.
    pub fn body_of(&self, section: &str) -> Locator {
        self.section(section)
            .get_by_test_id(&format!("edit-automation-card-{section}-body"))
    }

    pub fn trigger_option(&self, trigger: &str) -> Locator {
        self.part(&format!("trigger-{trigger}"))
    }

    #[track_caller]
    pub fn set_trigger(&self, trigger: &str) {
        self.unfold("trigger");
        self.trigger_option(trigger).click();
    }

    /// Opens the menu of Add condition. Nothing in the section can be clicked before its switch is on.
    #[track_caller]
    pub fn unfold_condition_menu(&self) {
        self.unfold("condition");
        let switch = self.switch_of("condition");
        if switch.get_attribute("aria-checked").as_deref() != Some("true") {
            switch.click();
        }
        self.in_condition("add-condition").click();
        expect(&self.condition_menu()).to_be_visible();
    }

    #[track_caller]
    pub fn add_condition(&self, kind: &str) {
        self.unfold_condition_menu();
        self.menu_item(kind).click();
        expect(&self.condition_menu()).to_have_count(0);
        expect(&self.line(kind)).to_be_visible();
    }

    /// An entry of the list that Type opens.
    pub fn type_option(&self, kind: &str) -> Locator {
        self.page.locator(&format!(
            "[data-testid=\"edit-automation-type-option\"][data-type=\"{kind}\"]"
        ))
    }

    #[track_caller]
    pub fn pick_type(&self, kind: &str) {
        self.part("type").click();
        let option = self.type_option(kind);
        expect(&option).to_be_visible();
        option.click();
        expect(&self.part("type")).to_have_attribute("data-value", kind);
    }

    /// Opens the list of Type, and gives back its entries.
    #[track_caller]
    pub fn open_types(&self) -> Locator {
        self.part("type").click();
        let options = self.page.get_by_test_id("edit-automation-type-option");
        expect(&options.first()).to_be_visible();
        options
    }

    /// Escape closes the list and not the window below it.
    #[track_caller]
    pub fn close_types(&self, options: &Locator) {
        self.page.press("Escape");
        expect(options).to_have_count(0);
        expect(&self.editor()).to_be_visible();
        self.leave();
    }

    /// Presses Cancel. A window that got the Escape too still shows for a moment while it closes, and its button cannot be pressed then.
    #[track_caller]
    pub fn leave(&self) {
        settle_frames(&self.page, 2);
        self.part("cancel").click();
    }

    /// The switch of the column that says whether it starts agents.
    pub fn agent_switch(&self) -> Locator {
        self.manager()
            .get_by_role(&Role::named("switch", "Start an agent here"))
    }

    /// Gives a column its automations without the Column Manager. A row has only what is not usual.
    #[track_caller]
    pub fn seed(&self, column: &str, rows: &Value) {
        self.page.evaluate_with(
            "async ([column, rows]) => {
              const lanes = await window.electronAPI.swimlanes.list();
              const lane = lanes.find((one) => one.name === column);
              if (!lane) throw new Error(`no column ${column}`);
              const usual = {
                id: '', swimlane_id: lane.id, position: 0, enabled: true, config: {}, condition: null, final_line: null,
                max_runs: null, created_at: '', updated_at: '',
              };
              const whole = rows.map((row) => ({ ...usual, ...row }));
              await window.electronAPI.automations.replaceForColumn(lane.id, whole, lane.id);
            }",
            json!([column, rows]),
        );
    }

    /// The second line of a row, which says what it does.
    pub fn sentence(&self, name: &str) -> Locator {
        self.row(name)
            .get_by_test_id("column-automation-row-sentence")
    }

    /// How often it runs at most, in its mark.
    pub fn count_in_mark(&self, name: &str) -> Locator {
        self.mark(name, "frequency")
            .get_by_test_id("column-automation-frequency-count")
    }

    /// The ids of the marks of a row, in their order.
    #[track_caller]
    pub fn marks(&self, name: &str) -> Value {
        self.title_line(name).evaluate(
            "(line) => [...line.children].map((child) => child.getAttribute('data-testid')).filter((id) => id !== null)",
        )
    }

    /// A mark is a picture with a name. Its tooltip has the same words, so nobody hears them twice.
    #[track_caller]
    pub fn expect_mark(&self, name: &str, kind: &str, words: &str) {
        let mark = self.mark(name, kind);
        expect(&mark).to_have_attribute("role", "img");
        expect(&mark).to_have_attribute("aria-label", words);
        expect(&mark).to_have_accessible_name(words);
        expect(&mark).to_have_accessible_description("");
        expect(&mark.locator("svg")).to_have_count(1);
    }

    /// A row has two lines, whatever limits it has. Those are marks beside its name, and never words.
    #[track_caller]
    pub fn expect_two_lines(&self, name: &str) {
        self.expect_no_third_line(name, None);
    }

    /// The same, with the words of the second line.
    #[track_caller]
    pub fn expect_sentence(&self, name: &str, sentence: &str) {
        self.expect_no_third_line(name, Some(sentence));
    }

    #[track_caller]
    fn expect_no_third_line(&self, name: &str, sentence: Option<&str>) {
        let row = self.row(name);
        let lines = row.get_by_test_id("column-automation-row-label").evaluate(
            "(label) => [...label.children].map((child) => child.getAttribute('data-testid'))",
        );
        assert_eq!(
            lines,
            json!([
                "column-automation-row-title",
                "column-automation-row-sentence"
            ])
        );
        if let Some(sentence) = sentence {
            expect(&self.sentence(name)).to_have_text(sentence);
        }
        expect(&row.get_by_test_id("column-automation-guards")).to_have_count(0);
        expect(&row).not().to_contain_text("Only if");
        expect(&row)
            .not()
            .to_contain_text("until you move the task");
    }
}
