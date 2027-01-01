//! Ctrl+S in the form of a task is its Save button, and closing with unsaved edits asks first. Without these typed text is lost, an edit is
//! saved twice or while its branch name is wrong, or the key saves the form below the dialog that the user is in.
use serde_json::{Value, json};

use crate::board::{let_any_close_finish, wait_for_sessions};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::monitor_writes::{self, Task, open_monitor, session_id_of};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Task detail Ctrl+S > a To Do task saves and its window closes, like the Save button",
        saves_and_closes,
    ),
    (
        "Task detail Ctrl+S > a label typed without Enter is saved, because the press blurs the field first as a click on Save does",
        half_typed_label,
    ),
    (
        "Task detail Ctrl+S > a running task saves and returns to its terminal; the window stays open",
        running_task_stays_open,
    ),
    (
        "Task detail Ctrl+S > view mode leaves Ctrl+S alone; the edit form consumes it",
        only_the_form_takes_the_key,
    ),
    (
        "Task detail Ctrl+S > an invalid branch name refuses the save, as the disabled Save button does",
        wrong_branch_name,
    ),
    (
        "Unsaved-edits close prompt > offers Save, Discard and Keep editing; a plain Enter saves and closes",
        enter_saves,
    ),
    (
        "Unsaved-edits close prompt > Enter on a focused Discard discards, since Enter follows the focused button",
        enter_on_discard,
    ),
    (
        "Unsaved-edits close prompt > Keep editing returns focus to the field the user was typing in",
        keep_editing_gives_the_focus_back,
    ),
    (
        "Unsaved-edits close prompt > a running task's Save closes the window too, because the user asked to close",
        save_of_the_question_closes_a_running_task,
    ),
    (
        "Ctrl+S with the Board Manager over the edit form > the key saves the Board Manager, and the task edit stays unsaved",
        board_manager_on_top,
    ),
    (
        "Ctrl+S with the Board Manager over the edit form > the Agent Monitor's task window yields the key to the Board Manager too",
        board_manager_over_the_monitor,
    ),
    (
        "Ctrl+S yields to the window's own overlays > the unsaved-edits prompt keeps the key, so a stray press neither saves nor closes",
        key_in_the_question,
    ),
    (
        "Ctrl+S yields to the window's own overlays > the delete confirm keeps the key, so a stray press cannot save under it",
        key_in_the_delete_question,
    ),
    (
        "Ctrl+S yields to the window's own overlays > a picture at full size keeps the key, so a stray press cannot save under it",
        key_over_a_picture,
    ),
    (
        "Unsaved-edits close prompt, further cases > a branch-name error leaves Discard as the only way out, and Keep editing returns to the form",
        no_save_with_a_wrong_branch_name,
    ),
    (
        "Unsaved-edits close prompt, further cases > the prompt's Save still closes the window when it has to go through the Enable worktree confirm",
        save_that_enables_a_worktree,
    ),
    (
        "Unsaved-edits close prompt, further cases > the prompt's Save does nothing while an earlier save is in flight, and closes the window once it lands",
        save_during_a_save,
    ),
    (
        "Ctrl+S save guards > a repeated keydown from a held key is ignored, while the first press saves",
        held_key,
    ),
    (
        "Ctrl+S save guards > a save the main process refuses toasts and leaves the form open with the edit",
        refused_save,
    ),
]);

const TITLE: &str = "The task to save";
const EDITED: &str = "The task to save (edited)";
const WRONG_BRANCH: &str = "..bad-branch";

/// A task that waits in To Do. Its window opens on the form.
fn in_to_do() -> OneAgent {
    OneAgent {
        without_session: true,
        task: json!({ "title": TITLE, "run_mode": "column_settings", "use_worktree": null }),
        ..OneAgent::default()
    }
}

/// A task whose agent runs. Its window opens on the terminal.
fn running() -> OneAgent {
    OneAgent {
        lane: Some("Executing"),
        task: json!({
            "title": TITLE,
            "run_mode": "column_settings",
            "worktree_path": "/mock/worktrees/save",
            "branch_name": "feature/save",
            "base_branch": "main",
            "use_worktree": null,
        }),
        ..OneAgent::default()
    }
}

