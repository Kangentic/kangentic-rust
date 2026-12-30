//! The open window of a task. Without these tests Escape that is meant for the agent could close the window, a second press could undo a
//! pause, a pasted picture or the brief of the task could be lost, or the agent could get the wrong command.
use serde_json::{Value, json};

use crate::app::{WINDOW, WINDOW_FLOOR, mark_first_output, settle_frames, written_to_session};
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a second press of Pause on the closing window resumes the session, as the original does",
        second_press_of_pause,
    ),
    (
        "Escape goes to the agent while the pointer is over its terminal and closes the window while it is not",
        escape_by_pointer,
    ),
    (
        "in the bottom panel terminal Escape reaches the agent wherever the pointer is",
        escape_in_the_panel,
    ),
    (
        "a click on Pause still counts when the agent starts working between press and release",
        click_over_a_change,
    ),
    (
        "Escape closes a pasted picture open full size and keeps the task window",
        escape_from_a_picture,
    ),
    (
        "the description peek shows raw HTML without running it and a long brief leaves the terminal its height",
        long_brief_with_html,
    ),
    (
        "Commands sends the highlighted match to the agent, once, and hundreds of them stay in the window",
        hundreds_of_commands,
    ),
    (
        "the running task window keeps its header buttons inside it at the smallest size in de",
        header_in_german,
    ),
    (
        "the running task window keeps its header buttons inside it at the smallest size in ja",
        header_in_japanese,
    ),
]);

/// What Escape is to a terminal.
const ESCAPE: char = '\u{1b}';

/// The board with a task whose agent waits, and one in To Do. The brief of the first one is long and holds raw HTML.
#[track_caller]
fn launch(size: (u32, u32), config: Value) -> Page {
    let mut lines = vec![
        "**Bold brief** and a list:".to_owned(),
        String::new(),
        "- first point".to_owned(),
        String::new(),
        "<script>window.__descriptionRan = true</script>".to_owned(),
        String::new(),
        r#"<img src="missing.png" onerror="window.__descriptionRan = true">"#.to_owned(),
        String::new(),
    ];
    lines.extend((0..150).map(|index| format!("Paragraph number {index} of a long brief.\n")));
    let page = OneAgent {
        lane: Some("Executing"),
        activity: Some("idle"),
        task: json!({
            "title": "A running task with quite a long title", "description": lines.join("\n"),
        }),
        config,
        after: include_str!("seeds/task_window_gaps.js").to_owned(),
        size: Some(size),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(5_000);
    page
}

#[track_caller]
fn launch_usual() -> Page {
    launch(WINDOW, Value::Null)
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
}

/// The agent has drawn something, so nothing covers its terminal.
#[track_caller]
fn show_agent(page: &Page) {
    mark_first_output(page, SESSION);
    expect(&page.get_by_test_id("launch-overlay")).to_have_count(0);
}

/// The button that pauses, while the agent runs.
fn active_button(dialog: &Locator) -> Locator {
    dialog.locator(r#"[data-testid="header-toggle-session-btn"][data-session-state="active"]"#)
}

/// Opens the window of the task with the agent, with its terminal in sight.
#[track_caller]
fn open_running(page: &Page) -> Locator {
    card(page, TASK).click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    expect(&active_button(&dialog)).to_be_visible();
    expect(&dialog.locator(".xterm-screen").first()).to_be_visible();
    show_agent(page);
    dialog
}

/// From now on the page keeps each pause and resume it asks for, with its prompt. A pause takes a while, as the real one does.
#[track_caller]
fn watch_session_calls(page: &Page) {
    page.evaluate(
        "() => {
          window.__sessionCalls = [];
          const { sessions } = window.electronAPI;
          const suspend = sessions.suspend.bind(sessions);
          const resume = sessions.resume.bind(sessions);
          // A window that opens on a paused session asks whether it still runs. It does not.
          sessions.reconcile = async () => null;
          sessions.suspend = async (...words) => {
            window.__sessionCalls.push('suspend');
            await new Promise((resolve) => setTimeout(resolve, 600));
            return suspend(...words);
          };
          sessions.resume = (...words) => {
            window.__sessionCalls.push(words[1] ? `resume ${words[1]}` : 'resume');
            return resume(...words);
          };
        }",
    );
}

#[track_caller]
fn session_calls(page: &Page) -> Vec<String> {
    page.read("() => window.__sessionCalls", Value::Null)
}

/// How many Escapes the agent has got.
#[track_caller]
fn escapes(page: &Page) -> usize {
    written_to_session(page, SESSION).matches(ESCAPE).count()
}

fn second_press_of_pause() {
    let page = launch_usual();
    let dialog = open_running(&page);
    watch_session_calls(&page);
    dialog
        .locator(r#"button[aria-label="Pause session"]"#)
        .dblclick();
    expect(&dialog).to_have_count(0);
    poll(|| session_calls(&page)).until(|calls| *calls == ["suspend", "resume"]);
}

fn escape_by_pointer() {
    let page = launch_usual();
    let dialog = open_running(&page);
    let terminal = dialog.locator(".xterm-screen").first();
    terminal.click();
    terminal.hover();
    page.press("Escape");
    poll(|| escapes(&page)).until(|count| *count > 0);
    let_any_close_finish(&page);
    expect(&dialog).to_be_visible();

    let before = escapes(&page);
    page.mouse_move(3.0, 3.0);
    page.press("Escape");
    expect(&dialog).to_have_count(0);
    assert_eq!(escapes(&page), before, "the agent got the second one too");
}

fn escape_in_the_panel() {
    let page = launch_usual();
    let terminal = page.locator(".xterm-screen").first();
    expect(&terminal).to_be_visible();
    show_agent(&page);
    terminal.click();
    page.mouse_move(3.0, 3.0);
    page.press("Escape");
    poll(|| escapes(&page)).until(|count| *count > 0);
}

/// The browser sends no click when the element under the pointer is another one at the release than at the press.
fn click_over_a_change() {
    let page = launch_usual();
    let dialog = open_running(&page);
    watch_session_calls(&page);
    let button = dialog.get_by_test_id("header-toggle-session-btn");
    button.hover();
    let mark = || button.evaluate("(element) => element.innerHTML");
    let before = mark();
    page.mouse_down();
    page.evaluate_with(
        "(session) => { window.__mockFireActivity(session, 'thinking'); }",
        SESSION,
    );
    // The mark under the pointer has changed before the button comes up.
    poll(mark).until(|mark| *mark != before);
    page.mouse_up();
    poll(|| session_calls(&page)).until(|calls| *calls == ["suspend"]);
}

fn escape_from_a_picture() {
    let page = launch_usual();
    card(&page, "task-todo").click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    let description = dialog.locator("textarea").first();
    expect(&description).to_be_visible();
    description.evaluate(
        "(element) => {
          const png = atob(
            'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
          );
          const bytes = Uint8Array.from(png, (character) => character.charCodeAt(0));
          const transfer = new DataTransfer();
          transfer.items.add(new File([bytes], 'image.png', { type: 'image/png' }));
          element.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: transfer }));
        }",
    );
    let pictures = page.locator(r#"img[alt*="pasted-image-1"]"#);
    expect(&pictures).to_have_count(1);
    pictures.click();
    expect(&pictures).to_have_count(2);
    page.press("Escape");
    expect(&pictures).to_have_count(1);
    let_any_close_finish(&page);
    expect(&dialog).to_be_visible();
    expect(&page.get_by_test_id("task-detail-unsaved-confirm")).to_have_count(0);
}

