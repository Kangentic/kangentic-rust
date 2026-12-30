//! The field of Move to column that names the other column, and its menu. The menu lies over the page and not in the window, so the focus
//! has to be brought back by the app.
use serde_json::json;

use super::editor::{Board, TURN_END};
use crate::app::computed_color;
use crate::expect::expect;
use crate::locator::{Find, Locator};

/// The window of a new Move to column, with its Column field.
struct Field {
    board: Board,
    /// The field, which opens the menu.
    target: Locator,
    menu: Locator,
    options: Locator,
}

impl Field {
    #[track_caller]
    fn open() -> Self {
        let board = Board::open_on("Executing");
        board.add(TURN_END, "move_to_column");
        Self::of(board)
    }

    fn of(board: Board) -> Self {
        let id = "automation-config-targetColumn";
        Self {
            target: board.section("action").get_by_test_id(id),
            menu: board.page.get_by_test_id(&format!("{id}-menu")),
            options: board.page.get_by_test_id(&format!("{id}-option")),
            board,
        }
    }

    #[track_caller]
    fn press(&self, keys: &str) {
        self.board.page.press(keys);
    }

    /// The arrow opens the menu, with the focus on what is chosen: Next column, which is the first.
    #[track_caller]
    fn open_menu_by_keyboard(&self) {
        self.target.focus();
        self.press("ArrowDown");
        expect(&self.menu).to_be_visible();
        expect(&self.options.first()).to_be_focused();
    }

    /// The menu is gone, the field has the focus, and nothing else has closed or changed.
    #[track_caller]
    fn expect_closed_onto_field(&self) {
        expect(&self.menu).to_have_count(0);
        expect(&self.target).to_be_focused();
        expect(&self.board.editor()).to_be_visible();
        expect(&self.board.manager()).to_be_visible();
        expect(&self.target).to_have_attribute("data-value", "");
    }

    /// The icon of an option has the color that the core has for Testing.
    #[track_caller]
    fn expect_color_of_testing(&self, option: &Locator) {
        let page = &self.board.page;
        let color: String = page.read(
            "async () => {
              const lanes = await window.electronAPI.swimlanes.list();
              return lanes.find((lane) => lane.name === 'Testing').color;
            }",
            (),
        );
        let drawn = glyph(option)
            .locator("svg")
            .evaluate("(icon) => getComputedStyle(icon).color");
        assert_eq!(drawn, computed_color(page, &color));
    }
}

/// The icon of a column in the field or in an option.
fn glyph(place: &Locator) -> Locator {
    place.get_by_test_id("column-picker-glyph")
}

pub fn starts_at_the_next_column() {
    let field = Field::open();
    let action = field.board.section("action");
    let message = action.get_by_test_id("automation-config-message");
    expect(&message).to_be_visible();
    // An example in a field that may stay empty would look like what is sent then.
    assert_eq!(message.get_attribute("placeholder").unwrap_or_default(), "");
    let beside = |label: &str| {
        action
            .get_by_text_exactly(label)
            .locator("xpath=..")
            .get_by_text_exactly("Optional")
    };
    expect(&beside("Message")).to_be_visible();
    expect(&beside("Column")).to_have_count(0);

    expect(&field.target).to_have_attribute("data-value", "");
    expect(&field.target).to_have_text("Next column");
    field.target.click();
    let first = field.options.first();
    expect(&first).to_have_text("Next column");
    expect(&first).to_have_attribute("data-value", "");
    // The other columns follow, without the one that the automation belongs to.
    expect(&field.options.having_text("Testing")).to_have_count(1);
    expect(&field.options.having_text("Executing")).to_have_count(0);
    field.press("Escape");
    expect(&field.options).to_have_count(0);
    field.board.leave();
}