/// A task that was paused before it had a worktree. It is set to the project's folder, so that choosing a worktree is a change.
fn paused() -> OneAgent {
    OneAgent {
        lane: Some("Executing"),
        task: json!({
            "title": TITLE, "run_mode": "column_settings", "session_id": null, "use_worktree": 0,
        }),
        session: json!({ "id": SESSION, "status": "suspended" }),
        ..OneAgent::default()
    }
}

/// The window of a task.
struct Window {
    page: Page,
    task: &'static str,
    dialog: Locator,
    /// The form. It goes when the window shows the task instead.
    form: Locator,
    title: Locator,
    branch: Locator,
    branch_error: Locator,
}

impl Window {
    #[track_caller]
    fn open(app: &OneAgent) -> Self {
        let page = app.launch();
        wait_for_sessions(&page);
        let lane = app.lane.unwrap_or("To Do");
        page.locator(&format!(r#"[data-swimlane-name="{lane}"]"#))
            .locator(&format!("text={TITLE}"))
            .first()
            .click();
        let dialog = page.get_by_test_id("task-detail-dialog");
        Self::of(page, TASK, dialog)
    }

    #[track_caller]
    fn of(page: Page, task: &'static str, dialog: Locator) -> Self {
        dialog.wait_visible(5_000);
        Self {
            page,
            task,
            form: dialog.get_by_test_id("task-detail-edit-scroll"),
            title: dialog.locator(r#"input[placeholder="Task title"]"#),
            branch: dialog.get_by_test_id("custom-branch-name-input"),
            branch_error: dialog.locator("text=Invalid git branch name"),
            dialog,
        }
    }

    /// The window of a task with a session, on its form.
    #[track_caller]
    fn open_form(app: &OneAgent) -> Self {
        let window = Self::open(app);
        window.enter_form();
        window
    }

    #[track_caller]
    fn enter_form(&self) {
        self.dialog.locator(r#"[aria-label="Actions"]"#).click();
        // The columns behind the menu have buttons with this word too.
        self.page
            .locator(r#"[role="menu"]"#)
            .locator("text=Edit")
            .click();
        expect(&self.form).to_be_visible();
    }

    #[track_caller]
    fn press_save(&self) {
        self.page.press("Control+S");
    }

    /// Closes the window while it has edits, and gives back the question that comes.
    #[track_caller]
    fn ask_to_close(&self) -> Locator {
        self.page.press("Escape");
        let question = self.page.get_by_test_id("task-detail-unsaved-confirm");
        expect(&question).to_be_visible();
        question
    }

    /// A question that has no test id of its own.
    fn question(&self, title: &str) -> Locator {
        let title = self.page.locator("h3").having_text(pattern(title, ""));
        self.page.locator("[data-base-dialog]").having(&title)
    }

    /// The task as the core has it.
    #[track_caller]
    fn stored(&self) -> Value {
        self.page.evaluate_with(
            "async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)",
            self.task,
        )
    }

    /// How often the page has saved. A save reaches the core within the key press or the click that starts it, so this is right at once.
    #[track_caller]
    fn saves(&self) -> Value {
        self.page
            .evaluate("() => window.__mockTaskUpdateCallCount ?? 0")
    }

    #[track_caller]
    fn expect_closed(&self) {
        expect(&self.dialog).timeout(8_000).to_be_hidden();
    }

    #[track_caller]
    fn expect_saved(&self) {
        poll(|| self.stored()["title"].clone()).to_be(EDITED);
    }

    #[track_caller]
    fn assert_not_saved(&self) {
        assert_eq!(self.stored()["title"], TITLE);
    }

    /// Ctrl+S saves the edit and closes the window. After a press that did nothing it shows that something had kept the key.
    #[track_caller]
    fn expect_key_saves_and_closes(&self) {
        self.press_save();
        self.expect_closed();
        self.expect_saved();
    }

    /// Ctrl+S goes to the question that lies over the form, and neither saves nor closes.
    #[track_caller]
    fn expect_key_does_nothing_under(&self, question: &Locator) {
        self.press_save();
        assert_eq!(self.saves(), 0);
        let_any_close_finish(&self.page);
        expect(question).to_be_visible();
        expect(&self.dialog).to_be_visible();
        self.assert_not_saved();
    }
}

fn save_button(parent: &Locator) -> Locator {
    parent.locator("button").having_text(pattern("^Save$", ""))
}

fn keep_editing_button(question: &Locator) -> Locator {
    question.locator("button").having_text("Keep editing")
}

fn discard_button(question: &Locator) -> Locator {
    question.get_by_test_id("task-detail-unsaved-discard")
}

/// Sends Ctrl+S as an event, and says whether the app left it to the browser. A real press does not tell that.
#[track_caller]
fn is_key_left_alone(target: &Locator, is_repeat: bool) -> Value {
    target.evaluate_with(
        "(element, repeat) => element.dispatchEvent(new KeyboardEvent('keydown', {
          key: 's', code: 'KeyS', ctrlKey: true, repeat, bubbles: true, cancelable: true,
        }))",
        is_repeat,
    )
}

/// Renames a column in the Board Manager, which is open over the form, and saves that with the key.
#[track_caller]
fn save_the_board_manager(page: &Page) {
    let manager = page.get_by_test_id("board-manager-dialog");
    expect(&manager).to_be_visible();
    manager
        .get_by_test_id("board-manager-tab")
        .having_text("Planning")
        .click();
    manager
        .get_by_test_id("board-manager-name")
        .fill("Planning Saved");
    page.press("Control+S");

    let columns = || {
        page.read::<Vec<String>>(
            "() => window.__zustandStores.board.getState().swimlanes.map((lane) => lane.name)",
            (),
        )
    };
    poll(columns)
        .timeout(8_000)
        .until(|names| names.iter().any(|name| name == "Planning Saved"));
}

fn saves_and_closes() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    window.expect_key_saves_and_closes();
}

fn half_typed_label() {
    let window = Window::open(&in_to_do());
    // The field takes a label over when it loses the focus, and here it still has it.
    window
        .dialog
        .get_by_test_id("task-labels")
        .fill("hotkey-label");
    window.press_save();
    window.expect_closed();
    poll(|| window.stored()["labels"].clone()).to_be(json!(["hotkey-label"]));
}

fn running_task_stays_open() {
    let window = Window::open_form(&running());
    window.title.fill(EDITED);
    window.press_save();
    expect(&window.form).timeout(8_000).to_be_hidden();
    expect(&window.dialog).to_be_visible();
    window.expect_saved();

    window.page.press("Control+Shift+W");
    window.expect_closed();
}

fn only_the_form_takes_the_key() {
    let window = Window::open(&running());
    expect(&window.dialog.locator(r#"[aria-label="Actions"]"#))
        .timeout(8_000)
        .to_be_visible();
    assert_eq!(is_key_left_alone(&window.dialog, false), true);

    // The form takes the very same event, so it was the terminal's view that left it alone.
    window.enter_form();
    assert_eq!(is_key_left_alone(&window.title, false), false);
    expect(&window.form).timeout(8_000).to_be_hidden();

    window.page.press("Control+Shift+W");
    window.expect_closed();
}

fn wrong_branch_name() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    window.branch.fill(WRONG_BRANCH);
    expect(&window.branch_error).to_be_visible();
    window.press_save();
    let_any_close_finish(&window.page);
    expect(&window.form).to_be_visible();
    window.assert_not_saved();

    window.branch.fill("");
    expect(&window.branch_error).to_be_hidden();
    window.expect_key_saves_and_closes();
}

fn enter_saves() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    let question = window.ask_to_close();
    expect(&question.locator("h3")).to_have_text("Save changes before closing?");
    expect(&keep_editing_button(&question)).to_be_visible();
    expect(&discard_button(&question)).to_be_visible();
    expect(&save_button(&question)).to_be_focused();

    window.page.press("Enter");
    window.expect_closed();
    window.expect_saved();
}

fn enter_on_discard() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    let question = window.ask_to_close();
    // Save has the focus at first, and Discard is right before it.
    window.page.press("Shift+Tab");
    expect(&discard_button(&question)).to_be_focused();
    window.page.press("Enter");
    window.expect_closed();
    window.assert_not_saved();
}

