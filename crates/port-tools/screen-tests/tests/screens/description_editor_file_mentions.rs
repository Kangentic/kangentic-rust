//! The field for the description of a task: files after an `@`, lists that go on by themselves, the keys for bold, italic and links,
//! what becomes of pasted HTML, and the preview. They run in the window of a new task unless the case says something else.
use crate::app::{create_project, launch_page, run_id};
use crate::board::create_task;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "DescriptionEditor file mentions > supports keyboard selection in New Task",
        chosen_by_keys,
    ),
    (
        "DescriptionEditor file mentions > a mention menu with many results stays inside the editor body instead of clipping off the top",
        long_menu,
    ),
    (
        "DescriptionEditor file mentions > tab selects the highlighted item and escape closes only the menu",
        tab_and_escape,
    ),
    (
        "DescriptionEditor file mentions > is available in backlog editing and preview preserves plain text",
        in_the_backlog,
    ),
    (
        "DescriptionEditor file mentions > uses worktree or project editor wiring in task detail",
        in_the_window_of_a_task,
    ),
    (
        "DescriptionEditor file mentions > continues an unordered list on Enter and clears an empty marker instead of nesting",
        list_goes_on,
    ),
    (
        "DescriptionEditor file mentions > list continuation on Enter is a native undo step, not a wholesale value replacement",
        list_can_be_undone,
    ),
    (
        "DescriptionEditor file mentions > Mod+B wraps the selection in bold markdown",
        bold,
    ),
    (
        "DescriptionEditor file mentions > Mod+I wraps the selection in italic markdown",
        italic,
    ),
    (
        "DescriptionEditor file mentions > Mod+K wraps the selection in a markdown link with the caret ready for the URL",
        link,
    ),
    (
        "DescriptionEditor file mentions > Mod+Shift+V arms paste-as-plain, so the following paste skips HTML-to-markdown conversion",
        pasted_as_plain_text,
    ),
    (
        "DescriptionEditor file mentions > an ordinary keystroke after Mod+Shift+V drops the arm, so a later paste converts normally",
        a_key_ends_plain_text,
    ),
    (
        "DescriptionEditor file mentions > Tab indents a list line by two spaces and Shift+Tab outdents it back",
        tab_in_a_list,
    ),
    (
        "DescriptionEditor file mentions > Tab on a non-list line leaves native focus movement alone",
        tab_outside_a_list,
    ),
    (
        "DescriptionEditor file mentions > a long description scrolls inside a fixed-height editor rather than displacing the fields below it",
        long_text,
    ),
    (
        "DescriptionEditor file mentions > the preview toggle keeps a gutter clear of the textarea scrollbar",
        beside_the_scrollbar,
    ),
    (
        "DescriptionEditor file mentions > the preview toggle renders markdown and preserves the source on return",
        preview_and_back,
    ),
    (
        "DescriptionEditor file mentions > a structural HTML paste is converted to markdown via the async turndown path",
        pasted_list,
    ),
    (
        "DescriptionEditor file mentions > text/html with no structural tag is left for the plain-text flavor, not converted",
        pasted_style,
    ),
    (
        "DescriptionEditor file mentions > an HTML paste that converts to an empty string does not eat the character before a collapsed caret",
        pasted_nothing,
    ),
]);

const LIST: (&str, &str) = ("<ul><li>one</li><li>two</li></ul>", "one\ntwo");

/// The window of a new task.
struct NewTask {
    page: Page,
    text: Locator,
}

#[track_caller]
fn open_project() -> Page {
    let page = launch_page();
    create_project(&page, &format!("mentions-{}", run_id()));
    page
}

fn menu(page: &Page) -> Locator {
    page.get_by_test_id("description-mention-menu")
}

