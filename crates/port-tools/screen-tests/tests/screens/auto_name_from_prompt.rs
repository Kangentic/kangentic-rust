//! The button that makes a title from the description, in the New Task dialog and in the edit form of a task. Without it the user
//! writes each title by hand. Shown at the wrong time it can only fail, and a late answer would fill the next task.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "NewTaskDialog - Name from prompt button > button is hidden when description is empty",
        hidden_without_text,
    ),
    (
        "NewTaskDialog - Name from prompt button > button appears with non-empty description",
        appears_with_text,
    ),
    (
        "NewTaskDialog - Name from prompt button > clicking the button populates the title via mocked summarize",
        fills_the_title,
    ),
    (
        "NewTaskDialog - Name from prompt button > clicking the button sends the open project id with the prompt",
        sends_the_project,
    ),
    (
        "NewTaskDialog - Name from prompt button > an answer that comes after the dialog closed fills no new task and shows no toast",
        late_answer,
    ),
    (
        "NewTaskDialog - Name from prompt button > button is hidden when no Automation agent is set",
        hidden_without_agent,
    ),
    (
        "TaskDetailEditForm - Name from prompt button > button appears in edit mode with description",
        in_the_edit_form,
    ),
]);

/// The page that the cases share. A case that passes leaves it without a dialog, and with an agent that can name tasks.
#[track_caller]
fn make_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Auto Name {}", run_id()));
    set_agent(&page, &ready_agent());
    page
}

/// The Automation agent of the settings, which is the only one that names tasks.
fn ready_agent() -> Value {
    json!({ "agent": "claude", "model": "claude-haiku-5-5", "effort": null })
}

#[track_caller]
fn set_agent(page: &Page, automation: &Value) {
    page.evaluate_with(
        "async (automation) => {
          await window.electronAPI.config.set({ automation });
          await window.__zustandStores.config.getState().loadConfig();
        }",
        automation,
    );
}

