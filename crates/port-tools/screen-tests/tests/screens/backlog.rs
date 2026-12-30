//! The backlog: its tab and count, its items, the menu and the toolbar over several of them, and search with its filters. Without
//! these a delete or a move can hit items nobody chose, and an item can seem lost because a filter hides it.
use crate::app::{create_project, launch_page, run_id, wait_for_board};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::{File, shared};
use crate::steps::{and_then_always, set_timeout};

pub const FILE: File = File::sharing(&[
    (
        "Backlog View > view toggle shows Board and Backlog tabs",
        two_tabs,
    ),
    (
        "Backlog View > clicking Backlog tab switches to backlog view",
        switches_view,
    ),
    (
        "Backlog View > backlog shows empty state when no items",
        empty_state,
    ),
    ("Backlog View > can create a backlog task", creates),
    (
        "Backlog View > backlog count badge updates in view toggle",
        count_in_the_tab,
    ),
    ("Backlog View > can search backlog tasks", searches),
    (
        "Backlog View > a search finds an item in any letter case, also outside ASCII",
        searches_any_letter_case,
    ),
    (
        "Backlog View > a tick at don't ask again that is cancelled keeps the item and the question",
        cancelled_tick,
    ),
    ("Backlog View > can delete a backlog task", deletes),
    (
        "Backlog View > the toolbar counts and deletes a ticked row that the search hides, and no other",
        deletes_a_hidden_tick,
    ),
    ("Backlog View > can edit a backlog task", edits),
    (
        "Backlog View > headers describe the Shift+Click sort and each row has a named drag handle",
        headers_and_handle,
    ),
    (
        "Backlog View > toolbar shows Labels and Priorities buttons",
        toolbar_buttons,
    ),
    (
        "Backlog View > filter button shows and works",
        filter_button,
    ),
    (
        "Backlog View > create backlog task with attachment passes pendingAttachments",
        creates_with_attachment,
    ),
    (
        "Backlog View > edit backlog task with new attachment updates attachment_count",
        edits_with_attachment,
    ),
    (
        "Backlog View > context menu on multi-selected items shows count and moves all",
        menu_moves_all,
    ),
    (
        "Backlog View > bulk delete via context menu opens ConfirmDialog and removes both rows",
        menu_deletes_all,
    ),
    (
        "Backlog View > dialog state survives BacklogView unmount when toggling to board and back",
        dialog_comes_back,
    ),
    (
        "Backlog View > context menu on unselected item resets selection",
        menu_resets_selection,
    ),
    (
        "Backlog Search and Filter > a color that an agent gives a label shows in the open backlog at once",
        color_from_an_agent,
    ),
    (
        "Backlog Search and Filter > backlog search matches description text and clear restores all rows",
        searches_descriptions,
    ),
    (
        "Backlog Search and Filter > backlog priority filter shows matching rows and un-toggle restores all",
        filters_by_priority,
    ),
    (
        "Backlog Search and Filter > backlog label filter shows matching rows and un-toggle restores all",
        filters_by_label,
    ),
    (
        "Backlog Search and Filter > backlog search and priority filter compose with AND logic",
        search_and_filter,
    ),
    (
        "Backlog Search and Filter > backlog-search-clear button clears the input and restores all rows",
        clear_button,
    ),
    (
        "Backlog Search and Filter > board-task label appears in backlog filter popover",
        label_of_the_board,
    ),
]);

/// A page with a project of its own, on the board.
#[track_caller]
fn open_board(project: &str) -> Page {
    set_timeout(30_000);
    let page = launch_page();
    create_project(&page, project);
    page
}

/// The same, on the backlog.
#[track_caller]
fn open_backlog(project: &str) -> Page {
    let page = open_board(project);
    backlog_tab(&page).click();
    page
}

fn board_tab(page: &Page) -> Locator {
    page.get_by_test_id("view-toggle-board")
}

fn backlog_tab(page: &Page) -> Locator {
    page.get_by_test_id("view-toggle-backlog")
}

fn to_do(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
}

fn rows(page: &Page) -> Locator {
    page.get_by_test_id("backlog-task-row")
}

