//! Ctrl+S in a dialog does what its Save, Create or Done button does. While that button is off, the key does nothing, and the browser
//! does not get it either. Only what lies on top takes it, so a dialog below another one is not saved.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id, settle_frames};
use crate::board::create_task;
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "A description over the limit > keeps the task from being created until it fits, and the key with it",
        too_long,
    ),
    (
        "New Task > Ctrl+S creates the task, keeping a label typed without Enter",
        creates_with_a_label,
    ),
    (
        "New Task > with an empty title the key is consumed and creates nothing",
        without_a_title,
    ),
    (
        "New Task > the discard confirm on top keeps the key, so a press neither creates nor closes",
        below_a_question,
    ),
    (
        "New Task > Settings opened over the dialog keeps the key",
        below_the_settings,
    ),
    (
        "New Task > opened with Mod+N over a task edit form, it takes the key and the form stays unsaved",
        above_a_form,
    ),
    (
        "New Task > with an empty title the press puts the caret back in the title and creates nothing",
        back_to_the_title,
    ),
    (
        "New Task > with the attachment preview open the key is consumed and does not submit",
        below_a_picture,
    ),
    (
        "New Task > with an invalid branch name the key is consumed and does not submit",
        wrong_branch_name,
    ),
    (
        "New Task > a held key is consumed and does not submit; the next press does",
        held_key,
    ),
    (
        "New Backlog Task > Ctrl+S creates the item",
        creates_in_the_backlog,
    ),
    (
        "New Backlog Task > with Create disabled (empty title) the key is consumed and creates nothing",
        backlog_without_a_title,
    ),
    (
        "New Backlog Task > with the attachment preview open the key is consumed and does not submit",
        backlog_below_a_picture,
    ),
    (
        "Column Manager > clean, the key is consumed and neither saves nor closes; with an edit it saves",
        columns,
    ),
    (
        "Column Manager > a second press while the save is out creates a new column once",
        pressed_twice,
    ),
    (
        "Column Manager sub-dialogs > in Edit automation, Ctrl+S applies Done and leaves the board unsaved; the next press saves it",
        automation_above_columns,
    ),
    (
        "Column Manager sub-dialogs > in the profile name dialog, Ctrl+S creates; a duplicate name refuses it",
        profile_name,
    ),
    (
        "Column Manager sub-dialogs > a dialog already closing ignores the key, so Escape then Ctrl+S does not create",
        closing_dialog,
    ),
    (
        "Workflow agent prompt editor > Ctrl+S saves the prompt and closes the editor, leaving Settings open",
        prompt_above_settings,
    ),
    (
        "Workflow agent prompt editor > opened over Settings over New Task, the editor saves and New Task does not submit",
        prompt_above_all,
    ),
    (
        "Connect Asana > Ctrl+S connects, as the Connect button does",
        connects,
    ),
    (
        "Connect Asana > with no token the key is consumed and does not try to connect",
        without_a_token,
    ),
]);

/// What a dialog may take to save and close.
const SAVE: u64 = 8_000;
/// Made up, in the form that Asana's tokens have.
const TOKEN: &str = "1/12345678901234:abcdefghijklmnopqrstuvwxyz1234567890";

struct App {
    page: Page,
}

/// The window of a new task.
struct NewTask {
    dialog: Locator,
    title: Locator,
}

/// Sends Ctrl+S to an element, and says whether the page kept it from the browser. The real key would not tell that. `more` goes over
/// the usual fields of the event.
#[track_caller]
fn is_taken(target: &Locator, more: &Value) -> bool {
    let is_left = target.evaluate_with(
        "(element, more) => element.dispatchEvent(new KeyboardEvent('keydown', {
          key: 's', code: 'KeyS', ctrlKey: true, bubbles: true, cancelable: true, ...more,
        }))",
        more,
    );
    is_left == false
}

fn has(titles: &[String], wanted: &str) -> bool {
    titles.iter().any(|title| title == wanted)
}

