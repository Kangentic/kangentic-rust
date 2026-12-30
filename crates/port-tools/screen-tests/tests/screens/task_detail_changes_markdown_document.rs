//! The preview of a markdown file in the Changes panel shows a file of a repository as GitHub does: the HTML of its header, its own
//! pictures, one that follows the theme, links to other files, an alert, and code in colors.
use serde_json::json;

use crate::app::{WINDOW, fill, launch_seeded, open_app};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes panel markdown preview renders a repository file like GitHub > renders the README: centered HTML, inline badges, the relative logo, no comment, an alert and highlighted code",
        whole_readme,
    ),
    (
        "Changes panel markdown preview renders a repository file like GitHub > a <picture> source written for prefers-color-scheme follows the app theme",
        picture_follows_the_theme,
    ),
    (
        "Changes panel markdown preview renders a repository file like GitHub > a link to a file the panel does not list is inert and says why",
        link_to_a_file_not_listed,
    ),
    (
        "Changes panel markdown preview renders a repository file like GitHub > an anchor link scrolls the preview pane, and an external link goes to the OS",
        links_inside_and_outside,
    ),
    (
        "Changes panel markdown preview renders a repository file like GitHub > in a file's own window, a link to a listed file opens that file in a window of its own",
        link_in_a_window_of_its_own,
    ),
]);

const BOARD: &str = include_str!("seeds/task_detail_changes_markdown_document.js");
const FILES: &str = include_str!("seeds/task_detail_changes_markdown_document_files.js");
const COLUMN: &str = r#"[data-swimlane-name="Code Review"]"#;
const TITLE: &str = "Markdown Document Task";
/// They are on a domain that nobody can have. The test reads only which one is chosen.
const DARK_SCREENSHOT: &str = "https://board.example.invalid/board-dark.png";
const LIGHT_SCREENSHOT: &str = "https://board.example.invalid/board-light.png";

/// The files that the core tells as changed: two in markdown and a picture.
fn files() -> String {
    fill(
        FILES,
        &[("DARK", DARK_SCREENSHOT), ("LIGHT", LIGHT_SCREENSHOT)],
    )
}

fn preview(page: &Page) -> Locator {
    page.get_by_test_id("diff-markdown-preview-content")
}

/// Opens the task on the rendered README, and closes panel and window after the case. The key is not Escape, which whatever has the
/// focus could take.
#[track_caller]
fn on_readme(case: impl FnOnce(&Page, &Locator)) {
    let page = launch_seeded(&format!("{}{BOARD}", files()));
    page.locator(COLUMN).wait_visible(10_000);
    let card = page.locator(COLUMN).locator(&format!("text={TITLE}"));
    card.first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    page.get_by_test_id("changes-toggle").click();

    let row = r#"[data-testid="changes-file-row"][data-path="README.cs.md"] button"#;
    page.locator(row).first().click();
    let button = page.get_by_test_id("diff-markdown-preview");
    expect(&button).timeout(8_000).to_be_visible();
    button.click();
    expect(&button).to_have_attribute("aria-pressed", "true");
    let preview = preview(&page);
    expect(&preview.locator("h1"))
        .timeout(8_000)
        .to_have_text("Sample project");

    case(&page, &preview);

    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}