impl NewTask {
    #[track_caller]
    fn open() -> Self {
        let page = open_project();
        // Whatever lies over the page would take the click.
        expect(&page.locator(".fixed.inset-0"))
            .timeout(2_000)
            .to_have_count(0);
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .locator("text=Add task")
            .click();
        page.locator(r#"input[placeholder="Task title"]"#)
            .wait_visible(15_000);
        let text = page.get_by_test_id("task-description");
        Self { page, text }
    }

    /// The same, with this typed into the description key by key.
    #[track_caller]
    fn with_typed(words: &str) -> Self {
        let task = Self::open();
        task.text.click();
        task.text.press_sequentially(words);
        task
    }

    /// Marks "hello world" and presses these keys.
    #[track_caller]
    fn expect_marked(keys: &str, wanted: &str) {
        let task = Self::with_typed("hello world");
        task.text.press("ControlOrMeta+a");
        task.text.press(keys);
        expect(&task.text).to_have_value(wanted);
    }

    /// Hands the field a paste with both kinds of text, as the browser does. True when the field took it for itself, and false when it
    /// left it to the browser, which does nothing for an event that a script made. The field decides before this comes back.
    #[track_caller]
    fn paste(&self, (html, plain): (&str, &str)) -> bool {
        let is_taken = self.text.evaluate_with(
            "(field, [html, plain]) => {
              const clipboardData = new DataTransfer();
              clipboardData.setData('text/html', html);
              clipboardData.setData('text/plain', plain);
              const event = new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData });
              field.dispatchEvent(event);
              return event.defaultPrevented;
            }",
            [html, plain],
        );
        is_taken == true
    }

    /// Ctrl+Shift+V, by which the next paste is taken as plain text. With the real keys Chromium pastes by itself, and that empty
    /// paste would come before the one of the test.
    #[track_caller]
    fn ask_for_plain_text(&self) {
        self.text.evaluate(
            "(field) => {
              const keys = { key: 'v', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true };
              field.dispatchEvent(new KeyboardEvent('keydown', keys));
            }",
        );
    }

    /// Waits until the pasted list is there. The part that converts it is loaded only now.
    #[track_caller]
    fn expect_list(&self) {
        poll(|| self.text.input_value()).until(|text| has_point(text, "one"));
    }
}

/// Whether this word has the mark of a point before it, which plain text has not. The first point goes on in the line of the cursor.
fn has_point(text: &str, word: &str) -> bool {
    text.split(['*', '-'])
        .skip(1)
        .any(|rest| rest.starts_with(char::is_whitespace) && rest.trim_start().starts_with(word))
}

fn many_lines() -> String {
    let lines: Vec<String> = (1..=400).map(|line| format!("Line {line}")).collect();
    lines.join("\n")
}

fn chosen_by_keys() {
    let NewTask { page, text } = NewTask::open();
    text.fill("@src");
    let menu = menu(&page);
    expect(&menu).to_be_visible();
    expect(&menu).to_contain_text("src");

    page.press("ArrowDown");
    expect(&page.get_by_test_id("description-mention-item").nth(1))
        .to_have_class(pattern("bg-surface-hover", ""));
    page.press("ArrowUp");
    page.press("Enter");
    assert!(text.input_value().starts_with("@src"));
    expect(&menu).not().to_be_visible();
}

fn long_menu() {
    let NewTask { page, text } = NewTask::open();
    // Six rows are already higher than the field. The menu grows upward, so one without a limit would be cut off at the top.
    text.fill("@r");
    expect(&menu(&page)).to_be_visible();
    let rows = page.get_by_test_id("description-mention-item");
    poll(|| rows.count()).until(|count| *count >= 6);

    let [field, menu]: [f64; 2] = page.read(
        "(ids) => ids.map((id) => document.querySelector(`[data-testid=\"${id}\"]`).getBoundingClientRect().top)",
        ["description-editor-body", "description-mention-menu"],
    );
    assert!(menu >= field - 1.0, "{menu} is above {field}");
}