/// Pastes a picture of one pixel into a description.
#[track_caller]
fn paste_picture(text: &Locator) {
    text.evaluate(
        "(field) => {
          const base64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
          const bytes = Uint8Array.from(atob(base64), (letter) => letter.charCodeAt(0));
          const clipboardData = new DataTransfer();
          clipboardData.items.add(new File([bytes], 'shot.png', { type: 'image/png' }));
          field.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }));
        }",
    );
}

impl App {
    #[track_caller]
    fn open() -> Self {
        let page = launch_page();
        create_project(&page, &format!("dialog-save-{}", run_id()));
        Self { page }
    }

    fn at(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    /// The titles of the tasks that the core has.
    #[track_caller]
    fn stored(&self) -> Vec<String> {
        self.page.read(
            "async () => (await window.electronAPI.tasks.list()).map((task) => task.title)",
            (),
        )
    }

    #[track_caller]
    fn stored_in_backlog(&self) -> Vec<String> {
        self.page.read(
            "async () => (await window.electronAPI.backlog.list()).map((item) => item.title)",
            (),
        )
    }

    /// Counts from now on how often a form is asked to save. That happens during the press. What it makes comes later, so a look at the
    /// stored tasks alone would be too early to see a wrong one.
    #[track_caller]
    fn count_submits(&self) {
        self.page.evaluate(
            "() => {
              window.__submits = 0;
              document.addEventListener('submit', () => { window.__submits += 1; }, true);
            }",
        );
    }

    #[track_caller]
    fn submits(&self) -> Value {
        self.page.evaluate("() => window.__submits")
    }

    /// Presses the key, and the dialog saves and closes.
    #[track_caller]
    fn save_and_close(&self, dialog: &Locator, limit: u64) {
        self.page.press("Control+S");
        expect(dialog).timeout(limit).to_be_hidden();
    }