fn checkbox(row: &Locator) -> Locator {
    row.get_by_test_id("backlog-task-checkbox")
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("new-backlog-task-dialog")
}

fn title_field(page: &Page) -> Locator {
    page.get_by_test_id("backlog-task-title")
}

fn search(page: &Page) -> Locator {
    page.get_by_test_id("backlog-search")
}

fn words(page: &Page, words: &str) -> Locator {
    page.locator(&format!("text={words}"))
}

#[track_caller]
fn open_new_item(page: &Page) {
    page.get_by_test_id("new-backlog-task-btn").click();
}

/// The same button creates an item and saves a changed one.
#[track_caller]
fn save(page: &Page) {
    page.get_by_test_id("create-backlog-task-btn").click();
}

#[track_caller]
fn add_items(page: &Page, titles: &[&str]) {
    for title in titles {
        open_new_item(page);
        title_field(page).fill(title);
        save(page);
        dialog(page).wait_hidden(3_000);
    }
}

/// Chooses an entry in the menu that the button of the only row opens.
#[track_caller]
fn choose_in_row_menu(page: &Page, entry: &str) {
    page.get_by_test_id("backlog-row-menu-btn").click();
    page.get_by_test_id(entry).click();
}

/// The question lies over the page, so its button is the last one with this word.
#[track_caller]
fn confirm_delete(page: &Page) {
    page.locator(r#"button:has-text("Delete")"#).last().click();
}

/// Pastes a picture into the description.
#[track_caller]
fn paste_picture(page: &Page, file_name: &str) {
    page.evaluate_with(
        r#"(fileName) => {
          const textarea = document.querySelector('[data-testid="backlog-task-description"]');
          if (!textarea) return;
          const base64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
          const bytes = Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0));
          const clipboardData = new DataTransfer();
          clipboardData.items.add(new File([bytes], fileName, { type: 'image/png' }));
          textarea.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
        }"#,
        file_name,
    );
}

/// The core was given one attachment for the item with this title.
#[track_caller]
fn expect_one_attachment(page: &Page, title: &str) {
    let count = page.evaluate_with(
        "async (title) => (await window.electronAPI.backlog.list())
          .find((item) => item.title === title)?.attachment_count",
        title,
    );
    assert_eq!(count, 1);
}

fn two_tabs() {
    let page = open_board("backlog-test");
    expect(&board_tab(&page)).to_be_visible();
    expect(&backlog_tab(&page)).to_be_visible();
    expect(&board_tab(&page)).to_have_text("Board");
}

fn switches_view() {
    let page = open_board("backlog-test");
    // The board is what shows first.
    expect(&to_do(&page)).to_be_visible();

    backlog_tab(&page).click();
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    expect(&to_do(&page)).not().to_be_visible();

    board_tab(&page).click();
    expect(&to_do(&page)).to_be_visible();
}

fn empty_state() {
    let page = open_backlog("backlog-test");
    expect(&words(&page, "Backlog is empty")).to_be_visible();
}

fn creates() {
    let page = open_backlog("backlog-test");
    open_new_item(&page);
    expect(&dialog(&page)).to_be_visible();
    title_field(&page).fill("Test backlog task");
    page.get_by_test_id("backlog-task-description")
        .fill("A test description");
    save(&page);

    expect(&rows(&page)).to_be_visible();
    expect(&words(&page, "Test backlog task")).to_be_visible();
}

fn count_in_the_tab() {
    let page = open_backlog("backlog-test");
    add_items(&page, &["Item 1", "Item 2"]);
    expect(&backlog_tab(&page)).to_contain_text("2");
}

fn searches() {
    let page = open_backlog("backlog-test");
    add_items(&page, &["Fix login bug", "Add dark mode"]);

    search(&page).fill("login");
    expect(&words(&page, "Fix login bug")).to_be_visible();
    expect(&words(&page, "Add dark mode")).not().to_be_visible();

    search(&page).fill("");
    expect(&words(&page, "Add dark mode")).to_be_visible();
}