fn whole_readme() {
    on_readme(|_, preview| {
        let centered = preview.locator(r#"p[align="center"]"#).first();
        expect(&centered).to_be_visible();
        let align = centered.evaluate("(element) => getComputedStyle(element).textAlign");
        assert!(
            align.as_str().is_some_and(|align| align.contains("center")),
            "{align}"
        );

        // The styles of the app make a picture a block. Here it stays in its line, so that a row of badges is a row.
        let logo = preview.get_by_role(&Role::named("img", "Logo"));
        let display = logo.evaluate("(element) => getComputedStyle(element).display");
        assert_eq!(display, "inline");
        // It was read from the repository.
        expect(&logo).to_have_attribute("src", pattern(r"^data:image\/png;base64,", ""));

        expect(preview).not().to_contain_text("readme-translation");
        expect(preview).not().to_contain_text("<p align");

        let alert = preview.locator(r#"[data-alert="warning"]"#);
        expect(&alert).to_be_visible();
        expect(&alert.locator(".markdown-alert-title")).to_have_text("Warning");
        expect(&alert).to_contain_text("Careful with this one.");
        expect(preview).not().to_contain_text("[!WARNING]");

        // The editor library gives each part of the code a span with its color.
        let code = preview.locator("pre code.language-ts");
        let colored = preview.locator(r#"pre code.language-ts span[class^="mtk"]"#);
        poll(|| colored.count())
            .timeout(8_000)
            .until(|count| *count > 0);
        expect(&code).to_contain_text("const answer: number = 42;");
    });
}

fn picture_follows_the_theme() {
    on_readme(|page, preview| {
        let sources = preview.locator("picture source");
        expect(&sources).to_have_count(1);
        let source = sources.first();
        expect(&source).to_have_attribute("srcset", DARK_SCREENSHOT);

        // The whole app shows a theme while the pointer is on its tile, and so does the preview behind the settings.
        page.get_by_test_id("settings-button").click();
        let title = page.locator(r#"h2:has-text("Settings")"#);
        title.wait_visible(3_000);
        page.get_by_role(&Role::exactly("button", "Theme")).click();
        page.get_by_test_id("theme-grid").wait_visible(3_000);
        page.get_by_test_id("theme-tile-clay").hover();
        expect(&source).to_have_attribute("srcset", LIGHT_SCREENSHOT);

        let row = page.get_by_test_id("setting-row-theme");
        row.locator(":scope > div").first().hover();
        expect(&source).to_have_attribute("srcset", DARK_SCREENSHOT);
        // The settings lie over the button that opened them.
        page.press("Escape");
        title.wait_hidden(3_000);
    });
}

fn link_to_a_file_not_listed() {
    on_readme(|_, preview| {
        let license = preview
            .get_by_test_id("markdown-link-unlisted")
            .having_text("License");
        expect(&license).to_be_visible();
        expect(&preview.locator(r#"a[href="LICENSE"]"#)).to_have_count(0);
        expect(&license).to_have_accessible_description("LICENSE has no changes in this view");

        license.click();
        expect(&preview.locator("h1")).to_have_text("Sample project");
    });
}

/// How far below the top of the preview this element is.
#[track_caller]
fn below_the_top(preview: &Locator, selector: &str) -> Option<f64> {
    let offset = preview.evaluate_with(
        "(pane, selector) => {
          const target = pane.querySelector(selector);
          return target ? target.getBoundingClientRect().top - pane.getBoundingClientRect().top : null;
        }",
        selector,
    );
    offset.as_f64()
}

fn links_inside_and_outside() {
    on_readme(|page, preview| {
        let scrolled = || preview.evaluate("(pane) => pane.scrollTop");
        let to_the_top = || preview.evaluate("(pane) => { pane.scrollTop = 0; }");
        let follow = |name: &str| preview.get_by_role(&Role::named("link", name)).click();
        assert_eq!(scrolled(), 0);

        follow("Jump to the deep section");
        poll(scrolled).until(|top| top.as_f64().is_some_and(|top| top > 0.0));
        let offset = below_the_top(preview, "#user-content-deep-section");
        let offset = present(offset, "deep section");
        assert!(offset.abs() < 8.0, "it is {offset} below the top");

        // A target with a name is reached as one with an id.
        to_the_top();
        follow("jump to the named target");
        poll(|| below_the_top(preview, r#"[name="user-content-named-target"]"#))
            .until(|offset| offset.is_some_and(|offset| offset.abs() < 8.0));

        to_the_top();
        follow("the docs");
        poll(|| page.read::<Vec<String>>("() => window.__openedExternalUrls ?? []", ())).until(
            |opened| {
                opened
                    .iter()
                    .any(|url| url == "https://example.invalid/docs")
            },
        );
    });
}

fn link_in_a_window_of_its_own() {
    // What the core hands to the window of one file.
    let mut shown = json!({
        "taskId": "task-markdown-document",
        "projectId": "proj-markdown-document",
        "filePath": "README.cs.md",
        "scope": "working",
        "projectPath": "/mock/markdown-document-test",
        "worktreePath": "/mock/worktrees/markdown-document",
        "baseBranch": "main",
        "status": "A",
        "binary": false,
        "taskDisplayId": 1,
        "taskTitle": TITLE,
    });
    let window = json!({ "kind": "changes-file", "params": shown });
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let descriptor = format!("window.electronAPI.popOut.descriptor = {window};");
    let page = open_app(&how, &[&files(), &descriptor]);

    let button = page.get_by_test_id("diff-markdown-preview");
    expect(&button).timeout(15_000).to_be_visible();
    button.click();
    let heading = preview(&page).locator("h1");
    expect(&heading)
        .timeout(8_000)
        .to_have_text("Sample project");
    page.evaluate("() => { window.__mockPopOut.reset(); }");

    preview(&page)
        .get_by_role(&Role::named("link", "Deutsch"))
        .click();
    shown["filePath"] = json!("README.de.md");
    poll(|| page.evaluate("() => window.__mockPopOut.getCalls()")).to_be(json!([
        { "type": "open", "kind": "changes-file", "params": shown }
    ]));
    // This window keeps its own file.
    expect(&heading).to_have_text("Sample project");
}