    #[track_caller]
    fn open_new_task(&self) -> NewTask {
        self.page
            .locator(r#"[data-swimlane-name="To Do"]"#)
            .locator("text=Add task")
            .click();
        let task = self.new_task();
        expect(&task.title).to_be_visible();
        task
    }

    fn new_task(&self) -> NewTask {
        let dialog = self.at("new-task-dialog");
        let title = dialog.locator(r#"input[placeholder="Task title"]"#);
        NewTask { dialog, title }
    }

    /// Opens the settings from the window of a new task.
    #[track_caller]
    fn open_settings_above(&self, task: &NewTask) -> Locator {
        task.dialog.get_by_test_id("task-advanced-toggle").click();
        task.dialog.get_by_test_id("task-agent-edit").click();
        let settings = self.at("settings-panel");
        expect(&settings).to_be_visible();
        settings
    }

    #[track_caller]
    fn open_new_backlog_task(&self) -> NewTask {
        self.at("view-toggle-backlog").click();
        expect(&self.at("backlog-view")).to_be_visible();
        self.at("new-backlog-task-btn").click();
        let dialog = self.at("new-backlog-task-dialog");
        expect(&dialog).to_be_visible();
        NewTask {
            dialog,
            title: self.at("backlog-task-title"),
        }
    }

    /// Opens the picture that was pasted into a new task.
    #[track_caller]
    fn open_picture(&self, dialog: &Locator) -> Locator {
        let chips = dialog.get_by_test_id("attachment-chip");
        expect(&chips).to_have_count(1);
        chips.get_by_test_id("attachment-open").click();
        let picture = self.at("attachment-preview-overlay");
        expect(&picture).to_be_visible();
        picture
    }

    /// The key does nothing while the picture is open, and saves after it.
    #[track_caller]
    fn expect_picture_keeps_the_key(&self, dialog: &Locator) {
        let picture = self.open_picture(dialog);
        self.count_submits();
        assert!(is_taken(&picture, &json!({})));
        assert_eq!(self.submits(), 0);

        picture.click_with(Click {
            position: Some((5.0, 5.0)),
            ..Click::default()
        });
        expect(&picture).to_be_hidden();
        self.save_and_close(dialog, SAVE);
    }

    /// Opens the window for the columns. A click on the head of a column does it.
    #[track_caller]
    fn open_columns(&self) -> Locator {
        self.page
            .locator(r#"[data-swimlane-name="Executing"]"#)
            .locator("text=Executing")
            .click();
        let columns = self.at("board-manager-dialog");
        expect(&columns).to_be_visible();
        columns
    }

    /// Starts a new profile with this name, and gives back the field for it.
    #[track_caller]
    fn name_profile(&self, name: &str) -> Locator {
        self.at("board-manager-dialog")
            .get_by_test_id("board-manager-profile-new")
            .click();
        let field = self.at("profile-name-input");
        field.fill(name);
        field
    }

    /// The automations that the core has for Executing.
    #[track_caller]
    fn stored_automations(&self) -> Value {
        self.page.evaluate(
            "async () => {
              const lanes = await window.electronAPI.swimlanes.list();
              const lane = lanes.find((one) => one.name === 'Executing');
              const automations = await window.electronAPI.automations.list();
              return automations.filter((one) => one.swimlane_id === lane?.id).map((one) => one.name);
            }",
        )
    }

    /// Opens the large field for the words of the workflow agent, from the open settings.
    #[track_caller]
    fn open_prompt(&self) -> Locator {
        // The bar at the left has a button of this name too.
        self.at("settings-panel")
            .get_by_role(&Role::exactly("button", "Workflows"))
            .click();
        self.at("workflow-agent-prompt-expand").click();
        let prompt = self.at("workflow-agent-prompt-dialog");
        expect(&prompt).to_be_visible();
        prompt
    }

    #[track_caller]
    fn stored_prompt(&self) -> Value {
        self.page.evaluate(
            "async () => (await window.electronAPI.config.getGlobal()).workflows?.agentPrompt ?? null",
        )
    }

    #[track_caller]
    fn open_asana(&self) -> Locator {
        self.at("view-toggle-backlog").click();
        self.at("import-sources-btn").first().click();
        self.at("add-import-source-btn").first().click();
        self.page
            .get_by_role(&Role::named("button", pattern("Asana", "")))
            .click();
        let dialog = self.at("asana-setup-dialog");
        expect(&dialog).to_be_visible();
        dialog
    }
}

fn too_long() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_task();
    title.fill("Too Long To Start");
    // A longer one does not fit into the command that starts an agent.
    let text = dialog.get_by_test_id("task-description");
    let warning = dialog.get_by_test_id("task-description-over-limit");
    let create = dialog.get_by_role(&Role::named("button", "Create"));

    text.fill(&"x".repeat(27_502));
    expect(&warning).to_have_text("2 characters over the limit");
    expect(&create).to_be_disabled();
    is_taken(&title, &json!({}));
    assert_eq!(app.stored(), [""; 0]);

    text.fill(&"x".repeat(27_500));
    expect(&warning).to_have_count(0);
    expect(&create).to_be_enabled();
}

fn creates_with_a_label() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_task();
    title.fill("Saved With The Key");
    // The field takes a label when the focus leaves it, and here the focus stays.
    dialog.get_by_test_id("task-labels").fill("hotkey-label");
    app.save_and_close(&dialog, SAVE);

    poll(|| app.stored()).until(|titles| has(titles, "Saved With The Key"));
    let labels = app.page.evaluate(
        "async () => {
          const tasks = await window.electronAPI.tasks.list();
          return tasks.find((task) => task.title === 'Saved With The Key')?.labels;
        }",
    );
    assert_eq!(labels, json!(["hotkey-label"]));
}

fn without_a_title() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_task();
    assert!(is_taken(&title, &json!({})));
    expect(&dialog).to_be_visible();
    assert_eq!(app.stored(), [""; 0]);
}