fn searches_any_letter_case() {
    let page = open_backlog("backlog-test");
    add_items(&page, &["Fix Login Bug", "Änderung der Übersicht"]);

    expect(&rows(&page)).to_have_count(2);
    for (query, title) in [
        ("fIX lOGIN", "Fix Login Bug"),
        ("änderung", "Änderung der Übersicht"),
        ("ÜBERSICHT", "Änderung der Übersicht"),
    ] {
        search(&page).fill(query);
        expect(&rows(&page)).to_have_count(1);
        expect(&rows(&page)).to_contain_text(title);
    }
}

fn cancelled_tick() {
    let page = open_backlog("backlog-test");
    add_items(&page, &["Keep me"]);

    let question = page.get_by_role(&Role::named("heading", "Delete backlog task"));
    let tick = page
        .locator("label")
        .having_text("Don't ask again")
        .locator(r#"input[type="checkbox"]"#);
    choose_in_row_menu(&page, "context-delete-item");
    tick.check();
    page.get_by_role(&Role::exactly("button", "Cancel")).click();
    expect(&question).to_have_count(0);
    expect(&rows(&page)).to_have_count(1);

    choose_in_row_menu(&page, "context-delete-item");
    expect(&question).to_be_visible();
    expect(&tick).not().to_be_checked();
    expect(&rows(&page)).to_have_count(1);
}

fn deletes() {
    let page = open_backlog("backlog-test");
    add_items(&page, &["Delete me"]);

    expect(&words(&page, "Delete me")).to_be_visible();
    let count = page.get_by_test_id("view-toggle-backlog-count");
    expect(&count).to_have_text("1");

    choose_in_row_menu(&page, "context-delete-item");
    confirm_delete(&page);
    expect(&words(&page, "Delete me")).not().to_be_visible();
    // The last item takes the count of the tab with it.
    expect(&count).to_have_count(0);
}

fn deletes_a_hidden_tick() {
    let page = open_backlog("backlog-test");
    add_items(
        &page,
        &["Fix login bug", "Add dark mode", "Refactor the API"],
    );
    for title in ["Fix login bug", "Add dark mode"] {
        checkbox(&rows(&page).having_text(title)).click();
    }

    search(&page).fill("login");
    expect(&rows(&page)).to_have_count(1);
    let toolbar = page.get_by_test_id("backlog-bulk-toolbar");
    expect(&toolbar).to_contain_text("2 selected");
    toolbar.get_by_test_id("bulk-delete-btn").click();
    confirm_delete(&page);
    expect(&toolbar).to_have_count(0);

    search(&page).fill("");
    expect(&rows(&page)).to_have_count(1);
    expect(&rows(&page).first()).to_contain_text("Refactor the API");
}

fn edits() {
    let page = open_backlog("backlog-test");
    add_items(&page, &["Original title"]);

    choose_in_row_menu(&page, "context-edit-item");
    expect(&title_field(&page)).to_have_value("Original title");
    title_field(&page).fill("Updated title");
    save(&page);

    expect(&words(&page, "Updated title")).to_be_visible();
    expect(&words(&page, "Original title"))
        .not()
        .to_be_visible();
}

/// The backlog is the one table whose rows can be put in another order, as long as no column sorts it.
fn headers_and_handle() {
    let page = open_backlog("backlog-test");
    add_items(&page, &["Reorderable item"]);

    // Priority sorts and has no tip of its own, so all that describes it is the key. A plain click needs no hint.
    let headers = page.get_by_test_id("backlog-view").locator("th");
    expect(&headers.having_text("Priority"))
        .to_have_accessible_description("Shift+Click adds a secondary sort");
    // Labels does not sort and has no tip, so there is nothing to describe.
    expect(&headers.having_text("Labels")).to_have_accessible_description("");

    // The tip repeats the name of the handle. It has to come although the drag library listens for the mouse there too.
    let handle = page.get_by_test_id("row-drag-handle");
    expect(&handle).to_have_count(1);
    expect(&handle).to_have_accessible_name("Drag to reorder");
    handle.hover();
    expect(&page.locator("[data-tooltip]")).to_have_text("Drag to reorder");
}

fn toolbar_buttons() {
    let page = open_backlog("backlog-test");
    expect(&page.get_by_test_id("manage-labels-btn")).to_be_visible();
    let priorities = page.get_by_test_id("manage-priorities-btn");
    expect(&priorities).to_be_visible();
    // Its icon is a priority meter that never changes: four bars, two of them lit.
    let meter = r#"[data-testid="priority-meter"]"#;
    expect(&priorities.locator(&format!("{meter} > span"))).to_have_count(4);
    expect(&priorities.locator(&format!("{meter} [data-filled]"))).to_have_count(2);
}

fn filter_button() {
    let page = open_backlog("backlog-test");
    let button = page.get_by_test_id("backlog-filter-btn");
    expect(&button).to_be_visible();
    expect(&button).to_have_text(pattern("Filter", ""));
    button.click();
    expect(&words(&page, "PRIORITY")).to_be_visible();
}

fn creates_with_attachment() {
    let page = open_backlog("backlog-attach-test");
    open_new_item(&page);
    title_field(&page).fill("Item with image");
    paste_picture(&page, "screenshot.png");

    let thumbnails = page.get_by_test_id("attachment-thumbnails");
    expect(&thumbnails).timeout(2_000).to_be_visible();
    // No words say how many there are, so the chips are the count.
    expect(&thumbnails.get_by_test_id("attachment-chip")).to_have_count(1);

    save(&page);
    dialog(&page).wait_hidden(3_000);
    expect(&words(&page, "Item with image")).to_be_visible();
    expect_one_attachment(&page, "Item with image");
}

fn edits_with_attachment() {
    let page = open_backlog("backlog-edit-attach-test");
    add_items(&page, &["Edit me later"]);

    choose_in_row_menu(&page, "context-edit-item");
    expect(&title_field(&page)).to_have_value("Edit me later");
    paste_picture(&page, "update.png");
    expect(&page.get_by_test_id("attachment-thumbnails"))
        .timeout(2_000)
        .to_be_visible();

    save(&page);
    dialog(&page).wait_hidden(3_000);
    expect_one_attachment(&page, "Edit me later");
}

fn menu_moves_all() {
    let page = open_backlog("backlog-ctx-multi");
    add_items(&page, &["Task A", "Task B", "Task C"]);
    let rows = rows(&page);
    expect(&rows).to_have_count(3);

    checkbox(&rows.nth(0)).check();
    checkbox(&rows.nth(1)).check();
    rows.nth(0).right_click();
    expect(&words(&page, "Move 2 items to")).to_be_visible();
    expect(&words(&page, "Delete 2 items")).to_be_visible();

    page.get_by_test_id("context-move-to-board").first().click();
    expect(&rows).to_have_count(1);
    expect(&words(&page, "Task C")).to_be_visible();
}

fn menu_deletes_all() {
    let page = open_backlog("backlog-bulk-delete");
    add_items(&page, &["Delete Alpha", "Delete Beta"]);
    let rows = rows(&page);
    expect(&rows).to_have_count(2);

    checkbox(&rows.nth(0)).check();
    checkbox(&rows.nth(1)).check();
    rows.nth(0).right_click();
    let entry = page.get_by_test_id("context-delete-item");
    expect(&entry).to_be_visible();
    expect(&entry).to_have_text("Delete 2 items");
    entry.click();

    let confirm = page.locator(r#"button:has-text("Delete 2 items")"#);
    expect(&confirm).to_be_visible();
    confirm.click();
    expect(&rows).to_have_count(0);
    expect(&words(&page, "Delete Alpha")).not().to_be_visible();
    expect(&words(&page, "Delete Beta")).not().to_be_visible();
}

/// The dialog is drawn only with the backlog, but whether it is open is kept outside of it. The backdrop lies over the tabs and a
/// click on it closes the dialog, so all steps go through the store.
fn dialog_comes_back() {
    let page = open_backlog("backlog-dialog-persist");
    let show_view = |view: &str| {
        page.evaluate_with(
            "(activeView) => { window.__zustandStores.board.setState({ activeView }); }",
            view,
        );
    };
    page.evaluate("() => { window.__zustandStores.backlog.setState({ showNewDialog: true }); }");
    expect(&dialog(&page)).to_be_visible();

    show_view("board");
    expect(&dialog(&page)).not().to_be_attached();
    show_view("backlog");
    expect(&dialog(&page)).to_be_visible();
}

fn menu_resets_selection() {
    let page = open_backlog("backlog-ctx-reset");
    add_items(&page, &["Item X", "Item Y"]);
    let first = rows(&page).nth(0);
    let second = rows(&page).nth(1);

    checkbox(&first).check();
    expect(&checkbox(&first)).to_be_checked();
    second.right_click();
    expect(&checkbox(&first)).not().to_be_checked();
    expect(&checkbox(&second)).to_be_checked();

    // The words are those for one item.
    expect(&page.get_by_test_id("context-move-to-board").first()).to_be_visible();
    expect(&words(&page, "Delete 2 items"))
        .not()
        .to_be_visible();
    expect(&page.get_by_test_id("context-delete-item")).to_have_text("Delete");
}

/// The backlog with three items, which differ in their words, labels and priority:
/// "Fix login bug" has `bug` and `auth` and is High, "Add dark mode" has `feature` and is Medium, "Refactor API routes" has
/// `refactor` and is Low. A task of the board has the label `board-only`, and no item has it.
#[track_caller]
fn three_items() -> Page {
    let page = launch_page();
    create_project(&page, &format!("backlog-filter-test-{}", run_id()));
    wait_for_board(&page);
    page.evaluate(
        "async () => {
          const lanes = await window.electronAPI.swimlanes.list();
          const toDo = lanes.find((lane) => lane.name === 'To Do');
          if (!toDo) throw new Error('To Do lane not found');
          await window.electronAPI.tasks.create({
            title: 'Board task only', description: '', swimlane_id: toDo.id, labels: ['board-only'],
          });
        }",
    );

    backlog_tab(&page).click();
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    page.evaluate(
        "async () => {
          await window.electronAPI.config.set({
            backlog: {
              labelColors: {
                bug: '#ef4444', auth: '#f97316', feature: '#3b82f6', refactor: '#8b5cf6', 'board-only': '#06b6d4',
              },
            },
          });
        }",
    );
    for (title, description) in [
        ("Fix login bug", "auth service broken"),
        ("Add dark mode", "theme switcher"),
        ("Refactor API routes", "clean up endpoints"),
    ] {
        open_new_item(&page);
        title_field(&page).fill(title);
        page.get_by_test_id("backlog-task-description")
            .fill(description);
        save(&page);
        dialog(&page).wait_hidden(3_000);
    }
    expect(&rows(&page)).to_have_count(3);

    // Labels and priorities go through the core, and the page loads them again.
    page.evaluate(
        "async () => {
          const { backlog } = window.electronAPI;
          const items = await backlog.list();
          const change = async (title, labels, priority) => {
            const item = items.find((candidate) => candidate.title === title);
            if (item) await backlog.update({ id: item.id, labels, priority });
          };
          await change('Fix login bug', ['bug', 'auth'], 3);
          await change('Add dark mode', ['feature'], 2);
          await change('Refactor API routes', ['refactor'], 1);
          await window.__zustandStores.backlog.getState().loadBacklog();
          await window.__zustandStores.config.getState().loadConfig();
        }",
    );
    expect(&rows(&page)).to_have_count(3);
    page
}