fn title(page: &Page) -> Locator {
    page.locator(r#"input[placeholder="Task title"]"#)
}

fn description(page: &Page) -> Locator {
    page.locator("textarea").first()
}

fn button(page: &Page) -> Locator {
    page.get_by_test_id("name-from-prompt-button")
}

#[track_caller]
fn open_new_task(page: &Page) {
    // A dialog that closes keeps its backdrop until its animation is over, and that would take the click.
    expect(&page.locator(".fixed.inset-0"))
        .timeout(2_000)
        .to_have_count(0);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    title(page).wait_visible(15_000);
}

/// Closes a dialog with something typed in it, which asks first.
#[track_caller]
fn discard(page: &Page) {
    page.locator(r#"button:has-text("Cancel")"#).click();
    page.locator(r#"button:has-text("Discard")"#).click();
}

/// Has the agent answer with a title that begins with this word.
#[track_caller]
fn answer_with(page: &Page, word: &str) {
    page.evaluate_with(
        "(word) => {
          window.__mockAgentSummarize = (input) => ({ ok: true, title: `${word}: ${input.prompt.slice(0, 25)}` });
        }",
        word,
    );
}

fn hidden_without_text() {
    let page = shared(make_page);
    open_new_task(&page);
    expect(&button(&page)).to_have_count(0);
    // Nothing was typed, so this asks no question.
    page.press("Escape");
}

fn appears_with_text() {
    let page = shared(make_page);
    open_new_task(&page);
    description(&page).fill("the toast keeps reappearing every time the dialog opens");
    expect(&button(&page)).to_be_visible();
    discard(&page);
}

fn fills_the_title() {
    let page = shared(make_page);
    open_new_task(&page);
    description(&page).fill("rename a task whose title is fix bug");
    expect(&button(&page)).to_be_visible();
    answer_with(&page, "Suggested");
    button(&page).click();
    expect(&title(&page)).to_have_value(pattern("^Suggested:", ""));
    discard(&page);
}

fn sends_the_project() {
    let page = shared(make_page);
    let project =
        page.evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null");
    // With no id here, a button that sends none would look right.
    assert!(project.is_string(), "the open project is {project}");
    assert_ne!(project, "", "the open project has an empty id");

    open_new_task(&page);
    description(&page).fill("  name the task that sends its project id  ");
    expect(&button(&page)).to_be_visible();
    // Keeps what is sent, and the mock still answers.
    page.evaluate(
        "() => {
          const agent = window.electronAPI.agent;
          const original = agent.summarize;
          window.__summarizeInputs = [];
          agent.summarize = (input) => {
            window.__summarizeInputs.push(input);
            return original.call(agent, input);
          };
          window.__restoreSummarize = () => { agent.summarize = original; };
        }",
    );
    button(&page).click();
    poll(|| page.evaluate("() => window.__summarizeInputs.length")).to_be(1);
    let sent = page.evaluate("() => window.__summarizeInputs[0]");
    assert_eq!(sent["projectId"], project);
    // The spaces around the description are gone.
    assert_eq!(sent["prompt"], "name the task that sends its project id");
    page.evaluate("() => { window.__restoreSummarize(); }");

    expect(&title(&page)).not().to_have_value("");
    discard(&page);
}

fn late_answer() {
    let page = shared(make_page);
    for answer in [
        json!({ "ok": true, "title": "A title that came late" }),
        json!({ "ok": false, "reason": "the agent gave no title" }),
    ] {
        page.evaluate_with(
            "(late) => {
              window.__answerSummarize = undefined;
              window.__mockAgentSummarize = () => new Promise((resolve) => {
                window.__answerSummarize = () => resolve(late);
              });
            }",
            answer,
        );
        open_new_task(&page);
        description(&page).fill("a task whose dialog closes first");
        button(&page).click();
        poll(|| page.evaluate("() => typeof window.__answerSummarize")).to_be("function");
        discard(&page);

        open_new_task(&page);
        page.evaluate("() => { window.__answerSummarize(); }");
        // The answer goes through promises, and what it changes is drawn in the frames after them.
        settle_frames(&page, 5);
        expect(&title(&page)).to_have_value("");
        let refused = page
            .get_by_test_id("toast")
            .having_text("Couldn't generate title");
        // Counted once, now: a wait would also pass when one was shown and went away.
        assert_eq!(refused.count(), 0);
        page.press("Escape");
    }
    page.evaluate("() => { window.__mockAgentSummarize = undefined; }");
}

/// The project's own agent could make a title, and is not asked.
fn hidden_without_agent() {
    let page = shared(make_page);
    set_agent(
        &page,
        &json!({ "agent": null, "model": null, "effort": null }),
    );
    open_new_task(&page);
    description(&page).fill("description with no Automation agent chosen");
    // The button would come with the typed text, so it is there by now if it comes at all.
    settle_frames(&page, 2);
    expect(&button(&page)).to_have_count(0);
    discard(&page);
    set_agent(&page, &ready_agent());
}

fn in_the_edit_form() {
    let page = shared(make_page);
    let name = format!("auto-name-edit-{}", run_id());
    open_new_task(&page);
    title(&page).fill(&name);
    page.locator(".fixed textarea")
        .first()
        .fill("Real description for the existing task");
    page.locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    // The card can be there while the backdrop still takes every click.
    title(&page).wait_hidden(2_000);

    let card = page
        .get_by_test_id("swimlane")
        .locator(&format!("text={name}"))
        .first();
    expect(&card).to_be_visible();
    // A task in To Do opens in its edit form at once.
    card.click();
    let title = page.locator(r#".fixed input[placeholder="Task title"]"#);
    title.wait_visible(15_000);
    expect(&button(&page)).to_be_visible();
    answer_with(&page, "EditSuggested");
    button(&page).click();
    expect(&title).to_have_value(pattern("^EditSuggested:", ""));
    page.locator(r#"button:has-text("Save")"#).click();
}