pub fn icons_in_their_colors() {
    let field = Field::open();
    let Field {
        board,
        target,
        menu,
        options,
    } = &field;
    target.click();
    expect(menu).to_be_visible();

    // Next column can be any column. So it has an arrow and no icon, and a line below it.
    let first = options.first();
    expect(&first.get_by_test_id("column-picker-leading-glyph")).to_have_count(1);
    expect(&glyph(&first)).to_have_count(0);
    expect(&menu.get_by_test_id("automation-config-targetColumn-divider")).to_have_count(1);
    let testing = options.having_text("Testing");
    field.expect_color_of_testing(&testing);

    testing.click();
    expect(menu).to_be_hidden();
    expect(target).to_have_attribute("data-value", "Testing");
    expect(target).to_have_text("Testing");
    expect(&glyph(target)).to_have_count(1);

    // Escape closes the menu, and not the window below it.
    target.click();
    expect(menu).to_be_visible();
    field.press("Escape");
    expect(menu).to_be_hidden();
    expect(&board.editor()).to_be_visible();
    board.leave();
}

pub fn renamed_and_not_saved() {
    let board = Board::open_on("Testing");
    board
        .manager()
        .get_by_test_id("board-manager-name")
        .fill("Verify");
    board.tab("Executing").click();
    board.add(TURN_END, "move_to_column");
    let field = Field::of(board);
    field.target.click();
    // The choices are those of the open Column Manager. The core still has the old name, with the same color.
    expect(&field.options.having_text("Testing")).to_have_count(0);
    let renamed = field.options.having_text("Verify");
    expect(&renamed).to_have_count(1);
    field.expect_color_of_testing(&renamed);
    field.press("Escape");
    field.board.leave();
}

pub fn keyboard_alone() {
    let field = Field::open();
    field.open_menu_by_keyboard();
    field.press("ArrowDown");
    let second = field.options.nth(1);
    expect(&second).to_be_focused();
    let chosen = second.get_attribute("data-value").unwrap_or_default();
    assert_ne!(chosen, "");

    field.press("Enter");
    expect(&field.menu).to_be_hidden();
    expect(&field.target).to_have_attribute("data-value", chosen);
    expect(&field.target).to_be_focused();
    expect(&field.board.editor()).to_be_visible();
}

/// By itself, Tab would go from the end of the page to somewhere outside of both windows, and leave the menu open.
pub fn tab_closes() {
    let field = Field::open();
    field.open_menu_by_keyboard();
    field.press("Tab");
    field.expect_closed_onto_field();
}

/// The focus is not on the choice that is taken, so to close is not to choose.
pub fn shift_tab_closes() {
    let field = Field::open();
    field.open_menu_by_keyboard();
    field.press("ArrowDown");
    expect(&field.options.nth(1)).to_be_focused();
    field.press("Shift+Tab");
    field.expect_closed_onto_field();
}

pub fn up_to_the_field_and_back() {
    let field = Field::open();
    field.open_menu_by_keyboard();
    field.press("ArrowUp");
    expect(&field.target).to_be_focused();
    expect(&field.menu).to_be_visible();
    field.press("ArrowDown");
    expect(&field.options.first()).to_be_focused();
    field.press("Escape");
    expect(&field.menu).to_have_count(0);
    field.board.leave();
}

pub fn column_that_is_gone() {
    let board = Board::open();
    board.seed(
        "Executing",
        &json!([{ "name": "Hand off", "type": "move_to_column", "trigger": "turn_end", "config": { "targetColumn": "Gone" } }]),
    );
    board.open_column("Executing");
    board.edit("Hand off");
    let field = Field::of(board);
    // That the window opened changes nothing.
    let name = "Gone (not on this board)";
    expect(&field.target).to_have_attribute("data-value", "Gone");
    expect(&field.target).to_have_text(name);
    expect(&glyph(&field.target)).to_have_count(0);

    field.target.click();
    let gone = field.options.last();
    expect(&gone).to_have_attribute("data-value", "Gone");
    expect(&gone).to_have_text(name);
    expect(&gone).to_have_attribute("aria-selected", "true");
    expect(&glyph(&gone)).to_have_count(0);
    field.press("Escape");
    expect(&field.options).to_have_count(0);
    field.board.leave();
}
