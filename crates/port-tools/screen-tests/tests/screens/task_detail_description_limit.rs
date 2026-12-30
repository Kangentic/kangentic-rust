//! A description goes to the agent on its command line, so one that is too long would be saved and then never start. Without these the window
//! saves it, or locks a task that is over the limit already, or loses a draft when an agent starts under the open form.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::board::wait_for_sessions;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Task window description limit > a description over the limit shows the note, disables Save, and Ctrl+S saves nothing",
        over_the_limit,
    ),
    (
        "Task window description limit > a task already over the limit keeps other edits until the description grows",
        over_the_limit_already,
    ),
    (
        "Task window description limit > the discard prompt offers no Save while the description is over the limit",
        no_save_in_the_question,
    ),
    (
        "Session-context auto-save > a draft over the limit is not saved: the form stays open with the draft and the note",
        long_draft_when_an_agent_starts,
    ),
    (
        "Session-context auto-save > a draft under the limit is saved and the form returns to view mode",
        short_draft_when_an_agent_starts,
    ),
]);

/// How many characters a description may have.
const LIMIT: usize = 27_500;
const TITLE: &str = "The one task";

/// The window of a task in To Do, which opens on its form.
struct Form {
    page: Page,
    dialog: Locator,
    /// The form itself. It goes when the window shows the task instead.
    body: Locator,
    title: Locator,
    description: Locator,
    /// The words below the description when it is too long.
    note: Locator,
    save: Locator,
}

impl Form {
    #[track_caller]
    fn open(description: &str) -> Self {
        let page = OneAgent {
            without_session: true,
            task: json!({
                "title": TITLE,
                "description": description,
                "run_mode": "column_settings",
            }),
            ..OneAgent::default()
        }
        .launch();
        // The answer of the core would take away the agent that a test starts before it.
        wait_for_sessions(&page);
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .locator(&format!("text={TITLE}"))
            .first()
            .click();
        let dialog = page.get_by_test_id("task-detail-dialog");
        dialog.wait_visible(5_000);
        let form = Self {
            body: dialog.get_by_test_id("task-detail-edit-scroll"),
            title: dialog.locator(r#"input[placeholder="Task title"]"#),
            description: dialog.get_by_test_id("task-description"),
            note: dialog.get_by_test_id("task-description-over-limit"),
            save: dialog.get_by_role(&Role::exactly("button", "Save")),
            page,
            dialog,
        };
        expect(&form.body).to_be_visible();
        form
    }

    /// The note says how much is too much, and Save takes no click.
    #[track_caller]
    fn expect_refused(&self, note: &str) {
        expect(&self.note).to_have_text(note);
        expect(&self.save).to_be_disabled();
    }

    #[track_caller]
    fn expect_accepted(&self) {
        expect(&self.note).to_have_count(0);
        expect(&self.save).to_be_enabled();
    }

    /// The task as the core has it.
    #[track_caller]
    fn stored(&self) -> Value {
        self.page.evaluate_with(
            "async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)",
            TASK,
        )
    }

    /// How often the page has saved. A save reaches the core within the key press that starts it, so this is right at once.
    #[track_caller]
    fn saves(&self) -> Value {
        self.page
            .evaluate("() => window.__mockTaskUpdateCallCount ?? 0")
    }

    /// An agent starts for the task while its form is open.
    #[track_caller]
    fn start_agent(&self) {
        self.page.evaluate_with(
            "(task) => {
              window.__zustandStores.session.getState().upsertSession({
                id: 'session-later', taskId: task, projectId: 'project-one', pid: 9300, status: 'running', shell: 'bash',
                cwd: '/mock/sample-app', startedAt: new Date().toISOString(), exitCode: null,
              });
            }",
            TASK,
        );
        let has_agent = || {
            self.page.evaluate_with(
                "(task) => window.__zustandStores.session.getState().sessions.some((one) => one.taskId === task)",
                TASK,
            )
        };
        poll(has_agent).to_be(true);
    }
}

fn over_the_limit() {
    let form = Form::open("");
    form.title.fill("The one task (edited)");
    form.description.fill(&"x".repeat(LIMIT + 2));
    form.expect_refused("2 characters over the limit");

    form.page.press("Control+S");
    assert_eq!(form.saves(), 0);
    expect(&form.body).to_be_visible();
    assert_eq!(form.stored()["description"], "");

    // The same key saves a text of just the limit, so it was the length that kept it from saving.
    form.description.fill(&"x".repeat(LIMIT));
    form.expect_accepted();
    form.page.press("Control+S");
    expect(&form.dialog).timeout(8_000).to_be_hidden();
    poll(|| form.stored()["description"].as_str().map(str::len)).to_be(Some(LIMIT));
}

fn over_the_limit_already() {
    let long = "y".repeat(LIMIT + 100);
    let form = Form::open(&long);
    expect(&form.description).to_have_value(&long);
    form.expect_accepted();

    form.description.fill(&format!("{long}z"));
    form.expect_refused("101 characters over the limit");

    // As long as before, it is no obstacle to another edit.
    form.description.fill(&long);
    form.expect_accepted();
    form.title.fill("The one task (saved)");
    form.page.press("Control+S");
    expect(&form.dialog).timeout(8_000).to_be_hidden();
    poll(|| form.stored()["title"].clone()).to_be("The one task (saved)");
    assert_eq!(form.stored()["description"], long);
}

fn no_save_in_the_question() {
    let form = Form::open("");
    form.description.fill(&"x".repeat(LIMIT + 1));
    expect(&form.note).to_be_visible();

    form.page.press("Escape");
    let question = form.page.get_by_test_id("task-detail-unsaved-confirm");
    let buttons = question.locator("button");
    expect(&question).to_be_visible();
    expect(&question.locator("h3")).to_have_text("Discard unsaved changes?");
    expect(&buttons.having_text(pattern("^Save$", ""))).to_have_count(0);
    expect(&buttons.having_text(pattern("^Discard$", ""))).to_be_visible();

    buttons.having_text("Keep editing").click();
    expect(&question).to_be_hidden();
    expect(&form.note).to_be_visible();
}

fn long_draft_when_an_agent_starts() {
    let form = Form::open("");
    let draft = "x".repeat(LIMIT + 3);
    form.description.fill(&draft);
    expect(&form.note).to_be_visible();

    form.start_agent();
    // The form would save once the page has drawn the agent.
    settle_frames(&form.page, 4);
    assert_eq!(form.saves(), 0);
    assert_eq!(form.stored()["description"], "");
    expect(&form.body).to_be_visible();
    expect(&form.description).to_have_value(&draft);
    expect(&form.note).to_have_text("3 characters over the limit");
}

fn short_draft_when_an_agent_starts() {
    let form = Form::open("");
    form.description.fill("a draft that fits");
    form.start_agent();
    expect(&form.body).timeout(8_000).to_be_hidden();
    assert_eq!(form.saves(), 1);
    poll(|| form.stored()["description"].clone()).to_be("a draft that fits");
}