/// Runs a case on the page they share, and leaves it without a search, a filter or an open filter menu.
#[track_caller]
fn on_shared_page(case: impl FnOnce(&Page)) {
    let page = shared(three_items);
    case(&page);
    page.evaluate(
        "() => {
          window.__zustandStores.backlog.setState({
            backlogSearchQuery: '', backlogPriorityFilters: new Set(), backlogLabelFilters: new Set(),
          });
        }",
    );
    if filter_heading(&page).is_visible() {
        close_filter(&page);
    }
    expect(&search(&page)).timeout(2_000).to_have_value("");
}

/// The box around the filter button and its menu. The table has the words of the menu too.
fn filter(page: &Page) -> Locator {
    page.get_by_test_id("backlog-filter-btn").locator("..")
}

fn filter_heading(page: &Page) -> Locator {
    filter(page).locator("text=Priority").first()
}

#[track_caller]
fn open_filter(page: &Page) {
    page.get_by_test_id("backlog-filter-btn").click();
    expect(&filter_heading(page)).to_be_visible();
}

/// A click outside closes it.
#[track_caller]
fn close_filter(page: &Page) {
    words(page, "Kangentic").first().click();
    expect(&filter_heading(page)).not().to_be_visible();
}

#[track_caller]
fn expect_only_the_login_bug(page: &Page) {
    expect(&rows(page)).to_have_count(1);
    expect(&words(page, "Fix login bug")).to_be_visible();
    expect(&words(page, "Add dark mode")).not().to_be_visible();
    expect(&words(page, "Refactor API routes"))
        .not()
        .to_be_visible();
}