fn keep_editing_gives_the_focus_back() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    expect(&window.title).to_be_focused();

    let question = window.ask_to_close();
    keep_editing_button(&question).click();
    expect(&question).to_be_hidden();
    expect(&window.title).to_be_focused();
    expect(&window.title).to_have_value(EDITED);

    discard_button(&window.ask_to_close()).click();
    window.expect_closed();
}

/// Ctrl+S goes back to the terminal here. Whoever answers the question wants the window gone.
fn save_of_the_question_closes_a_running_task() {
    let window = Window::open_form(&running());
    window.title.fill(EDITED);
    save_button(&window.ask_to_close()).click();
    window.expect_closed();
    window.expect_saved();
}

fn board_manager_on_top() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    window.dialog.get_by_test_id("task-profile-edit").click();
    save_the_board_manager(&window.page);
    window.assert_not_saved();
    expect(&window.title).to_have_value(EDITED);
}

/// The monitor shows the same window in a place of its own, which has to know of the Board Manager too.
fn board_manager_over_the_monitor() {
    let task = Task {
        id: "task-in-the-monitor",
        display_id: 71,
        title: TITLE,
        lane: "Executing",
        session: true,
        session_status: Some("suspended"),
        ..Task::default()
    };
    let id = task.id;
    let page = monitor_writes::launch(&[task], false, "");
    open_monitor(&page);
    page.get_by_test_id("monitor-page")
        .locator(&format!(r#"[data-session-id="{}"]"#, session_id_of(id)))
        .get_by_test_id("monitor-card-title")
        .click();
    let dialog = page
        .locator("#monitor-detail-layer-root")
        .get_by_test_id("task-detail-dialog");
    let window = Window::of(page, id, dialog);
    window.enter_form();
    window.title.fill(EDITED);
    // The way to the Board Manager is there only for a task that takes the settings of its column.
    window
        .dialog
        .get_by_test_id("task-run-mode-profile")
        .click();
    window.dialog.get_by_test_id("task-profile-edit").click();
    save_the_board_manager(&window.page);
    window.assert_not_saved();
}

fn key_in_the_question() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    let question = window.ask_to_close();
    window.expect_key_does_nothing_under(&question);

    keep_editing_button(&question).click();
    expect(&question).to_be_hidden();
    window.expect_key_saves_and_closes();
}

fn key_in_the_delete_question() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    window
        .dialog
        .locator("button")
        .having_text(pattern("^Delete$", ""))
        .click();
    let question = window.question("^Delete task$");
    expect(&question).to_be_visible();
    window.expect_key_does_nothing_under(&question);

    question
        .get_by_role(&Role::exactly("button", "Cancel"))
        .click();
    expect(&question).to_be_hidden();
    window.expect_key_saves_and_closes();
}

