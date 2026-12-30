//! The filter and the search of the board. Without these a card that does not fit stays on the board, one that fits is gone, or the
//! board does not come back when the user clears them.
use crate::app::{create_project, launch_page, run_id};
use crate::board::create_task;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "Board Filters > filter popover opens on click",
        opens_on_click,
    ),
    ("Board Filters > priority toggle filters tasks", by_priority),
    ("Board Filters > label toggle filters tasks", by_label),
    (
        "Board Filters > combined priority + label filter uses AND logic",
        by_both,
    ),
    (
        "Board Filters > CountBadge shows correct active filter count",
        count_badge,
    ),
    ("Board Filters > clear all resets filters", clear_all),
    (
        "Board Filters > click outside closes popover",
        click_outside,
    ),
    (
        "Board Search > title match filters to matching task only",
        search_title,
    ),
    (
        "Board Search > description match filters to matching task only",
        search_description,
    ),
    (
        "Board Search > clear button resets input and restores all tasks",
        search_clear,
    ),
    (
        "Board Search > #<number> filters to the task with that ticket number",
        search_number,
    ),
    (
        "Board Search > search and priority filter compose with AND logic",
        search_and_filter,
    ),
]);

/// A board with four tasks that differ in label and priority. Each case leaves it with no filter, no search and a closed popover.
#[track_caller]
fn board_with_tasks() -> Page {
    let page = launch_page();
    create_project(&page, &format!("filter-test-{}", run_id()));
    create_task(&page, "Auth bug fix", "Fix authentication flow");
    create_task(&page, "Dashboard feature", "New chart component");
    create_task(&page, "API refactor", "Clean up endpoints");
    create_task(&page, "Docs update", "Refresh README");
    page.evaluate(
        "async () => {
          const core = window.electronAPI;
          const wanted = {
            'Auth bug fix': { labels: ['bug', 'auth'], priority: 3 },
            'Dashboard feature': { labels: ['feature'], priority: 2 },
            'API refactor': { labels: ['refactor', 'auth'], priority: 1 },
            'Docs update': { labels: ['docs'], priority: 0 },
          };
          for (const [title, values] of Object.entries(wanted)) {
            const task = (await core.tasks.list()).find((one) => one.title === title);
            if (!task) throw new Error('there is no task ' + title);
            await core.tasks.update({ id: task.id, ...values });
          }
          const labelColors = {
            bug: '#ef4444', feature: '#3b82f6', auth: '#f97316', refactor: '#8b5cf6', docs: '#6b7280',
          };
          await core.config.set({ backlog: { labelColors } });
          await window.__zustandStores.board.getState().loadBoard();
          await window.__zustandStores.config.getState().loadConfig();
        }",
    );
    // The board has drawn the labels once a card shows one.
    expect(&page.get_by_test_id("swimlane").get_by_text_exactly("docs")).to_be_visible();
    page
}

fn card(page: &Page, title: &str) -> Locator {
    page.get_by_test_id("swimlane")
        .locator(&format!("text={title}"))
}

fn filter_button(page: &Page) -> Locator {
    page.get_by_test_id("board-filter-btn")
}

/// Something in the popover of the filter, by its words.
fn in_filter(page: &Page, words: &str) -> Locator {
    filter_button(page)
        .locator("..")
        .locator(&format!("text={words}"))
}

#[track_caller]
fn open_filter(page: &Page) {
    filter_button(page).click();
    page.get_by_test_id("filter-priority")
        .first()
        .wait_visible(5_000);
}

/// Closes it by its own button, for the next case.
#[track_caller]
fn close_filter(page: &Page) {
    filter_button(page).click();
    page.get_by_test_id("filter-priority")
        .first()
        .wait_detached(5_000);
}

/// Clicks on the title bar, where a click does nothing else.
#[track_caller]
fn click_title_bar(page: &Page) {
    page.locator("text=Kangentic").first().click();
}

#[track_caller]
fn search(page: &Page, words: &str) {
    page.get_by_test_id("board-search").fill(words);
}

fn opens_on_click() {
    let page = shared(board_with_tasks);
    filter_button(&page).click();
    expect(&page.locator("text=Priority").first()).to_be_visible();
    expect(&page.locator("text=None").first()).to_be_visible();
    close_filter(&page);
}

