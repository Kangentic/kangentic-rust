//! The preview of a markdown file in the Changes panel follows links to the other changed files and reads their pictures. Without these a
//! link lands on the wrong file or place, a picture is read again and again, or text in a code block runs as HTML.
use serde_json::{Value, json};

use crate::app::{open_settings, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes panel markdown preview: links and images > a link to another listed file with an anchor opens its preview scrolled to that heading",
        link_to_a_heading_of_another_file,
    ),
    (
        "Changes panel markdown preview: links and images > a same-file anchor link scrolls the pane and keeps the file selected",
        link_to_a_heading_of_the_same_file,
    ),
    (
        "Changes panel markdown preview: links and images > a tree click after a followed link opens the diff, even on the file the link named",
        tree_click_after_a_link,
    ),
    (
        "Changes panel markdown preview: links and images > a relative <source srcset> reads its repo image, and one the diff does not hold is dropped",
        relative_sources,
    ),
    (
        "Changes panel markdown preview: links and images > image reads are cached while the preview is open and dropped when it closes",
        images_are_read_once,
    ),
    (
        "Changes panel markdown preview: links and images > a fenced block that holds HTML stays text after it is highlighted",
        html_in_a_code_block,
    ),
    (
        "Changes panel markdown preview: links and images > while a followed link's file loads, the previous document is not painted",
        no_old_document_while_loading,
    ),
]);

/// The file each case opens, and the one its links go to.
const CZECH: &str = "README.cs.md";
const GERMAN: &str = "README.de.md";
const LOGO: &str = "docs/images/logo.png";
const DARK_SCREENSHOT: &str = "https://board.example.invalid/board-dark.png";
const LIGHT_SCREENSHOT: &str = "https://board.example.invalid/board-light.png";
/// The start of a picture that was read from the repository.
const READ_PICTURE: &str = r"^data:image\/png;base64,";

struct Preview {
    page: Page,
    /// What scrolls, with the drawn document in it.
    pane: Locator,
}

impl Preview {
    /// Opens the Changes panel of the task on the first README and turns its preview on.
    #[track_caller]
    fn open() -> Self {
        let page = OneAgent {
            lane: Some("Code Review"),
            task: json!({
                "worktree_path": "/mock/worktrees/markdown-links",
                "branch_name": "feature/markdown-links",
                "base_branch": "main",
            }),
            after: include_str!("seeds/task_detail_changes_markdown_links.js").to_owned(),
            ..OneAgent::default()
        }
        .launch();
        page.locator(r#"[data-swimlane-name="Code Review"]"#)
            .locator("text=The one task")
            .first()
            .click();
        page.get_by_test_id("task-detail-dialog")
            .wait_visible(5_000);
        page.get_by_test_id("changes-toggle").click();

        let pane = page.get_by_test_id("diff-markdown-preview-content");
        let preview = Self { page, pane };
        preview.choose(CZECH);
        expect(&preview.toggle()).timeout(8_000).to_be_visible();
        preview.toggle().click();
        preview.expect_on("true");
        expect(&preview.pane.locator("h1"))
            .timeout(8_000)
            .to_have_text("Sample project");
        preview
    }

    /// Closes the panel, and then the window.
    #[track_caller]
    fn close(&self) {
        self.page.get_by_test_id("changes-toggle").click();
        // Escape could go to whatever has the focus.
        self.page.press("Control+Shift+W");
        expect(&self.page.get_by_test_id("task-detail-dialog"))
            .not()
            .timeout(8_000)
            .to_be_visible();
    }

    fn row(&self, file: &str) -> Locator {
        self.page.locator(&format!(
            r#"[data-testid="changes-file-row"][data-path="{file}"]"#
        ))
    }

    /// Clicks a file in the tree.
    #[track_caller]
    fn choose(&self, file: &str) {
        self.row(file).locator("button").first().click();
    }

    #[track_caller]
    fn follow(&self, link: &str) {
        self.pane.get_by_role(&Role::named("link", link)).click();
    }

    fn toggle(&self) -> Locator {
        self.page.get_by_test_id("diff-markdown-preview")
    }

    #[track_caller]
    fn expect_on(&self, is_on: &str) {
        expect(&self.toggle()).to_have_attribute("aria-pressed", is_on);
    }

    #[track_caller]
    fn expect_selected(&self, file: &str) {
        expect(&self.row(file)).to_have_attribute("data-selected", "true");
    }

    #[track_caller]
    fn expect_title(&self, title: &str) {
        expect(&self.pane.locator("h1")).to_have_text(title);
    }

    #[track_caller]
    fn scrolled_by(&self) -> Value {
        self.pane.evaluate("(pane) => pane.scrollTop")
    }

    /// The pane has scrolled, and the heading stands at its top.
    #[track_caller]
    fn expect_scrolled_to(&self, heading: &str) {
        poll(|| self.scrolled_by()).until(|top| top.as_f64().is_some_and(|top| top > 0.0));
        let offset = || {
            self.pane.evaluate_with(
                "(pane, id) => {
                  const heading = pane.querySelector(`#${id}`);
                  if (!heading) return null;
                  return Math.abs(heading.getBoundingClientRect().top - pane.getBoundingClientRect().top);
                }",
                heading,
            )
        };
        poll(offset).until(|offset| offset.as_f64().is_some_and(|offset| offset < 8.0));
    }