fn key_over_a_picture() {
    let window = Window::open(&in_to_do());
    window
        .dialog
        .get_by_test_id("task-description")
        .evaluate(
            "(field) => {
              const base64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
              const bytes = Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0));
              const clipboardData = new DataTransfer();
              clipboardData.items.add(new File([bytes], 'shot.png', { type: 'image/png' }));
              field.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
            }",
        );
    window.dialog.get_by_test_id("attachment-open").click();
    let picture = window.page.get_by_test_id("attachment-preview-overlay");
    expect(&picture).to_be_visible();
    window.title.fill(EDITED);
    window.expect_key_does_nothing_under(&picture);

    window.page.press("Escape");
    expect(&picture).to_be_hidden();
    window.expect_key_saves_and_closes();
}

fn no_save_with_a_wrong_branch_name() {
    let window = Window::open(&in_to_do());
    window.branch.fill(WRONG_BRANCH);
    expect(&window.branch_error).to_be_visible();
    window.title.fill(EDITED);

    // The form cannot save, so the question offers no Save that would do nothing.
    let question = window.ask_to_close();
    expect(&question.locator("h3")).to_have_text("Discard unsaved changes?");
    let discard = question
        .locator("button")
        .having_text(pattern("^Discard$", ""));
    expect(&discard).to_be_visible();
    expect(&keep_editing_button(&question)).to_be_visible();
    expect(&save_button(&question)).to_have_count(0);
    expect(&discard_button(&question)).to_have_count(0);

    keep_editing_button(&question).click();
    expect(&question).to_be_hidden();
    let_any_close_finish(&window.page);
    expect(&window.form).to_be_visible();
    expect(&window.title).to_have_value(EDITED);
    expect(&window.branch).to_have_value(WRONG_BRANCH);
    window.assert_not_saved();
}