fn below_a_question() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_task();
    title.fill("Behind The Confirm");
    app.page.press("Escape");
    let keep = app.page.locator("button").having_text("Keep editing");
    expect(&keep).to_be_visible();
    app.count_submits();

    // The question has nothing to save, and the browser would save the page.
    assert!(is_taken(&keep, &json!({})));
    assert_eq!(app.submits(), 0);
    app.page.press("Control+S");
    assert_eq!(app.submits(), 0);
    assert_eq!(app.stored(), [""; 0]);
    expect(&keep).to_be_visible();
    expect(&dialog).to_be_visible();

    // Without the question the same key saves.
    keep.click();
    expect(&keep).to_be_hidden();
    app.save_and_close(&dialog, SAVE);
    poll(|| app.stored()).until(|titles| has(titles, "Behind The Confirm"));
}

fn below_the_settings() {
    let app = App::open();
    let task = app.open_new_task();
    task.title.fill("Behind Settings");
    let settings = app.open_settings_above(&task);
    app.count_submits();

    assert!(is_taken(&settings, &json!({})));
    assert_eq!(app.submits(), 0);
    app.page.press("Control+S");
    assert_eq!(app.submits(), 0);
    assert_eq!(app.stored(), [""; 0]);

    app.page.press("Escape");
    expect(&settings).to_be_hidden();
    expect(&task.title).to_have_value("Behind Settings");
    app.save_and_close(&task.dialog, SAVE);
    poll(|| app.stored()).until(|titles| has(titles, "Behind Settings"));
}

fn above_a_form() {
    let app = App::open();
    create_task(&app.page, "Open Edit Form", "");
    app.page
        .locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Open Edit Form")
        .first()
        .click();
    let window = app.at("task-detail-dialog");
    expect(&window).to_be_visible();
    let edited = window.locator(r#"input[placeholder="Task title"]"#);
    edited.fill("Open Edit Form (edited)");

    app.page.press("Control+N");
    let NewTask { dialog, title } = app.new_task();
    expect(&dialog).to_be_visible();
    title.fill("Created Over The Window");
    app.save_and_close(&dialog, SAVE);
    poll(|| app.stored()).until(|titles| has(titles, "Created Over The Window"));
    // The form below still has its change, and the core does not.
    assert!(has(&app.stored(), "Open Edit Form"));
    expect(&edited).to_have_value("Open Edit Form (edited)");
}

fn back_to_the_title() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_task();
    // The window opens with the focus in the title, so it has to leave first.
    let text = dialog.get_by_test_id("task-description");
    text.click();
    expect(&text).to_be_focused();
    app.count_submits();

    app.page.press("Control+S");
    expect(&title).to_be_focused();
    assert_eq!(app.submits(), 1);
    expect(&dialog).to_be_visible();
    assert_eq!(app.stored(), [""; 0]);
}

fn below_a_picture() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_task();
    title.fill("Behind The Preview");
    paste_picture(&dialog.get_by_test_id("task-description"));
    app.expect_picture_keeps_the_key(&dialog);
    poll(|| app.stored()).to_be(vec!["Behind The Preview"]);
}

fn wrong_branch_name() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_task();
    title.fill("Bad Branch");
    let branch = dialog.get_by_test_id("custom-branch-name-input");
    branch.fill("not a branch");
    let warning = dialog.get_by_text("Invalid git branch name");
    expect(&warning).to_be_visible();
    app.count_submits();

    // The form refuses such a name too, so only the count tells that the key was off.
    assert!(is_taken(&branch, &json!({})));
    assert_eq!(app.submits(), 0);
    expect(&branch).to_be_focused();

    branch.fill("feature/fine");
    expect(&warning).to_have_count(0);
    app.save_and_close(&dialog, SAVE);
    poll(|| app.stored()).to_be(vec!["Bad Branch"]);
}

fn held_key() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_task();
    title.fill("Held Key");
    app.count_submits();
    assert!(is_taken(&title, &json!({ "repeat": true })));
    assert_eq!(app.submits(), 0);
    expect(&title).to_be_focused();

    app.save_and_close(&dialog, SAVE);
    poll(|| app.stored()).to_be(vec!["Held Key"]);
}