fn color_from_an_agent() {
    on_shared_page(|page| {
        let color_bug = |color: &str| {
            page.evaluate_with(
                "async (bug) => {
                  const { config } = window.electronAPI;
                  const { labelColors } = (await config.get()).backlog;
                  await config.set({ backlog: { labelColors: { ...labelColors, bug } } });
                  window.__mockFireLabelColorsChanged();
                }",
                color,
            );
        };
        let label = rows(page)
            .having_text("Fix login bug")
            .get_by_text_exactly("bug");
        expect(&label).to_have_css("color", "rgb(239, 68, 68)");
        and_then_always(
            || {
                color_bug("#22c55e");
                expect(&label).to_have_css("color", "rgb(34, 197, 94)");
            },
            || color_bug("#ef4444"),
        );
        expect(&label).to_have_css("color", "rgb(239, 68, 68)");
    });
}

fn searches_descriptions() {
    on_shared_page(|page| {
        // No title has these words.
        search(page).fill("auth service");
        expect_only_the_login_bug(page);
        search(page).fill("");
        expect(&rows(page)).to_have_count(3);
    });
}

fn filters_by_priority() {
    on_shared_page(|page| {
        open_filter(page);
        let high = filter(page).locator("text=High");
        high.click();
        expect_only_the_login_bug(page);
        high.click();
        expect(&rows(page)).to_have_count(3);
        close_filter(page);
    });
}

