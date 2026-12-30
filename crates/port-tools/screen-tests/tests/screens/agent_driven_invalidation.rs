//! Without these a change that an agent or the phone made is missing from an open board, or from the board of another project when the
//! user switches to it, or the app announces its own housekeeping with a notice.
use serde_json::json;

use crate::app::{WINDOW, open_app, settle_frames};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "useAgentDrivenInvalidation - background project push invalidates cache > tasks.onCreatedByAgent targeting background project forces cold reload on next switch",
        created_elsewhere,
    ),
    (
        "useAgentDrivenInvalidation - background project push invalidates cache > tasks.onUpdatedByAgent targeting background project forces cold reload on next switch",
        updated_elsewhere,
    ),
    (
        "useAgentDrivenInvalidation - background project push invalidates cache > tasks.onDeletedByAgent targeting background project forces cold reload on next switch",
        deleted_elsewhere,
    ),
    (
        "useAgentDrivenInvalidation - background project push invalidates cache > swimlanes.onUpdatedByAgent targeting background project forces cold reload on next switch",
        column_elsewhere,
    ),
    (
        "useAgentDrivenInvalidation - background project push invalidates cache > backlog.onChangedByAgent targeting background project forces cold reload on next switch",
        backlog_elsewhere,
    ),
    (
        "useAgentDrivenInvalidation - background project push invalidates cache > backlog.onLabelColorsChanged invalidates all cached projects",
        label_colors,
    ),
    (
        "useAgentDrivenInvalidation - current project push does not dirty cache > tasks.onCreatedByAgent for the current project keeps the board warm for the way back",
        stays_warm,
    ),
    (
        "a push while the Column Manager is open > an agent renames columns, and the name being typed there stays",
        typed_name_stays,
    ),
    (
        "Cross-project shortcuts isolation via warm cache > A->B->A round-trip never shows B shortcuts on A, before or after they are read again",
        shortcuts_stay_apart,
    ),
    (
        "useAgentDrivenInvalidation - current project create renders the card > tasks.onCreatedByAgent for the current project renders the new card in its lane",
        created_here,
    ),
    (
        "useAgentDrivenInvalidation - task:sessionResync is a quiet reconcile > same-project resync reloads the board and raises no toast",
        resync_here,
    ),
    (
        "useAgentDrivenInvalidation - task:sessionResync is a quiet reconcile > background-project resync invalidates that project cache, does not reload the active board, and raises no toast",
        resync_elsewhere,
    ),
    (
        "useAgentDrivenInvalidation - task:prLinkChanged is a quiet reconcile > same-project PR-link change reloads the board and raises no toast",
        link_here,
    ),
    (
        "useAgentDrivenInvalidation - task:prLinkChanged is a quiet reconcile > a burst of PR-link pushes raises no toasts at all",
        burst_of_links,
    ),
    (
        "useAgentDrivenInvalidation - task:prLinkChanged is a quiet reconcile > background-project PR-link change invalidates that cache, does not reload the active board, and raises no toast",
        link_elsewhere,
    ),
    (
        "useAgentDrivenInvalidation - task:movedByMobile is a quiet invalidation > same-project mobile move reloads the board and raises no toast",
        phone_here,
    ),
    (
        "useAgentDrivenInvalidation - task:movedByMobile is a quiet invalidation > background-project mobile move invalidates that project cache, does not reload the active board, and raises no toast",
        phone_elsewhere,
    ),
]);

const PROJECT_A: &str = "proj-inv-a";
const PROJECT_B: &str = "proj-inv-b";
const TASK_A: &str = "task-inv-a";
const TASK_B: &str = "task-inv-b";
const ALPHA: &str = "Inv Alpha";
const BETA: &str = "Inv Beta";
const ALPHA_TITLE: &str = "Alpha Inv Task";
const BETA_TITLE: &str = "Beta Inv Task";

const SEED: &str = include_str!("seeds/agent_driven_invalidation.js");
const SHORTCUTS: &str = include_str!("seeds/agent_driven_invalidation_shortcuts.js");

/// Functions of the mock that send a push nobody should be told of.
const RESYNC: &str = "__mockFireTaskSessionResync";
const LINK_CHANGED: &str = "__mockFireTaskPrLinkChanged";
const MOVED_BY_PHONE: &str = "__mockFireTaskMovedByMobile";