fn creates_in_the_backlog() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_backlog_task();
    title.fill("Backlog Saved With The Key");
    app.save_and_close(&dialog, SAVE);
    poll(|| app.stored_in_backlog()).until(|titles| has(titles, "Backlog Saved With The Key"));
}

fn backlog_without_a_title() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_backlog_task();
    expect(&app.at("create-backlog-task-btn")).to_be_disabled();
    assert!(is_taken(&title, &json!({})));
    expect(&dialog).to_be_visible();
    assert_eq!(app.stored_in_backlog(), [""; 0]);
}

fn backlog_below_a_picture() {
    let app = App::open();
    let NewTask { dialog, title } = app.open_new_backlog_task();
    title.fill("Backlog Behind The Preview");
    paste_picture(&app.at("backlog-task-description"));
    app.expect_picture_keeps_the_key(&dialog);
    poll(|| app.stored_in_backlog()).to_be(vec!["Backlog Behind The Preview"]);
}

fn columns() {
    let app = App::open();
    let columns = app.open_columns();
    let save = columns.get_by_test_id("board-manager-save");
    expect(&save).to_be_disabled();
    // A save without a change would close the window at once.
    assert!(is_taken(&columns, &json!({})));
    settle_frames(&app.page, 2);
    expect(&columns).to_be_visible();

    let name = app.name_profile("Control");
    app.save_and_close(&name, 5_000);
    expect(&save).to_be_enabled();
    app.save_and_close(&columns, SAVE);
}

fn pressed_twice() {
    let app = App::open();
    let columns = app.open_columns();
    columns.get_by_test_id("board-manager-add-column").click();
    columns
        .get_by_test_id("board-manager-name")
        .fill("Created Once");
    // The core takes its time, so the save is still on its way at the second press.
    app.page.evaluate(
        "() => {
          const swimlanes = window.electronAPI.swimlanes;
          const create = swimlanes.create;
          window.__creates = 0;
          const released = new Promise((resolve) => { window.__releaseCreates = resolve; });
          swimlanes.create = async (...input) => {
            window.__creates += 1;
            await released;
            return create(...input);
          };
        }",
    );
    let creates = || app.page.evaluate("() => window.__creates");

    app.page.press("Control+S");
    poll(creates).to_be(1);
    app.page.press("Control+S");
    settle_frames(&app.page, 2);
    assert_eq!(creates(), 1);

    app.page.evaluate("() => { window.__releaseCreates(); }");
    expect(&columns).timeout(SAVE).to_be_hidden();
    let names: Vec<String> = app.page.read(
        "async () => (await window.electronAPI.swimlanes.list()).map((lane) => lane.name)",
        (),
    );
    let made = names.iter().filter(|name| *name == "Created Once").count();
    assert_eq!(made, 1);
}