fn filters_by_label() {
    on_shared_page(|page| {
        open_filter(page);
        let auth = filter(page).locator("text=auth");
        auth.click();
        expect_only_the_login_bug(page);
        auth.click();
        expect(&rows(page)).to_have_count(3);
        close_filter(page);
    });
}

fn search_and_filter() {
    on_shared_page(|page| {
        open_filter(page);
        let high = filter(page).locator("text=High");
        high.click();
        // The open menu could lie over the search field.
        close_filter(page);

        // The search alone would find this one, but it is not High.
        search(page).fill("refactor");
        expect(&words(page, "Refactor API routes"))
            .not()
            .to_be_visible();
        expect(&words(page, "Fix login bug")).not().to_be_visible();

        // This one is High, and the search finds it too.
        search(page).fill("auth");
        expect(&words(page, "Fix login bug")).to_be_visible();
        expect(&words(page, "Refactor API routes"))
            .not()
            .to_be_visible();

        search(page).fill("");
        page.get_by_test_id("backlog-filter-btn").click();
        high.click();
        close_filter(page);
    });
}

fn clear_button() {
    on_shared_page(|page| {
        search(page).fill("auth");
        expect(&rows(page)).to_have_count(1);
        page.get_by_test_id("backlog-search-clear").click();
        expect(&search(page)).to_have_value("");
        expect(&rows(page)).to_have_count(3);
    });
}

/// The menu offers the labels of the backlog and those of the board.
fn label_of_the_board() {
    on_shared_page(|page| {
        // The task was made through the core, so the board has to load it.
        page.evaluate("async () => { await window.__zustandStores.board.getState().loadBoard(); }");
        open_filter(page);
        let board_only = filter(page).locator("text=board-only");
        expect(&board_only).timeout(3_000).to_be_visible();

        // No item has it.
        board_only.click();
        expect(&rows(page)).to_have_count(0);
        board_only.click();
        expect(&rows(page)).to_have_count(3);
        close_filter(page);
    });
}