/// The board of Alpha.
#[track_caller]
fn open(how: &Open, scripts: &[&str]) -> Page {
    let page = open_app(how, scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    expect(&card(&page, ALPHA_TITLE)).to_be_visible();
    page
}

/// A card by its whole title.
fn card(page: &Page, title: &str) -> Locator {
    page.locator("[data-swimlane-name]")
        .get_by_text_exactly(title)
}

fn card_of(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-swimlane-name] [data-task-id="{task}"]"#))
}

fn row_of(page: &Page, project: &str) -> Locator {
    page.locator(&format!(r#"[role="button"]:has-text("{project}")"#))
}

fn backlog_tab(page: &Page) -> Locator {
    page.get_by_test_id("view-toggle-backlog")
}

/// Switches, and waits for what only that project has. Both have the same columns.
#[track_caller]
fn switch_to(page: &Page, project: &str) {
    row_of(page, project).click();
    let is_alpha = project == ALPHA;
    let gone = if is_alpha { TASK_B } else { TASK_A };
    expect(&card_of(page, gone)).to_have_count(0);
    // When its task was deleted, Beta has no card left, so the columns stand for it.
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_visible();
    if is_alpha {
        expect(&card_of(page, TASK_A)).to_be_visible();
    }
}

/// Both projects seen, and Alpha open again. From here a switch restores what was kept of a board and reads nothing again. So what a
/// case changes in the mock shows only when its push has made the page read.
#[track_caller]
fn see_both_projects() -> Page {
    let page = open(&Open::default(), &[SEED]);
    switch_to(&page, BETA);
    expect(&card(&page, BETA_TITLE)).to_be_visible();
    switch_to(&page, ALPHA);
    page
}

/// Gives a task another title, and the page hears nothing of it.
#[track_caller]
fn retitle(page: &Page, task: &str, title: &str) {
    page.evaluate_with(
        "([id, title]) => {
          const { tasks } = window.__seed;
          const index = tasks.findIndex((task) => task.id === id);
          tasks[index] = { ...tasks[index], title };
        }",
        [task, title],
    );
}

/// The page hears nothing of this one either.
#[track_caller]
fn add_backlog_item(page: &Page, title: &str) {
    page.evaluate_with(
        "(title) => {
          const { backlogTasks } = window.__seed;
          const position = backlogTasks.length;
          backlogTasks.push({ id: `backlog-${position}`, title, description: '', priority: 0, labels: [], position });
        }",
        title,
    );
}

/// Sends a push that has nothing but its project.
#[track_caller]
fn push(page: &Page, name: &str, project: &str) {
    page.evaluate_with(
        "([name, project]) => { window[name](project); }",
        [name, project],
    );
}

#[track_caller]
fn push_backlog_changed(page: &Page, project: &str) {
    push(page, "__mockFireBacklogChangedByAgent", project);
}

fn created_elsewhere() {
    let page = see_both_projects();
    page.evaluate_with(
        "([project, task]) => {
          const { tasks } = window.__seed;
          const beta = tasks.find((one) => one.id === task);
          tasks.push({ ...beta, id: 'task-inv-new', title: 'New Beta Task', position: 1 });
          window.__mockFireTaskCreatedByAgent('task-inv-new', 'New Beta Task', 'To Do', project);
        }",
        [PROJECT_B, TASK_B],
    );
    switch_to(&page, BETA);
    expect(&card(&page, "New Beta Task")).to_be_visible();
}

fn updated_elsewhere() {
    let page = see_both_projects();
    retitle(&page, TASK_B, "Updated Beta Task");
    page.evaluate_with(
        "([task, project]) => { window.__mockFireTaskUpdatedByAgent(task, 'Updated Beta Task', project); }",
        [TASK_B, PROJECT_B],
    );
    switch_to(&page, BETA);
    expect(&card(&page, "Updated Beta Task")).to_be_visible();
    expect(&card(&page, BETA_TITLE)).to_have_count(0);
}

fn deleted_elsewhere() {
    let page = see_both_projects();
    page.evaluate_with(
        "([task, project]) => {
          const { tasks } = window.__seed;
          tasks.splice(tasks.findIndex((one) => one.id === task), 1);
          window.__mockFireTaskDeletedByAgent(task, 'Beta Inv Task', project);
        }",
        [TASK_B, PROJECT_B],
    );
    switch_to(&page, BETA);
    expect(&card(&page, BETA_TITLE)).to_have_count(0);
}