    /// Waits until both logos of the document have their picture.
    #[track_caller]
    fn expect_logos(&self) {
        let logos = self.pane.locator(r#"img[alt^="Logo"]"#);
        expect(&logos).to_have_count(2);
        for place in 0..2 {
            expect(&logos.nth(place)).to_have_attribute("src", pattern(READ_PICTURE, ""));
        }
    }

    /// How often each picture was asked for.
    #[track_caller]
    fn image_requests(&self) -> Value {
        self.page.evaluate("() => window.__imageReads.requested")
    }
}

fn link_to_a_heading_of_another_file() {
    let preview = Preview::open();
    assert_eq!(preview.scrolled_by(), 0);
    preview.follow("German install");
    preview.expect_selected(GERMAN);
    preview.expect_on("true");
    preview.expect_title("Deutsche Fassung");
    preview.expect_scrolled_to("user-content-install");
    preview.close();
}

fn link_to_a_heading_of_the_same_file() {
    let preview = Preview::open();
    // A picture that comes after the scroll would move the heading.
    preview.expect_logos();
    assert_eq!(preview.scrolled_by(), 0);
    preview.follow("Back to deep");
    preview.expect_scrolled_to("user-content-deep-section");
    preview.expect_selected(CZECH);
    preview.expect_on("true");
    preview.expect_title("Sample project");
    preview.close();
}

fn tree_click_after_a_link() {
    let preview = Preview::open();
    preview.follow("Deutsch");
    preview.expect_selected(GERMAN);
    preview.expect_on("true");
    preview.expect_title("Deutsche Fassung");

    // The second one is the file the link named. The link is over, so a click in the tree opens its diff like any other.
    for file in [CZECH, GERMAN] {
        preview.choose(file);
        preview.expect_selected(file);
        preview.expect_on("false");
        expect(&preview.pane).to_have_count(0);
    }
    preview.close();
}

fn relative_sources() {
    let preview = Preview::open();
    preview.expect_logos();
    // A picture that is still on its way draws nothing either, so both have to be answered first.
    let are_answered = || {
        preview.page.evaluate(
            "() => ['wide', 'absent'].map((name) => (window.__imageReads.settled[`docs/images/${name}.png`] ?? 0) > 0)",
        )
    };
    poll(are_answered).to_be(json!([true, true]));
    settle_frames(&preview.page, 2);

    let sources = preview
        .pane
        .locator(r#"picture source[media="(min-width: 1px)"]"#);
    expect(&sources).to_have_count(1);
    expect(&sources.first()).to_have_attribute("srcset", pattern(READ_PICTURE, ""));
    let html = preview
        .pane
        .locator("picture")
        .evaluate("(picture) => picture.outerHTML")
        .to_string();
    assert!(!html.contains("absent.png"), "{html}");
    preview.close();
}

fn images_are_read_once() {
    let preview = Preview::open();
    let page = &preview.page;
    preview.expect_logos();
    // The document has the logo twice.
    let at_open = preview.image_requests();
    assert_eq!(at_open[LOGO], 1);

    // Trying a theme draws the document anew, with the same text.
    let screenshot = preview.pane.locator("picture source:not([media])");
    expect(&screenshot).to_have_attribute("srcset", DARK_SCREENSHOT);
    open_settings(page);
    page.get_by_role(&Role::exactly("button", "Theme")).click();
    page.get_by_test_id("theme-grid").wait_visible(3_000);
    page.get_by_test_id("theme-tile-clay").hover();
    expect(&screenshot).to_have_attribute("srcset", LIGHT_SCREENSHOT);
    page.get_by_test_id("setting-row-theme")
        .locator(":scope > div")
        .first()
        .hover();
    expect(&screenshot).to_have_attribute("srcset", DARK_SCREENSHOT);
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(3_000);
    assert_eq!(preview.image_requests(), at_open);

    // Without the preview nothing is kept, so the next one reads again.
    preview.toggle().click();
    preview.expect_on("false");
    expect(&preview.pane).to_have_count(0);
    preview.toggle().click();
    preview.expect_on("true");
    preview.expect_logos();
    assert_eq!(preview.image_requests()[LOGO], 2);
    preview.close();
}

fn html_in_a_code_block() {
    let preview = Preview::open();
    let block = preview.pane.locator("pre code.language-ts");
    // Only with these is the block highlighted, and what follows about the highlighted text.
    let colored = block.locator(r#"span[class^="mtk"]"#);
    poll(|| colored.count())
        .timeout(8_000)
        .until(|count| *count > 0);
    expect(&preview.pane.locator("pre img")).to_have_count(0);
    expect(&preview.pane.locator(r#"img[src="x"]"#)).to_have_count(0);
    expect(&block).to_contain_text("<img");
    expect(&block).to_contain_text("window.__fenceXss=1");
    assert_eq!(
        preview.page.evaluate("() => window.__fenceXss"),
        Value::Null,
        "the text ran"
    );
    preview.close();
}

fn no_old_document_while_loading() {
    let preview = Preview::open();
    let page = &preview.page;
    preview.expect_title("Sample project");

    // The next file waits until the test lets it go.
    page.evaluate("() => { window.__mockGitFileContentDeferred = true; }");
    preview.follow("Deutsch");
    poll(|| page.evaluate("() => typeof window.__mockGitFileContentResolve")).to_be("function");

    let area = page.get_by_test_id("diff-editor-area");
    let old_title = area.get_by_role(&Role::named("heading", "Sample project"));
    preview.expect_selected(GERMAN);
    preview.expect_on("true");
    expect(&area.locator(".animate-spin")).to_be_visible();
    expect(&preview.pane).to_have_count(0);
    expect(&old_title).to_have_count(0);

    page.evaluate("() => { window.__mockGitFileContentResolve(); }");
    preview.expect_title("Deutsche Fassung");
    expect(&old_title).to_have_count(0);
    preview.close();
}