/// This save asks a question of its own. The window still has to close after it, and not go back to the terminal.
fn save_that_enables_a_worktree() {
    let window = Window::open_form(&paused());
    window
        .dialog
        .get_by_test_id("worktree-option-worktree")
        .click();
    window.title.fill(EDITED);
    save_button(&window.ask_to_close()).click();

    let question = window.question(r"^Enable worktree\?$");
    expect(&question).to_be_visible();
    window.assert_not_saved();
    question
        .get_by_role(&Role::exactly("button", "Enable"))
        .click();
    window.expect_closed();
    window.expect_saved();
    let stored = window.stored();
    let worktree = stored["worktree_path"].as_str().unwrap_or_default();
    assert!(!worktree.is_empty(), "the task got no worktree: {stored}");
}

fn save_during_a_save() {
    let window = Window::open_form(&running());
    window.title.fill(EDITED);
    // The core does not answer the next save until the test says so.
    window
        .page
        .evaluate("() => { window.__mockTaskUpdateDeferred = true; }");
    window.press_save();
    expect(&save_button(&window.dialog)).to_be_disabled();
    assert_eq!(window.saves(), 1);

    // A second save would be dropped, and the wish to close with it. So the question stays for another try.
    let question = window.ask_to_close();
    save_button(&question).click();
    let_any_close_finish(&window.page);
    expect(&question).to_be_visible();
    assert_eq!(window.saves(), 1);

    window
        .page
        .evaluate("() => { window.__mockTaskUpdateResolve?.(); }");
    expect(&window.form).timeout(8_000).to_be_hidden();
    window.expect_saved();
    expect(&question).to_be_visible();
    save_button(&question).click();
    window.expect_closed();
}

fn held_key() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    // The app takes the repeated key, or the browser would open its own way to save a page. It saves nothing.
    assert_eq!(is_key_left_alone(&window.title, true), false);
    assert_eq!(window.saves(), 0);
    let_any_close_finish(&window.page);
    expect(&window.dialog).to_be_visible();
    expect(&window.title).to_have_value(EDITED);
    window.assert_not_saved();

    assert_eq!(is_key_left_alone(&window.title, false), false);
    window.expect_closed();
    window.expect_saved();
    assert_eq!(window.saves(), 1);
}

fn refused_save() {
    let window = Window::open(&in_to_do());
    window.title.fill(EDITED);
    window.page.evaluate(
        "() => {
          const { tasks } = window.electronAPI;
          window.__realUpdate = tasks.update;
          tasks.update = async () => { throw new Error('Mock task write failure'); };
        }",
    );
    window.press_save();
    let words = window
        .page
        .get_by_test_id("toast-title")
        .having_text("Couldn't save task");
    let toast = window.page.get_by_test_id("toast").having(&words);
    expect(&toast).to_be_visible();
    expect(&window.form).to_be_visible();
    expect(&window.title).to_have_value(EDITED);
    window.assert_not_saved();

    window
        .page
        .evaluate("() => { window.electronAPI.tasks.update = window.__realUpdate; }");
    window.expect_key_saves_and_closes();
}