fn column_elsewhere() {
    let page = see_both_projects();
    page.evaluate_with(
        "(project) => {
          const { swimlanes } = window.__seed;
          swimlanes[0] = { ...swimlanes[0], name: 'Renamed By Agent' };
          window.__mockFireSwimlaneUpdatedByAgent(swimlanes[0].id, 'Renamed By Agent', project);
        }",
        PROJECT_B,
    );
    // The first column has no longer the name that `switch_to` waits for.
    row_of(&page, BETA).click();
    expect(&page.locator(r#"[data-swimlane-name="Renamed By Agent"]"#)).to_be_visible();
}

fn backlog_elsewhere() {
    let page = see_both_projects();
    add_backlog_item(&page, "Pushed To Beta");
    push_backlog_changed(&page, PROJECT_B);
    switch_to(&page, BETA);
    expect(&backlog_tab(&page)).to_contain_text("1");
    backlog_tab(&page).click();
    expect(&page.get_by_test_id("backlog-task-row")).to_contain_text("Pushed To Beta");
}

fn label_colors() {
    let page = see_both_projects();
    retitle(&page, TASK_B, "Beta Read Again");
    page.evaluate("() => { window.__mockFireLabelColorsChanged(); }");
    switch_to(&page, BETA);
    expect(&card(&page, "Beta Read Again")).to_be_visible();
}

fn stays_warm() {
    let page = see_both_projects();
    retitle(&page, TASK_A, "Alpha After Push");
    page.evaluate_with(
        "([task, project]) => { window.__mockFireTaskCreatedByAgent(task, 'Alpha After Push', 'To Do', project); }",
        [TASK_A, PROJECT_A],
    );
    expect(&card(&page, "Alpha After Push")).to_be_visible();

    // Nobody told the page of this one. A board that reads again on the way back would show it.
    retitle(&page, TASK_A, "Alpha Read Again");
    switch_to(&page, BETA);
    switch_to(&page, ALPHA);
    card(&page, "Alpha After Push").click();
    expect(&page.get_by_test_id("task-detail-dialog")).to_be_visible();
    expect(&card(&page, "Alpha After Push")).to_be_visible();
    expect(&card(&page, "Alpha Read Again")).to_have_count(0);
}

fn typed_name_stays() {
    let page = open(&Open::default(), &[SEED]);
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .get_by_text_exactly("Planning")
        .click();
    let manager = page.get_by_test_id("board-manager-dialog");
    let name = manager.get_by_test_id("board-manager-name");
    expect(&name).to_have_value("Planning");
    name.fill("Typed by hand");

    page.evaluate_with(
        "(project) => {
          const { swimlanes } = window.__seed;
          const rename = (from, to) => {
            const index = swimlanes.findIndex((lane) => lane.name === from);
            swimlanes[index] = { ...swimlanes[index], name: to };
            window.__mockFireSwimlaneUpdatedByAgent(swimlanes[index].id, to, project);
          };
          rename('Planning', 'Planned By Agent');
          rename('Executing', 'Built By Agent');
        }",
        PROJECT_A,
    );

    // The column nobody typed in shows that the change has come to the dialog.
    let other =
        manager.locator(r#"[data-testid="board-manager-tab"][data-tab-name="Built By Agent"]"#);
    expect(&other).to_be_visible();
    expect(&page.locator(r#"[data-swimlane-name="Planned By Agent"]"#)).to_be_attached();
    expect(&name).to_have_value("Typed by hand");
}

fn shortcuts_stay_apart() {
    // A narrow task window folds the buttons of the shortcuts into its menu.
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open(&how, &[SEED, SHORTCUTS]);
    let alpha_pill = page.get_by_test_id("shortcut-pill-alpha-shortcut");
    let beta_pill = page.get_by_test_id("shortcut-pill-beta-shortcut");
    // Without a task window nothing on the page shows the shortcuts, so the store says when a project has its own.
    let held = || {
        page.evaluate(
            "() => window.__zustandStores.board.getState().shortcuts.map((shortcut) => shortcut.label)",
        )
    };

    poll(held).to_be(json!(["Alpha Shortcut"]));
    switch_to(&page, BETA);
    poll(held).to_be(json!(["Beta Shortcut"]));

    // The first way back reads the whole board again, because the first visit to Beta wrote settings. It keeps Alpha's shortcuts for
    // the round after it, which restores them.
    switch_to(&page, ALPHA);
    poll(held).to_be(json!(["Alpha Shortcut"]));
    switch_to(&page, BETA);
    poll(held).to_be(json!(["Beta Shortcut"]));

    // The second way back reads the shortcuts again. Until that answer comes, Alpha shows the ones it had.
    page.evaluate("() => { window.__holdShortcuts = true; }");
    switch_to(&page, ALPHA);
    let waiting = || page.read::<usize>("() => window.__releaseShortcuts?.length ?? 0", ());
    poll(waiting).until(|count| *count > 0);
    card(&page, ALPHA_TITLE).click();
    expect(&page.get_by_test_id("task-detail-dialog")).to_be_visible();
    expect(&page.get_by_test_id("task-detail-close")).to_be_visible();
    expect(&alpha_pill).to_be_visible();
    expect(&beta_pill).to_have_count(0);

    page.evaluate(
        "() => {
          window.__holdShortcuts = false;
          window.__releaseShortcuts.forEach((release) => release());
        }",
    );
    settle_frames(&page, 2);
    expect(&alpha_pill).to_be_visible();
    expect(&beta_pill).to_have_count(0);
}

fn created_here() {
    let page = open(&Open::default(), &[SEED]);
    let lane = page.locator(r#"[data-swimlane-name="To Do"]"#);
    let title = lane.get_by_text("Agent Created To Do Card");
    expect(&title).to_have_count(0);

    let task: String = page.read(
        "async (project) => {
          const created = await window.electronAPI.tasks.create({
            title: 'Agent Created To Do Card', description: '', swimlane_id: 'inv-lane-0',
          });
          window.__mockFireTaskCreatedByAgent(created.id, created.title, 'To Do', project);
          return created.id;
        }",
        PROJECT_A,
    );
    expect(&title).to_be_visible();
    expect(&lane.locator(&format!(r#"[data-task-id="{task}"]"#))).to_be_visible();
}

#[track_caller]
fn expect_no_notice(page: &Page) {
    assert_eq!(toast_count_right_now(page, ""), 0, "a notice came");
}

/// The push is for the open project: the card changes, and nothing is announced.
#[track_caller]
fn reloads_quietly(name: &str) {
    let page = see_both_projects();
    retitle(&page, TASK_A, "Alpha Moved On");
    push(&page, name, PROJECT_A);
    expect(&card(&page, "Alpha Moved On")).to_be_visible();
    expect_no_notice(&page);
}

/// The push is for the other project: this board is not read again, that one is, and nothing is announced.
#[track_caller]
fn invalidates_quietly(name: &str) {
    let page = see_both_projects();
    retitle(&page, TASK_A, "Alpha Read Again");
    retitle(&page, TASK_B, "Beta Moved On");
    push(&page, name, PROJECT_B);

    // The backlog has a wait of its own, as long as the board's and begun later. When its item shows, a board that was wrongly read
    // again would show too.
    add_backlog_item(&page, "Later Than The Board");
    push_backlog_changed(&page, PROJECT_A);
    expect(&backlog_tab(&page)).to_contain_text("1");
    expect(&card(&page, ALPHA_TITLE)).to_be_visible();
    expect(&card(&page, "Alpha Read Again")).to_have_count(0);
    expect_no_notice(&page);

    switch_to(&page, BETA);
    expect(&card(&page, "Beta Moved On")).to_be_visible();
    expect_no_notice(&page);
}

fn resync_here() {
    reloads_quietly(RESYNC);
}

fn resync_elsewhere() {
    invalidates_quietly(RESYNC);
}

fn link_here() {
    reloads_quietly(LINK_CHANGED);
}

/// The core looks at all links at once, and sends one push for each task it changed.
fn burst_of_links() {
    let page = see_both_projects();
    page.evaluate("() => { window.__resetIpcCallCounts(); }");
    retitle(&page, TASK_A, "Alpha After Burst");
    page.evaluate_with(
        "(project) => {
          for (let push = 0; push < 6; push += 1) window.__mockFireTaskPrLinkChanged(project);
        }",
        PROJECT_A,
    );
    expect(&card(&page, "Alpha After Burst")).to_be_visible();

    // One more push. When its title shows, whatever the six still had to read has been read.
    retitle(&page, TASK_A, "Alpha After One More");
    push(&page, LINK_CHANGED, PROJECT_A);
    expect(&card(&page, "Alpha After One More")).to_be_visible();

    let reads = page.evaluate("() => window.__getIpcCallCounts()['tasks.list']");
    assert_eq!(
        reads, 2,
        "one read for the six pushes and one for the last, where one for each would make seven"
    );
    expect_no_notice(&page);
}

fn link_elsewhere() {
    invalidates_quietly(LINK_CHANGED);
}

fn phone_here() {
    reloads_quietly(MOVED_BY_PHONE);
}

fn phone_elsewhere() {
    invalidates_quietly(MOVED_BY_PHONE);
}