fn long_brief_with_html() {
    let page = launch_usual();
    let dialog = open_running(&page);
    let terminal = dialog.locator("[data-terminal-host]").first();
    let height = || {
        terminal
            .try_bounding_box()
            .map_or(0.0, |area| area.height.round())
    };
    let before = height();
    page.press("ControlOrMeta+Shift+K");
    let panel = dialog.get_by_test_id("task-detail-description-panel");
    expect(&panel.locator("strong").having_text("Bold brief")).to_be_visible();
    expect(&panel.get_by_text("Paragraph number 149 of a long brief.")).to_be_attached();
    expect(&panel.locator("script")).to_have_count(0);
    expect(&panel.locator("img[onerror]")).to_have_count(0);
    let has_run: bool = page.read("() => window.__descriptionRan ?? false", Value::Null);
    assert!(!has_run, "the brief ran its own script");
    poll(height).to_be(before);
}

fn hundreds_of_commands() {
    let page = launch_usual();
    let dialog = open_running(&page);
    watch_session_calls(&page);
    page.evaluate(
        "() => {
          window.electronAPI.agent.listCommands = async () => Array.from({ length: 300 }, (_, index) => ({
            name: `skill-${index}`, displayName: `/skill-${index}`, description: 'A seeded skill', argumentHint: '', source: 'command',
          }));
        }",
    );
    dialog.locator(r#"button[aria-label="Actions"]"#).click();
    page.get_by_test_id("kebab-commands-button").hover();
    let search = page.get_by_test_id("command-search-input");
    let items = page.locator("[data-command-item]");

    expect(&items).to_have_count(300);
    let list_is_inside = || {
        search.evaluate(
            "(input) => {
              let element = input.parentElement;
              while (element && !element.querySelector('[data-command-item]')) element = element.parentElement;
              const box = element?.getBoundingClientRect();
              return box ? box.top >= 0 && box.bottom <= window.innerHeight : false;
            }",
        )
    };
    poll(list_is_inside).to_be(true);

    // The filter, the arrow and Enter pick one command.
    search.fill("skill-12");
    expect(&items.first()).to_contain_text("/skill-12");
    expect(&items).to_have_count(11);
    search.press("ArrowDown");
    search.press("Enter");
    page.press("Enter");
    poll(|| session_calls(&page))
        .until(|calls| calls.iter().any(|call| call == "resume /skill-120"));
    // A second command would pause the agent before it resumed it, so the whole list is read.
    expect(&active_button(&dialog)).to_be_visible();
    settle_frames(&page, 2);
    assert_eq!(session_calls(&page), ["suspend", "resume /skill-120"]);
}

/// Words are longer in some languages, and at the smallest size the header has no room to spare.
#[track_caller]
fn header_fits(language: &str) {
    let page = launch(
        WINDOW_FLOOR,
        json!({ "displayLanguage": language, "hasAnsweredLanguageSuggestion": true }),
    );
    card(&page, TASK).click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    expect(&dialog.get_by_test_id("task-detail-close")).to_be_visible();
    expect(&page.locator("html")).to_have_attribute("lang", language);
    let outside = || {
        dialog.evaluate(
            r#"(root) => {
              const outer = root.getBoundingClientRect();
              const header = root.querySelector('[data-testid="task-detail-titlebar"]');
              const buttons = [...(header?.querySelectorAll('button') ?? [])].filter((button) => button.getClientRects().length > 0);
              if (buttons.length < 3) return `only ${buttons.length} buttons`;
              return buttons
                .filter((button) => {
                  const box = button.getBoundingClientRect();
                  return box.left < outer.left - 1 || box.right > outer.right + 1 || box.right > window.innerWidth + 1;
                })
                .map((button) => button.getAttribute('aria-label') ?? button.textContent)
                .join(', ');
            }"#,
        )
    };
    poll(outside).to_be("");
}

fn header_in_german() {
    header_fits("de");
}

fn header_in_japanese() {
    header_fits("ja");
}
