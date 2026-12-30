//! The field for the labels of a task: the list of known labels opens under it, takes a click, and is not cut off by the form.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_app, run_id};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "clicking a label suggestion commits the clicked label, not the typed text",
        click_a_suggestion,
    ),
    (
        "clicking outside the field closes the suggestion dropdown",
        click_outside,
    ),
    (
        "label suggestion dropdown escapes the task-detail edit form and stays within the viewport",
        escapes_the_form,
    ),
]);

/// The dialog for a new task, in a project that knows three labels, with this title typed.
struct NewTask {
    page: Page,
    dialog: Locator,
    title: &'static str,
}

impl NewTask {
    #[track_caller]
    fn open(title: &'static str) -> Self {
        let page = launch_page();
        create_project(&page, &format!("Label input {}", run_id()));
        page.evaluate_with(
            "(labelColors) => window.__zustandStores.config.getState().updateConfig({ backlog: { labelColors } })",
            json!({ "research": "#3b82f6", "agent-adapter": "#8b5cf6", "agent-context": "#06b6d4" }),
        );
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .locator("text=Add task")
            .click();
        let dialog = page.locator(".fixed.inset-0");
        let task = Self {
            page,
            dialog,
            title,
        };
        task.title_input().fill(title);
        task
    }

    fn title_input(&self) -> Locator {
        self.dialog.locator(r#"input[placeholder="Task title"]"#)
    }

    /// Makes the task, and gives back the labels that the core got.
    #[track_caller]
    fn created_labels(&self) -> Value {
        self.dialog
            .locator(r#"button[type="submit"]:has-text("Create")"#)
            .click();
        self.dialog.wait_hidden(3_000);
        let tasks: Vec<Value> = self.page.read("() => window.electronAPI.tasks.list()", ());
        let task = tasks.into_iter().find(|task| task["title"] == self.title);
        present(task, "new task")["labels"].clone()
    }
}

fn suggestions(page: &Page) -> Locator {
    page.get_by_test_id("label-suggestions")
}

/// The field once took the typed letters as it lost the focus, before the click on the suggestion arrived.
fn click_a_suggestion() {
    let task = NewTask::open("Autocomplete commit test");
    let labels = task.dialog.get_by_test_id("task-labels");
    labels.click();
    labels.fill("res");
    let suggestion = task
        .page
        .get_by_test_id("label-suggestion")
        .having_text("research");
    expect(&suggestion).timeout(3_000).to_be_visible();
    suggestion.click();
    expect(&suggestions(&task.page))
        .timeout(3_000)
        .not()
        .to_be_visible();
    assert_eq!(task.created_labels(), json!(["research"]));
}

/// The field is empty, so it does nothing as it loses the focus. Only the click outside can close the list.
fn click_outside() {
    let task = NewTask::open("Outside click test");
    task.dialog.get_by_test_id("task-labels").click();
    let list = suggestions(&task.page);
    expect(&list).timeout(3_000).to_be_visible();
    task.title_input().click();
    expect(&list).timeout(3_000).not().to_be_visible();
    assert_eq!(task.created_labels(), json!([]));
}

/// The form of a task window scrolls and its frame cuts off, so the list lies outside of both.
fn escapes_the_form() {
    let how = Open {
        size: Some((1280, 700)),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/label_input.js")]);
    page.wait_for_selector("text=Kangentic", 15_000);
    let column = page.locator(r#"[data-swimlane-name="To Do"]"#);
    column.wait_visible(15_000);
    // A task without a session opens in its form.
    column
        .locator("text=Label Dropdown Clip Task")
        .first()
        .click();
    page.locator(r#"input[placeholder="Task title"]"#)
        .wait_visible(5_000);
    let labels = page.get_by_test_id("task-labels");
    labels.click();
    let list = suggestions(&page);
    expect(&list).timeout(3_000).to_be_visible();
    let is_outside = page.evaluate(
        r#"() => {
          const dialog = document.querySelector('[data-testid="task-detail-dialog"]');
          const list = document.querySelector('[data-testid="label-suggestions"]');
          return !!dialog && !!list && !dialog.contains(list);
        }"#,
    );
    assert_eq!(is_outside, true, "the list lies in the window of the task");

    let place = present(list.try_bounding_box(), "place of the list");
    let (_, height) = page.viewport_size();
    assert!(height > 0.0, "the page has no height");
    assert!(place.y >= 0.0, "the list begins at {}", place.y);
    assert!(
        place.bottom() <= height + 1.0,
        "the list ends at {} of {height}",
        place.bottom()
    );

    // It is as wide as the field. The list grows as it opens, and only `offsetWidth` does not see that.
    let field = labels.locator(r#"xpath=ancestor::div[contains(@class,"border-edge-input")][1]"#);
    expect(&field).to_have_count(1);
    assert!(width_of(&field) > 0.0, "the field has no width");
    poll(|| (width_of(&list) - width_of(&field)).abs())
        .timeout(3_000)
        .pauses(&[100, 200, 300])
        .until(|difference| *difference < 2.0);
}

#[track_caller]
fn width_of(element: &Locator) -> f64 {
    element
        .evaluate("(element) => element.offsetWidth")
        .as_f64()
        .expect("a width")
}