fn by_priority() {
    let page = shared(board_with_tasks);
    open_filter(&page);
    let high = in_filter(&page, "High");
    // Its state is `aria-pressed`, which a screen reader says.
    let toggle = page.locator(r#"[data-testid="filter-priority"][data-priority="3"]"#);
    expect(&toggle).to_have_attribute("aria-pressed", "false");
    high.click();
    expect(&toggle).to_have_attribute("aria-pressed", "true");

    expect(&card(&page, "Auth bug fix")).to_be_visible();
    expect(&card(&page, "Dashboard feature"))
        .not()
        .to_be_visible();
    expect(&card(&page, "API refactor")).not().to_be_visible();
    expect(&card(&page, "Docs update")).not().to_be_visible();

    high.click();
    expect(&toggle).to_have_attribute("aria-pressed", "false");
    expect(&card(&page, "Auth bug fix")).to_be_visible();
    expect(&card(&page, "Dashboard feature")).to_be_visible();
    close_filter(&page);
}

fn by_label() {
    let page = shared(board_with_tasks);
    open_filter(&page);
    let toggle = page.locator(r#"[data-testid="filter-label"][data-label="auth"]"#);
    expect(&toggle).to_have_attribute("aria-pressed", "false");
    toggle.click();
    expect(&toggle).to_have_attribute("aria-pressed", "true");

    expect(&card(&page, "Auth bug fix")).to_be_visible();
    expect(&card(&page, "API refactor")).to_be_visible();
    expect(&card(&page, "Dashboard feature"))
        .not()
        .to_be_visible();
    expect(&card(&page, "Docs update")).not().to_be_visible();

    toggle.click();
    expect(&toggle).to_have_attribute("aria-pressed", "false");
    expect(&card(&page, "Dashboard feature")).to_be_visible();
    expect(&card(&page, "Docs update")).to_be_visible();
    close_filter(&page);
}

fn by_both() {
    let page = shared(board_with_tasks);
    open_filter(&page);
    let high = in_filter(&page, "High");
    let auth = in_filter(&page, "auth");
    high.click();
    auth.click();

    // The other task with this label has a low priority.
    expect(&card(&page, "Auth bug fix")).to_be_visible();
    expect(&card(&page, "API refactor")).not().to_be_visible();

    high.click();
    auth.click();
    close_filter(&page);
}

fn count_badge() {
    let page = shared(board_with_tasks);
    open_filter(&page);
    let high = in_filter(&page, "High");
    let bug = in_filter(&page, "bug");
    high.click();
    bug.click();

    let badge = filter_button(&page).get_by_test_id("board-filter-btn-count");
    expect(&badge).to_have_text("2");

    high.click();
    bug.click();
    close_filter(&page);
}

fn clear_all() {
    let page = shared(board_with_tasks);
    open_filter(&page);
    in_filter(&page, "High").click();
    expect(&card(&page, "Dashboard feature"))
        .not()
        .to_be_visible();

    in_filter(&page, "Clear all filters").click();
    expect(&card(&page, "Auth bug fix")).to_be_visible();
    expect(&card(&page, "Dashboard feature")).to_be_visible();
    expect(&card(&page, "API refactor")).to_be_visible();
    expect(&card(&page, "Docs update")).to_be_visible();
    close_filter(&page);
}

fn click_outside() {
    let page = shared(board_with_tasks);
    filter_button(&page).click();
    expect(&page.locator("text=Priority").first()).to_be_visible();

    click_title_bar(&page);
    expect(&page.get_by_test_id("filter-priority")).to_have_count(0);
    expect(&page.get_by_text_exactly("Priority")).to_have_count(0);
}

fn search_title() {
    let page = shared(board_with_tasks);
    search(&page, "auth");
    expect(&card(&page, "Auth bug fix")).to_be_visible();
    expect(&card(&page, "Dashboard feature"))
        .not()
        .to_be_visible();
    expect(&card(&page, "API refactor")).not().to_be_visible();
    expect(&card(&page, "Docs update")).not().to_be_visible();
    search(&page, "");
}

fn search_description() {
    let page = shared(board_with_tasks);
    // Only the description of one task has this word, and no title.
    search(&page, "chart");
    expect(&card(&page, "Dashboard feature")).to_be_visible();
    expect(&card(&page, "Auth bug fix")).not().to_be_visible();
    search(&page, "");
}

fn search_clear() {
    let page = shared(board_with_tasks);
    search(&page, "auth");
    expect(&card(&page, "Dashboard feature"))
        .not()
        .to_be_visible();

    page.get_by_test_id("board-search-clear").click();
    expect(&page.get_by_test_id("board-search")).to_have_value("");
    expect(&card(&page, "Auth bug fix")).to_be_visible();
    expect(&card(&page, "Dashboard feature")).to_be_visible();
    expect(&card(&page, "API refactor")).to_be_visible();
    expect(&card(&page, "Docs update")).to_be_visible();
}

fn search_number() {
    let page = shared(board_with_tasks);
    let (dashboard, highest): (u32, u32) = page.read(
        "async () => {
          const tasks = await window.electronAPI.tasks.list();
          const dashboard = tasks.find((task) => task.title === 'Dashboard feature').display_id;
          return [dashboard, Math.max(...tasks.map((task) => task.display_id))];
        }",
        (),
    );

    // The numbers follow each other, so none begins with another one.
    search(&page, &format!("#{dashboard}"));
    expect(&card(&page, "Dashboard feature")).to_be_visible();
    expect(&card(&page, "Auth bug fix")).not().to_be_visible();
    expect(&card(&page, "API refactor")).not().to_be_visible();
    expect(&card(&page, "Docs update")).not().to_be_visible();

    // No task has this number.
    search(&page, &format!("#{}", highest + 999));
    expect(&card(&page, "Dashboard feature"))
        .not()
        .to_be_visible();
    expect(&card(&page, "Auth bug fix")).not().to_be_visible();

    search(&page, "");
    expect(&card(&page, "Dashboard feature")).to_be_visible();
}

fn search_and_filter() {
    let page = shared(board_with_tasks);
    filter_button(&page).click();
    expect(&page.locator("text=Priority").first()).to_be_visible();
    let high = in_filter(&page, "High");
    high.click();
    // The open popover would lie over the search.
    click_title_bar(&page);
    expect(&page.get_by_test_id("filter-priority")).to_have_count(0);

    // One task has the word and a low priority, and the other one the priority without the word.
    search(&page, "refactor");
    expect(&card(&page, "API refactor")).not().to_be_visible();
    expect(&card(&page, "Auth bug fix")).not().to_be_visible();

    // This task has both.
    search(&page, "auth");
    expect(&card(&page, "Auth bug fix")).to_be_visible();

    search(&page, "");
    filter_button(&page).click();
    high.click();
    click_title_bar(&page);
    expect(&page.get_by_test_id("filter-priority")).to_have_count(0);
}