fn tab_and_escape() {
    let NewTask { page, text } = NewTask::open();
    text.fill("@desc");
    let menu = menu(&page);
    expect(&menu).to_be_visible();
    page.press("Escape");
    expect(&menu).not().to_be_visible();
    expect(&page.locator(r#"input[placeholder="Task title"]"#)).to_be_visible();

    text.fill("");
    text.fill("@desc");
    expect(&menu).to_be_visible();
    expect(&menu).to_contain_text("DescriptionEditor.tsx");
    page.press("Tab");
    expect(&text).to_have_value("@src/renderer/components/DescriptionEditor.tsx ");

    // The window is still there with its text, so it asks before it goes.
    page.locator(r#"button:has-text("Cancel")"#).click();
    page.locator(r#"button:has-text("Discard")"#).click();
}

fn in_the_backlog() {
    let page = open_project();
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("new-backlog-task-btn").click();
    expect(&page.get_by_test_id("new-backlog-task-dialog")).to_be_visible();

    let text = page.get_by_test_id("backlog-task-description");
    text.fill("@read");
    expect(&menu(&page)).to_be_visible();
    expect(&menu(&page)).to_contain_text("README.md");
    page.press("Enter");
    expect(&text).to_have_value("@README.md ");

    page.get_by_test_id("description-preview-toggle").click();
    expect(&page.get_by_test_id("description-preview")).to_contain_text("@README.md");
}

fn in_the_window_of_a_task() {
    let page = open_project();
    create_task(&page, "Mention Detail Task", "");
    page.get_by_test_id("swimlane")
        .locator("text=Mention Detail Task")
        .first()
        .click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(15_000);

    let text = page.get_by_test_id("task-description");
    text.fill("@workt");
    expect(&menu(&page)).to_be_visible();
    expect(&menu(&page)).to_contain_text("worktree-strategy.md");
    page.press("Enter");
    expect(&text).to_have_value("@docs/worktree-strategy.md ");

    page.locator(r#"button:has-text("Cancel")"#).click();
    window.wait_hidden(5_000);
}

fn list_goes_on() {
    let NewTask { text, .. } = NewTask::with_typed("- item one");
    text.press("Enter");
    text.press_sequentially("item two");
    expect(&text).to_have_value("- item one\n- item two");

    // Once more on a point without words takes its mark away.
    text.press("Enter");
    text.press("Enter");
    expect(&text).to_have_value("- item one\n- item two\n");
}

fn list_can_be_undone() {
    let NewTask { text, .. } = NewTask::with_typed("- item one");
    text.press("Enter");
    expect(&text).to_have_value("- item one\n- ");
    // A field whose whole text was replaced would be empty after this.
    text.press("ControlOrMeta+z");
    expect(&text).to_have_value(pattern("item one", ""));
}

fn bold() {
    NewTask::expect_marked("ControlOrMeta+b", "**hello world**");
}

fn italic() {
    NewTask::expect_marked("ControlOrMeta+i", "_hello world_");
}

fn link() {
    NewTask::expect_marked("ControlOrMeta+k", "[hello world]()");
}

fn pasted_as_plain_text() {
    let task = NewTask::with_typed("hello ");
    task.ask_for_plain_text();
    assert!(!task.paste(LIST));
    expect(&task.text).to_have_value("hello ");
}

fn a_key_ends_plain_text() {
    let task = NewTask::with_typed("hello ");
    task.ask_for_plain_text();
    task.text.press("x");
    assert!(task.paste(LIST));
    task.expect_list();
}

fn tab_in_a_list() {
    let NewTask { text, .. } = NewTask::with_typed("- item one");
    text.press("Tab");
    expect(&text).to_have_value("  - item one");
    text.press("Shift+Tab");
    expect(&text).to_have_value("- item one");
}

fn tab_outside_a_list() {
    let NewTask { page, text } = NewTask::with_typed("plain text, not a list");
    text.press("Tab");
    expect(&text).not().to_be_focused();
    expect(&text).to_have_value("plain text, not a list");

    // The button has no tooltip, which would take the Escape before the window does.
    expect(&page.get_by_test_id("description-preview-toggle")).to_be_focused();
    expect(&page.locator("[data-tooltip]")).to_have_count(0);
    page.press("Escape");
    page.locator(r#"button:has-text("Discard")"#).click();
}

fn long_text() {
    let NewTask { page, text } = NewTask::open();
    // The window grows as it opens, and this height is that of the layout, which does not change with it.
    let field = page.get_by_test_id("description-editor-body");
    let height = || {
        let height = field.evaluate("(field) => field.offsetHeight");
        height.as_f64().expect("a height")
    };
    text.fill(&many_lines());
    let filled = height();
    text.fill("");
    // A field that grew with its text would push the buttons out of the window.
    poll(height).until(|empty| (empty - filled).abs() < 0.5);

    text.fill(&many_lines());
    poll(|| text.evaluate("(field) => field.scrollHeight > field.clientHeight")).to_be(true);
    expect(&page.get_by_test_id("task-run-mode-profile")).to_be_in_viewport();
    expect(&page.get_by_test_id("task-advanced-toggle")).to_be_in_viewport();
    expect(&page.locator(r#"button:has-text("Create")"#)).to_be_in_viewport();
}

fn beside_the_scrollbar() {
    let NewTask { page, text } = NewTask::open();
    text.fill(&many_lines());
    // A scrollbar is 0 wide on some systems, so there is a least room too.
    let [scrollbar, room]: [f64; 2] = page.read(
        "([field, toggle]) => {
          const text = document.querySelector(field);
          const button = document.querySelector(toggle).getBoundingClientRect();
          return [text.offsetWidth - text.clientWidth, text.getBoundingClientRect().right - button.right];
        }",
        [
            r#"[data-testid="task-description"]"#,
            r#"[data-testid="description-preview-toggle"]"#,
        ],
    );
    assert!(room >= scrollbar.max(8.0), "{room} beside {scrollbar}");
}

fn preview_and_back() {
    let NewTask { page, text } = NewTask::with_typed("**bold** text");
    let toggle = page.get_by_test_id("description-preview-toggle");
    expect(&toggle).to_have_text("Preview");
    toggle.click();
    let preview = page.get_by_test_id("description-preview");
    expect(&preview).to_be_visible();
    expect(&preview.locator("strong")).to_have_text("bold");
    expect(&toggle).to_have_text("Write");

    toggle.click();
    expect(&preview).not().to_be_visible();
    expect(&text).to_have_value("**bold** text");
}

fn pasted_list() {
    let task = NewTask::open();
    task.text.click();
    assert!(task.paste(LIST));
    task.expect_list();
    let text = task.text.input_value();
    assert!(has_point(&text, "two"), "{text:?}");
}

fn pasted_style() {
    let task = NewTask::open();
    task.text.click();
    // Many programs send HTML that has only colors, and their plain text is the better one.
    let styled = r#"<div><span style="color:red">plain</span></div>"#;
    assert!(!task.paste((styled, "plain")));
    expect(&task.text).to_have_value("");
}

fn pasted_nothing() {
    let task = NewTask::with_typed("hello");
    expect(&task.text).to_have_value("hello");
    // The field sets its cursor after each paste, also an empty one. So this says when the paste is over, and before that the text would
    // be the same for no reason.
    task.page.evaluate(
        "() => {
          const field = HTMLTextAreaElement.prototype;
          const original = field.setSelectionRange;
          window.__cursorMoves = 0;
          field.setSelectionRange = function (...range) {
            window.__cursorMoves += 1;
            return original.apply(this, range);
          };
        }",
    );
    assert!(task.paste(("<strong></strong>", "")));
    let moves = || -> u32 { task.page.read("() => window.__cursorMoves", ()) };
    poll(moves).until(|moves| *moves > 0);
    expect(&task.text).to_have_value("hello");
}