fn automation_above_columns() {
    let app = App::open();
    let columns = app.open_columns();
    columns
        .locator(r#"[data-testid="column-automation-add"][data-trigger="enter"]"#)
        .click();
    let picker = app.at("column-automation-picker");
    expect(&picker).to_be_visible();
    picker
        .locator(r#"[data-testid="column-automation-picker-type"][data-type="run_script"]"#)
        .click();
    let automation = app.at("edit-automation-dialog");
    expect(&automation).to_be_visible();
    automation
        .get_by_test_id("edit-automation-name")
        .fill("Install deps");
    automation
        .get_by_test_id("automation-config-script")
        .fill("npm ci");

    app.save_and_close(&automation, 5_000);
    let row = r#"[data-testid="column-automation-row"][data-name="Install deps"]"#;
    expect(&columns.locator(row)).to_be_visible();
    // The press was for the window on top alone.
    expect(&columns).to_be_visible();
    assert_eq!(app.stored_automations(), json!([]));

    expect(&columns.get_by_test_id("board-manager-save")).to_be_enabled();
    app.save_and_close(&columns, SAVE);
    poll(|| app.stored_automations()).to_be(json!(["Install deps"]));
}

fn profile_name() {
    let app = App::open();
    let columns = app.open_columns();
    let name = app.name_profile("Simple");
    app.save_and_close(&name, 5_000);
    expect(&columns).to_be_visible();

    // That the name is taken now shows that the press made the profile.
    app.name_profile("Simple");
    expect(&app.at("profile-name-error")).to_be_visible();
    expect(&app.at("profile-name-confirm")).to_be_disabled();
    assert!(is_taken(&name, &json!({})));
    expect(&name).to_be_visible();
    expect(&name).to_have_value("Simple");
    expect(&columns).to_be_visible();
}

fn closing_dialog() {
    let app = App::open();
    app.open_columns();
    let name = app.name_profile("Fading");
    // The dialog is there for less than 300 ms after Escape. Both keys come from one script, so that the second is in time.
    let seen = name.evaluate(
        "async (input) => {
          const press = (init) => input.dispatchEvent(
            new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }),
          );
          const content = input.closest('[data-base-dialog]')?.firstElementChild;
          press({ key: 'Escape' });
          await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
          const isClosing = content?.classList.contains('overlay-content-out') ?? false;
          return { isClosing, isTaken: !press({ key: 's', code: 'KeyS', ctrlKey: true }) };
        }",
    );
    assert_eq!(seen, json!({ "isClosing": true, "isTaken": true }));
    expect(&name).to_be_hidden();

    // Nobody has the name yet.
    app.name_profile("Fading");
    let warning = app.at("profile-name-error");
    expect(&app.at("profile-name-confirm")).to_be_enabled();
    expect(&warning).to_have_count(0);
    app.save_and_close(&name, 5_000);
    app.name_profile("Fading");
    expect(&warning).to_be_visible();
}

fn prompt_above_settings() {
    let app = App::open();
    app.at("settings-button").click();
    let settings = app.at("settings-panel");
    expect(&settings).to_be_visible();
    let prompt = app.open_prompt();
    assert_eq!(app.stored_prompt(), Value::Null);
    let words = "Plan it small, then press the key.";
    app.at("workflow-agent-prompt-dialog-field").fill(words);

    app.save_and_close(&prompt, 5_000);
    poll(|| app.stored_prompt()).to_be(words);
    expect(&settings).to_be_visible();
}

fn prompt_above_all() {
    let app = App::open();
    let task = app.open_new_task();
    task.title.fill("Two Layers Down");
    let settings = app.open_settings_above(&task);
    let prompt = app.open_prompt();
    let words = "Saved from the top of the stack.";
    app.at("workflow-agent-prompt-dialog-field").fill(words);
    app.count_submits();

    app.save_and_close(&prompt, 5_000);
    poll(|| app.stored_prompt()).to_be(words);
    assert_eq!(app.submits(), 0);
    expect(&settings).to_be_visible();
    expect(&task.title).to_have_value("Two Layers Down");
    assert_eq!(app.stored(), [""; 0]);
}

fn connects() {
    let app = App::open();
    let dialog = app.open_asana();
    app.at("asana-setup-pat-input").fill(TOKEN);
    app.save_and_close(&dialog, 5_000);
    expect(&app.at("import-source-url-input")).to_be_visible();
}

fn without_a_token() {
    let app = App::open();
    let dialog = app.open_asana();
    let token = app.at("asana-setup-pat-input");
    token.fill("   ");
    expect(&app.at("asana-setup-save-btn")).to_be_disabled();
    assert!(is_taken(&token, &json!({})));
    settle_frames(&app.page, 2);
    // An attempt without a token would say so here.
    expect(&app.at("asana-setup-error")).to_have_count(0);
    expect(&dialog).to_be_visible();
    expect(&app.at("import-source-url-input")).to_be_hidden();

    token.fill(TOKEN);
    app.save_and_close(&dialog, 5_000);
}
